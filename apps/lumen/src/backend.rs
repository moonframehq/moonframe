//! One native Moonkit session per CLI process or chat worker.
// keep-sorted start
mod history;
#[cfg(test)]
mod tests;
// keep-sorted end
use {
    history::{Compaction, History},
    moonkit_harness::{Approval, Host, RunnerEvent, ToolHookAction, ToolOutcome, Turn},
    moonkit_llm::{ChatMessage, LlmProvider, ProviderIdentity, ToolCall},
    moonkit_providers::{Endpoint, Protocol, Provider},
    serde::Serialize,
    serde_json::Value,
    std::{
        io,
        path::PathBuf,
        sync::{Arc, Mutex},
        time::Duration,
    },
    tokio_util::sync::CancellationToken,
};

use crate::{
    pane::{self, Section},
    report::{self, tool as report_tool},
    tools::Workspace,
};
pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub(super) const OPENAI: &str = "https://api.openai.com/v1";

pub(super) struct Config {
    pub base: String,
    pub model: String,
    pub workspace: Option<PathBuf>,
    pub create: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Update {
    // keep-sorted start
    Delta {
        text: String,
    },
    // Headless sessions never offer the pane.
    #[serde(skip)]
    Panel(Section),
    #[serde(skip)]
    Report(report::Draft),
    Tool {
        name: String,
        path: String,
        #[serde(rename = "success")]
        status: ToolStatus,
    },
    // keep-sorted end
}

#[derive(Debug)]
pub(super) enum ToolStatus {
    // keep-sorted start
    Done,
    Failed(&'static str),
    // keep-sorted end
}

// Headless consumers receive only the existing success flag.
impl Serialize for ToolStatus {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_bool(matches!(self, Self::Done))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Retry {
    // keep-sorted start
    RateLimit,
    Reconnect,
    // keep-sorted end
}

type RetryNotice = dyn Fn(Retry) + Send + Sync;

struct Direct<'a, F> {
    retry: Option<&'a RetryNotice>,
    send: F,
    stop: CancellationToken,
    error: Mutex<Option<io::Error>>,
    compaction: Compaction,
    pane: bool,
    report: bool,
    workspace: Option<Arc<Workspace>>,
}

#[async_trait::async_trait]
impl<F, Fut> Host for Direct<'_, F>
where
    F: Fn(Update) -> Fut + Send + Sync,
    Fut: Future<Output = io::Result<()>> + Send,
{
    async fn cancelled(&self) {
        self.stop.cancelled().await;
    }

    async fn before_compaction(
        &self,
        _: &ProviderIdentity,
        messages: &[ChatMessage],
    ) -> moonkit_harness::Result<()> {
        self.compaction.begin(messages.len());
        Ok(())
    }

    async fn before_llm_call(
        &self,
        _: &ProviderIdentity,
        messages: &mut Vec<ChatMessage>,
        _: &[Value],
    ) -> moonkit_harness::Result<()> {
        self.compaction.capture(messages);
        Ok(())
    }

    // Moonkit invokes this once per result in model order, including denials.
    async fn tool_result_persist(&self, call: &ToolCall, result: &Value) -> ToolHookAction {
        // Apply sections here rather than in execute: parallel calls may finish
        // out of order, and the last one for an id must win.
        if self.pane
            && call.name == pane::TOOL
            && result.get("error").is_none()
            && let Ok(section) = Section::parse(&call.arguments)
        {
            self.deliver(Update::Panel(section)).await;
            return ToolHookAction::Continue;
        }
        if self.report
            && call.name == report_tool::TOOL
            && result.get("error").is_none()
            && let Ok(draft) = report_tool::parse(&call.arguments)
        {
            self.deliver(Update::Report(draft)).await;
            return ToolHookAction::Continue;
        }
        self.deliver(Update::Tool {
            name: call.name.clone(),
            path: call.arguments["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            status: match result.get("error") {
                None => ToolStatus::Done,
                Some(_) if call.name == pane::TOOL && self.pane => {
                    ToolStatus::Failed("Panel update rejected")
                },
                Some(_) if call.name == report_tool::TOOL && self.report => {
                    ToolStatus::Failed("Draft rejected")
                },
                Some(error) => ToolStatus::Failed(crate::tools::failure_hint(error)),
            },
        })
        .await;
        ToolHookAction::Continue
    }

    fn event(&self, event: RunnerEvent) {
        if let RunnerEvent::RetryingAfterError { error, .. } = event
            && let Some(notify) = self.retry
        {
            use moonkit_llm::Error;
            notify(match error {
                Error::RateLimited { .. } | Error::Http { status: 429 } => Retry::RateLimit,
                _ => Retry::Reconnect,
            });
        }
    }

    async fn stream_delta(&self, event: RunnerEvent) {
        if let RunnerEvent::TextDelta(text) = event {
            self.deliver(Update::Delta { text }).await;
        }
    }

    async fn sleep(&self, delay: Duration) {
        tokio::time::sleep(delay).await;
    }

    async fn approve(&self, call: &ToolCall) -> Approval {
        // The pane only changes the display, so it needs no permission.
        if self.pane && call.name == pane::TOOL {
            return Approval::Allow;
        }
        // A draft stays here until the user reviews and submits it.
        if self.report && call.name == report_tool::TOOL {
            return Approval::Allow;
        }
        if self
            .workspace
            .as_ref()
            .is_some_and(|w| w.allows(&call.name, &call.arguments))
        {
            return Approval::Allow;
        }
        Approval::Deny("outside workspace permissions".into())
    }

    async fn execute(&self, call: &ToolCall) -> ToolOutcome {
        if self.pane && call.name == pane::TOOL {
            return match Section::parse(&call.arguments) {
                Ok(_) => ToolOutcome::Success("ok".into()),
                Err(reason) => ToolOutcome::Failure(reason),
            };
        }
        if self.report && call.name == report_tool::TOOL {
            return match report_tool::parse(&call.arguments) {
                Ok(_) => ToolOutcome::Success(
                    "Draft saved, not sent. The user types /report to review it.".into(),
                ),
                Err(reason) => ToolOutcome::Failure(reason.into()),
            };
        }
        let Some(workspace) = self.workspace.clone() else {
            return ToolOutcome::Failure("workspace disabled".into());
        };
        let name = call.name.clone();
        let args = call.arguments.clone();
        let stop = self.stop.clone();
        let result = tokio::task::spawn_blocking(move || {
            if stop.is_cancelled() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            workspace.run(&name, &args)
        })
        .await;
        match result {
            Ok(Ok(value)) => ToolOutcome::Success(value),
            Ok(Err(err)) => ToolOutcome::Failure(crate::tools::failure_message(err)),
            Err(_) => ToolOutcome::Failure("tool worker failed".into()),
        }
    }
}

impl<F, Fut> Direct<'_, F>
where
    F: Fn(Update) -> Fut,
    Fut: Future<Output = io::Result<()>>,
{
    async fn deliver(&self, update: Update) {
        if self.stop.is_cancelled() {
            return;
        }
        if let Err(error) = (self.send)(update).await {
            self.error.lock().unwrap().get_or_insert(error);
            self.stop.cancel();
        }
    }
}

pub(super) struct Session {
    endpoint: Endpoint,
    model: Option<Arc<Provider>>,
    catalog: Option<crate::codex::Catalog>,
    workspace: Option<Arc<Workspace>>,
    schemas: Vec<Value>,
    pane: bool,
    report: bool,
    history: History,
    retry: Option<Box<RetryNotice>>,
}

impl Session {
    pub fn open(config: Config) -> Result<Self> {
        let key = if config.base.trim_end_matches('/') == OPENAI {
            Some(
                std::env::var("OPENAI_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("set OPENAI_API_KEY for OpenAI")?,
            )
        } else {
            std::env::var("LM_API_KEY").ok()
        };
        let endpoint = Endpoint::new("lumen", &config.base, key.as_deref())?
            .with_protocol(Protocol::Responses);
        let workspace = config
            .workspace
            .map(|path| Workspace::open(&path, config.create).map(Arc::new))
            .transpose()?;
        let schemas = workspace.as_ref().map(|w| w.schemas()).unwrap_or_default();
        Ok(Self {
            model: Some(Arc::new(endpoint.model(&config.model))),
            endpoint,
            catalog: None,
            workspace,
            schemas,
            pane: false,
            report: false,
            history: History::default(),
            retry: None,
        })
    }

    pub fn codex(account: crate::codex::Account) -> Self {
        Self {
            endpoint: account.endpoint,
            catalog: Some(account.catalog),
            model: None,
            workspace: None,
            schemas: Vec::new(),
            pane: false,
            report: false,
            history: History::default(),
            retry: None,
        }
    }

    pub fn on_retry(&mut self, notify: impl Fn(Retry) + Send + Sync + 'static) {
        self.retry = Some(Box::new(notify));
    }

    pub fn has_workspace(&self) -> bool {
        self.workspace.is_some()
    }

    /// Offer the side pane. Only a UI that can draw it should call this.
    pub fn enable_pane(&mut self) {
        if !self.pane {
            self.pane = true;
            self.schemas.push(pane::schema());
        }
    }

    /// Let the agent draft a `/report`. Only for a UI that can show it.
    pub fn enable_report(&mut self) {
        if !self.report {
            self.report = true;
            self.schemas.push(report_tool::schema());
        }
    }

    pub async fn models(&self) -> std::result::Result<Vec<String>, &'static str> {
        if let Some(catalog) = &self.catalog {
            return catalog.load().await;
        }
        self.endpoint
            .discover()
            .await
            .map(|models| models.into_iter().map(|model| model.id).collect())
            .map_err(|_| "Could not load provider models")
    }

