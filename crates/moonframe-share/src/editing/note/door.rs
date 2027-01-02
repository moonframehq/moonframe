//! Before the note: the host learns who a guest is, and decides. Nothing of
//! the note, not even who is in it, is sent until the door opens.
//!
//! The two take turns. A guest asks only after `Welcome`, `Wrong` or
//! `Failed`, so no bytes can be in flight when the host stops reading here
//! and the note's own protocol starts.

use {
    crate::editing::{
        Error,
        note::{
            Command, Event, Incoming,
            github::{Account, Accounts, Poll, Problem, valid_code, valid_login},
            model::valid_name,
            read, write,
        },
        wire::DEADLINE,
    },
    serde::{Deserialize, Serialize},
    std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
    tokio::{
        io::{AsyncRead, AsyncWrite},
        sync::{mpsc, oneshot},
        time::{Instant, sleep, timeout, timeout_at},
    },
};

/// How long a guest may stand at the door.
const PATIENCE: Duration = Duration::from_secs(30 * 60);
/// Codes one invitation may ask GitHub for.
const SIGN_INS: usize = 5;

/// What the host tells a guest at the door.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "at", rename_all = "snake_case", deny_unknown_fields)]
pub enum Door {
    // keep-sorted start
    /// Waiting for the host to say yes or no.
    Asking,
    /// The guest enters this at github.com. The address is never the host's
    /// to choose.
    Code {
        code: String,
    },
    Failed {
        why: Problem,
    },
    Open,
    /// The host said no.
    Refused,
    /// `account` is the only one the invitation is for.
    Welcome {
        host: String,
        account: Option<String>,
    },
    /// Signed in, but not as the one invited.
    Wrong {
        login: String,
    },
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    // keep-sorted start
    /// The wrong account asks the host to be let in anyway.
    Knock,
    /// In under the name typed, when the invitation is for anyone.
    Name(String),
    SignIn,
    // keep-sorted end
}

/// How an invitation checks who uses it.
#[derive(Clone)]
pub(super) struct Check {
    pub accounts: Arc<dyn Accounts>,
    pub account: Option<Account>,
    pub host: String,
}

/// Who came in. `login` only once GitHub said so.
pub(super) struct Entrant {
    pub name: String,
    pub login: Option<String>,
}

impl From<Account> for Entrant {
    fn from(account: Account) -> Self {
        Self {
            name: account.name,
            login: Some(account.login),
        }
    }
}

pub(super) async fn host(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
    id: u32,
    check: Check,
    inbox: &mpsc::Sender<Incoming>,
) -> Result<Entrant, Error> {
    let entrant = timeout(PATIENCE, decide(io, id, check, inbox))
        .await
        .map_err(|_| Error::Timeout)??;
    write(io, &Door::Open).await?;
    Ok(entrant)
}

async fn decide(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
    id: u32,
    check: Check,
    inbox: &mpsc::Sender<Incoming>,
) -> Result<Entrant, Error> {
    let invited = check.account;
    write(io, &Door::Welcome {
        host: check.host,
        account: invited.as_ref().map(|account| account.login.clone()),
    })
    .await?;
    let mut wrong = None;
    let mut left = SIGN_INS;
    loop {
        match read::<Ask>(io).await? {
            Ask::Name(name) if invited.is_none() && valid_name(&name) => {
                return Ok(Entrant { name, login: None });
            },
            Ask::SignIn if left > 0 => {
                left -= 1;
                wrong = None;
                match sign_in(io, &check.accounts).await? {
                    Ok(account) if invited.as_ref().is_none_or(|one| one.id == account.id) => {
                        return Ok(account.into());
                    },
                    Ok(account) => {
                        let login = account.login.clone();
                        write(io, &Door::Wrong { login }).await?;
                        wrong = Some(account);
                    },
                    Err(why) => write(io, &Door::Failed { why }).await?,
                }
            },
            Ask::Knock => {
                let account = wrong.take().ok_or(Error::Protocol)?;
                write(io, &Door::Asking).await?;
                let (answer, heard) = oneshot::channel();
                inbox
                    .send(Incoming::Knock(id, account.clone(), answer))
                    .await
                    .map_err(|_| Error::Closed)?;
                if matches!(still_here(io, heard).await?, Ok(true)) {
                    return Ok(account.into());
                }
                write(io, &Door::Refused).await?;
                // Ending the relay session now could outrun the answer. The
                // guest hangs up once it has read it.
                let _ = timeout(DEADLINE, still_here(io, std::future::pending::<()>())).await;
                return Err(Error::Closed);
            },
            _ => return Err(Error::Protocol),
        }
    }
}

