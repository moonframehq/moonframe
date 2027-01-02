//! One native Moonkit session per CLI process or chat worker.
mod history;
#[cfg(test)]
mod tests;
use {
    history::{Compaction, History},
    moonkit_harness::{Approval, Host, RunnerEvent, ToolHookAction, ToolOutcome, Turn},
    moonkit_llm::{ChatMessage, ProviderIdentity, ToolCall},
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

use crate::tools::Workspace;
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
    Tool {
        name: String,
        path: String,
        success: bool,
    },
    // keep-sorted end
}

struct Direct<F> {
    send: F,
    stop: CancellationToken,
    error: Mutex<Option<io::Error>>,
    compaction: Compaction,
    workspace: Option<Arc<Workspace>>,
}

#[async_trait::async_trait]
impl<F, Fut> Host for Direct<F>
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
        self.deliver(Update::Tool {
            name: call.name.clone(),
            path: call.arguments["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            success: result.get("error").is_none(),
        })
        .await;
        ToolHookAction::Continue
    }

    fn event(&self, _: RunnerEvent) {}

    async fn stream_delta(&self, event: RunnerEvent) {
        if let RunnerEvent::TextDelta(text) = event {
            self.deliver(Update::Delta { text }).await;
        }
    }

    async fn sleep(&self, delay: Duration) {
        tokio::time::sleep(delay).await;
    }

    async fn approve(&self, call: &ToolCall) -> Approval {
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
            Ok(Err(err)) => ToolOutcome::Failure(err.to_string()),
            Err(_) => ToolOutcome::Failure("tool worker failed".into()),
        }
    }
}

impl<F, Fut> Direct<F>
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
    model: Arc<Provider>,
    workspace: Option<Arc<Workspace>>,
    schemas: Vec<Value>,
    history: History,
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
            model: Arc::new(endpoint.model(&config.model)),
            workspace,
            schemas,
            history: History::default(),
        })
    }

    pub async fn turn<Fut: Future<Output = io::Result<()>> + Send>(
        &mut self,
        prompt: String,
        stop: CancellationToken,
        send: impl Fn(Update) -> Fut + Send + Sync,
    ) -> Result<String> {
        let mut turn = Turn::new(self.model.clone(), self.history.request(prompt));
        // The next before_llm_call after compaction must be the actual retry.
        // Deterministic compaction never issues an intervening summary request.
        turn.compaction.mode = moonkit_llm::CompactionMode::Deterministic;
        turn.tools.clone_from(&self.schemas);
        turn.limits.max_tool_result_bytes = crate::tools::RESULT_LIMIT;
        let host = Direct {
            workspace: self.workspace.clone(),
            stop,
            error: Mutex::default(),
            compaction: Compaction::default(),
            send,
        };
        let result = moonkit_harness::run(turn, &host).await;
        if let Some(error) = host.error.into_inner().unwrap() {
            return Err(error.into());
        }
        let result = result?;
        self.history.commit(result.messages, host.compaction);
        Ok(result.text)
    }
}