    pub fn select(&mut self, id: &str) {
        if self.model.as_ref().is_none_or(|model| model.id() != id) {
            self.model = Some(Arc::new(self.endpoint.model(id)));
        }
    }

    pub async fn turn<Fut: Future<Output = io::Result<()>> + Send>(
        &mut self,
        prompt: String,
        stop: CancellationToken,
        send: impl Fn(Update) -> Fut + Send + Sync,
    ) -> Result<String> {
        let model = self.model.as_ref().ok_or("choose a model first")?;
        let messages = self.history.request(model.id(), prompt);
        let mut turn = Turn::new(model.clone(), messages);
        // The next before_llm_call after compaction must be the actual retry.
        // Deterministic compaction never issues an intervening summary request.
        turn.compaction.mode = moonkit_llm::CompactionMode::Deterministic;
        turn.tools.clone_from(&self.schemas);
        turn.limits.max_tool_result_bytes = crate::tools::RESULT_LIMIT;
        let host = Direct {
            retry: self.retry.as_deref(),
            workspace: self.workspace.clone(),
            stop,
            error: Mutex::default(),
            compaction: Compaction::default(),
            pane: self.pane,
            report: self.report,
            send,
        };
        let result = moonkit_harness::run(turn, &host).await;
        if let Some(error) = host.error.into_inner().unwrap() {
            return Err(error.into());
        }
        let result = result?;
        self.history
            .commit(model.id(), result.messages, host.compaction);
        Ok(result.text)
    }
}