/// A guest who leaves, or speaks out of turn, ends `work`.
async fn still_here<T>(
    io: &mut (impl AsyncRead + Unpin),
    work: impl Future<Output = T>,
) -> Result<T, Error> {
    tokio::select! {
        biased;
        spoke = read::<Ask>(io) => Err(spoke.err().unwrap_or(Error::Protocol)),
        done = work => Ok(done),
    }
}

async fn blocking<T: Send + 'static>(
    accounts: &Arc<dyn Accounts>,
    call: impl FnOnce(&dyn Accounts) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let accounts = Arc::clone(accounts);
    tokio::task::spawn_blocking(move || call(accounts.as_ref()))
        .await
        .unwrap_or(Err(Problem::Unavailable))
}

/// The account behind `login`, for an invitation to it.
pub(super) async fn find(accounts: Arc<dyn Accounts>, login: String) -> Result<Account, Problem> {
    blocking(&accounts, move |github| github.find(&login)).await
}

async fn sign_in(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
    accounts: &Arc<dyn Accounts>,
) -> Result<Result<Account, Problem>, Error> {
    let code = match still_here(io, blocking(accounts, |github| github.start())).await? {
        Ok(code) => code,
        Err(why) => return Ok(Err(why)),
    };
    write(io, &Door::Code { code: code.user }).await?;
    let until = Instant::now() + code.lifetime;
    let mut interval = code.interval;
    let entered = async {
        loop {
            sleep(interval).await;
            let device = code.device.clone();
            match blocking(accounts, move |github| github.poll(&device)).await? {
                Poll::Done(account) => return Ok(account),
                Poll::Wait(slower) if slower => interval += Duration::from_secs(5),
                Poll::Wait(_) => {},
            }
        }
    };
    still_here(io, async {
        timeout_at(until, entered)
            .await
            .unwrap_or(Err(Problem::Expired))
    })
    .await
}

/// The guest's side, until the door opens.
pub(super) async fn guest(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
    commands: &mut mpsc::Receiver<Command>,
    notify: &impl Fn(Event),
) -> Result<(), Error> {
    let (mut reader, mut writer) = tokio::io::split(io);
    let may_ask = AtomicBool::new(false);
    let receive = async {
        let mut told: Door = timeout(DEADLINE, read(&mut reader))
            .await
            .map_err(|_| Error::Timeout)??;
        if !matches!(told, Door::Welcome { .. }) {
            return Err(Error::Protocol);
        }
        loop {
            // The host's words reach the panel, so they are checked first.
            let sound = match &told {
                Door::Welcome { host, account } => {
                    valid_name(host) && account.as_deref().is_none_or(valid_login)
                },
                Door::Code { code } => valid_code(code),
                Door::Wrong { login } => valid_login(login),
                Door::Asking | Door::Failed { .. } | Door::Open | Door::Refused => true,
            };
            if !sound {
                return Err(Error::Protocol);
            }
            let turn = matches!(
                told,
                Door::Welcome { .. } | Door::Wrong { .. } | Door::Failed { .. }
            );
            may_ask.store(turn, Ordering::Relaxed);
            let end = match told {
                Door::Open => Some(Ok(())),
                Door::Refused => Some(Err(Error::Closed)),
                _ => None,
            };
            notify(Event::Door(told));
            if let Some(end) = end {
                return end;
            }
            told = read(&mut reader).await?;
        }
    };
    let send = async {
        while let Some(command) = commands.recv().await {
            if let Command::Door(ask) = command
                && may_ask.swap(false, Ordering::Relaxed)
            {
                write(&mut writer, &ask).await?;
            }
        }
        Err(Error::Closed)
    };
    tokio::select! {
        result = receive => result,
        result = send => result,
    }
}
