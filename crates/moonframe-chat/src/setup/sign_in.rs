//! Signing in to an agent: here, by its own command, or in a chat, whose
//! program asks for it (`Transcript::auth`). Both are shared alike.

use {
    super::Setup,
    crate::{Chat, Chats, State, lock},
    herdr_chat_protocol::{
        Agent, AuthMethodKind, AuthOption, AuthPrompt, AuthState, Command, MAX_AUTH_CODE_BYTES,
    },
    moonframe_providers::Handle,
    serde_json::{Value, json},
    sheprd_client::agent_manage::auth::{AuthEvent, AuthRunner, methods_for},
    std::{
        ffi::OsStr,
        path::Path,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    },
};

/// The method that takes an API key rather than running anything.
const API_KEY: &str = "api_key";
/// How long a sign-in waits for the user, in their browser.
const TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How often its command is asked what it said.
const POLL: Duration = Duration::from_millis(100);

/// Runs an agent's own sign-in, by its method, in a folder and with a `PATH`.
pub(super) type Login = fn(Agent, &str, &Path, &OsStr) -> Result<AuthRunner, String>;

pub(super) fn login(
    agent: Agent,
    method: &str,
    cwd: &Path,
    path: &OsStr,
) -> Result<AuthRunner, String> {
    AuthRunner::spawn_cli(agent, method, cwd, Some(path)).map_err(|error| error.to_string())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Phase {
    /// Nothing was picked yet, or it failed, and that is why.
    #[default]
    Offered,
    Failed(String),
    /// Its command runs and gave no page yet.
    Starting,
    Waiting {
        url: Option<String>,
        code: Option<String>,
        /// The page may give a code to paste.
        paste: bool,
    },
}

pub(super) struct SignIn {
    agent: Agent,
    serial: u64,
    phase: Phase,
    /// What its command is told; hung up, it is ended.
    input: Option<mpsc::Sender<String>>,
    /// Hung up as its thread ends.
    ended: Option<mpsc::Receiver<()>>,
}

impl SignIn {
    pub(super) fn offer(agent: Agent) -> Self {
        Self {
            agent,
            serial: 0,
            phase: Phase::Offered,
            input: None,
            ended: None,
        }
    }

    /// Hands its command the code the user's page showed.
    pub(super) fn code(&mut self, code: &str) -> Result<(), String> {
        let code = valid(code)?;
        self.input
            .as_ref()
            .and_then(|input| input.send(code).ok())
            .ok_or_else(|| "no sign-in waits for a code".to_owned())
    }

    /// Ends it; hung up once nothing of it runs.
    pub(super) fn stop(self) -> Option<mpsc::Receiver<()>> {
        self.ended
    }

    pub(super) fn shared(&self) -> Value {
        shared(
            self.agent.name(),
            self.agent.display_name(),
            &methods_for(self.agent),
            &self.phase,
        )
    }
}

impl Setup {
    /// The sign-in `serial`, while nobody ended it.
    fn signing_in(&mut self, serial: u64) -> Option<&mut SignIn> {
        self.sign_in.as_mut().filter(|job| job.serial == serial)
    }
}

/// A key or code as it may be sent on: one line, and not too long.
fn valid(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Nothing was pasted.".to_owned());
    }
    if text.len() > MAX_AUTH_CODE_BYTES || text.contains(['\n', '\r']) {
        return Err("That is not one: it is a single line of text.".to_owned());
    }
    Ok(text.to_owned())
}

/// The method and the key, if it takes one, of a `sign_in` message.
fn picked(message: &Value, methods: &[AuthOption]) -> Result<(String, Option<String>), String> {
    let text = |key: &str| message.get(key).and_then(Value::as_str);
    let id = text("method").unwrap_or_default();
    let method = methods
        .iter()
        .find(|method| method.id == id)
        .ok_or_else(|| format!("`{id}` is not a way to sign in to it"))?;
    let key = match method.kind {
        AuthMethodKind::ApiKey => Some(valid(text("key").unwrap_or_default())?),
        _ => None,
    };
    Ok((method.id.clone(), key))
}

impl Chats {
    /// Starts signing in to `agent`, or saves its key. Answered with
    /// `pending` while the user has more to do.
    pub(super) fn sign_in(
        &self,
        host: &Handle,
        agent: Agent,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let (method, key) = picked(message, &methods_for(agent))?;
        let mut state = lock(&self.state);
        let State { setup, .. } = &mut *state;
        let tools = setup.tools;
        if let Some(key) = key {
            (tools.save_key)(agent, &key)?;
            setup.sign_in = None;
            return Ok(Some(json!({})));
        }
        let (input, typed) = mpsc::channel();
        let (running, ended) = mpsc::channel::<()>();
        let serial = setup.next();
        let run = Run {
            serial,
            agent,
            shared: Arc::clone(&self.state),
            host: host.clone(),
        };
        let path = self.path.clone();
        let cwd = moonframe_providers::program::home().unwrap_or_else(std::env::temp_dir);
        thread::Builder::new()
            .name("chat-sign-in".to_owned())
            .spawn(move || {
                let _running = running;
                match (tools.login)(agent, &method, &cwd, &path) {
                    Ok(runner) => run.follow(&runner, &typed),
                    Err(why) => run.tell(Some(Phase::Failed(why))),
                }
            })
            .map_err(|error| error.to_string())?;
        // One that ran before hangs up as it is replaced.
        setup.sign_in = Some(SignIn {
            agent,
            serial,
            phase: Phase::Starting,
            input: Some(input),
            ended: Some(ended),
        });
        Ok(Some(json!({ "pending": true })))
    }
}

/// A sign-in's thread: whose it is and whom it tells.
struct Run {
    serial: u64,
    agent: Agent,
    shared: crate::Shared,
    host: Handle,
}

impl Run {
    /// Shares what `runner` says until it ends, or nobody waits for it; it is
    /// ended as it is dropped.
    fn follow(&self, runner: &AuthRunner, typed: &mpsc::Receiver<String>) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match typed.recv_timeout(POLL) {
                Ok(code) => {
                    if let Err(error) = runner.send_input(&code) {
                        return self.tell(Some(Phase::Failed(error.to_string())));
                    }
                },
                Err(mpsc::RecvTimeoutError::Timeout) => {},
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            for event in runner.drain() {
                match event {
                    AuthEvent::Progress {
                        url,
                        user_code,
                        expects_code,
                        ..
                    } => self.tell(Some(Phase::Waiting {
                        url,
                        code: user_code,
                        paste: expects_code,
                    })),
                    AuthEvent::Succeeded => return self.tell(None),
                    AuthEvent::Failed(why) => return self.tell(Some(Phase::Failed(why))),
                }
            }
            if Instant::now() >= deadline {
                let why = "Nobody finished signing in, so it was stopped. Try again.";
                return self.tell(Some(Phase::Failed(why.to_owned())));
            }
        }
    }

    /// Where it stands now, or with none that the user is signed in.
    fn tell(&self, phase: Option<Phase>) {
        let mut state = lock(&self.shared);
        let Some(job) = state.setup.signing_in(self.serial) else {
            return;
        };
        let Some(phase) = phase else {
            tracing::info!("chat: signed in to {}", self.agent.name());
            state.setup.sign_in = None;
            state.dirty = true;
            drop(state);
            return self.host.wake();
        };
        if job.phase == phase {
            return;
        }
        if matches!(phase, Phase::Failed(_)) {
            job.input = None;
        }
        job.phase = phase;
        state.dirty = true;
        drop(state);
        self.host.wake();
    }
}

/// `chat.sign_in`: what its program says of an agent that wants one.
pub(crate) fn of_chat(chat: &Chat) -> Option<Value> {
    if chat.phase != crate::Phase::Live {
        return None;
    }
    let prompt = chat.transcript.as_ref()?.auth.as_ref()?;
    let phase = match &prompt.state {
        AuthState::Required { .. } => Phase::Offered,
        AuthState::Failed { message } => Phase::Failed(message.clone()),
        // The form for the key is there from the start.
        AuthState::InProgress { method_id, .. } if method_id == API_KEY => Phase::Offered,
        AuthState::InProgress {
            url: None,
            user_code: None,
            expects_code: false,
            ..
        } => Phase::Starting,
        AuthState::InProgress {
            url,
            user_code,
            expects_code,
            ..
        } => Phase::Waiting {
            url: url.clone(),
            code: user_code.clone(),
            paste: *expects_code,
        },
    };
    Some(shared(
        &prompt.agent,
        &prompt.agent_name,
        &prompt.methods,
        &phase,
    ))
}

/// The commands a message about signing in asks of `prompt`'s chat, in order.
pub(crate) fn commands(
    action: &str,
    message: &Value,
    prompt: Option<&AuthPrompt>,
) -> Result<Vec<Command>, String> {
    let prompt = prompt.ok_or("the chat asks for no sign-in")?;
    Ok(match action {
        "sign_in" => {
            let (method_id, key) = picked(message, &prompt.methods)?;
            let submit = key.map(|value| Command::SubmitAuthCode { value });
            [Command::StartAuth { method_id }]
                .into_iter()
                .chain(submit)
                .collect()
        },
        "sign_in_code" => {
            let code = message.get("sign_in_code").and_then(Value::as_str);
            vec![Command::SubmitAuthCode {
                value: valid(code.unwrap_or_default())?,
            }]
        },
        _ => vec![Command::CancelAuth],
    })
}

/// As the `sign-in` component takes it.
fn shared(agent: &str, name: &str, methods: &[AuthOption], phase: &Phase) -> Value {
    let auth = match phase {
        Phase::Offered => json!({ "status": "signed_out" }),
        Phase::Failed(why) => json!({ "status": "signed_out", "error": why }),
        Phase::Starting => json!({ "status": "verifying" }),
        Phase::Waiting { url, code, paste } => {
            let mut auth = json!({ "status": "pending", "manual": true, "paste": paste });
            if let Some(code) = code {
                auth["code"] = json!(code);
            }
            if let Some(url) = url {
                auth["url"] = json!(url);
                auth["host"] = json!(site(url));
            }
            auth
        },
    };
    let methods: Vec<Value> = methods.iter().map(method).collect();
    json!({ "agent": agent, "name": name, "auth": auth, "methods": methods })
}

fn method(method: &AuthOption) -> Value {
    let kind = match method.kind {
        AuthMethodKind::DeviceCode => "device",
        AuthMethodKind::ApiKey => "token",
        AuthMethodKind::OAuth | AuthMethodKind::Other => "browser",
    };
    json!({ "id": method.id, "kind": kind, "label": method.name, "about": method.description })
}

/// The site of a page, as the user knows it.
fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

impl Chats {
    /// Passes one of `setup`'s messages about signing in on to a chat.
    pub(crate) fn sign_in_to_chat(
        &self,
        from: &str,
        action: &'static str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        let id = crate::commands::chat_of(action, message).unwrap_or_default();
        let mut state = lock(&self.state);
        let prompt = state.chat(id).and_then(|chat| chat.transcript.as_ref());
        let asked = commands(
            action,
            message,
            prompt.and_then(|transcript| transcript.auth.as_ref()),
        )?;
        let reply = message.get("id").cloned().unwrap_or_else(|| json!(action));
        for command in asked {
            crate::commands::send(&mut state, from, id, command, (reply.clone(), action))?;
        }
        Ok(None)
    }
}
