//! One native Moonkit session per CLI process or chat worker.
use moonkit_harness::{Approval, Host, RunnerEvent, ToolOutcome, Turn};
use moonkit_llm::{ChatMessage, ToolCall};
use moonkit_providers::{Endpoint, Protocol, Provider};
use serde::Serialize;
use serde_json::Value;
use std::{path::PathBuf, sync::Arc, time::Duration};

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
    workspace: Option<Arc<Workspace>>,
}

#[async_trait::async_trait]
impl<F: Fn(Update) + Send + Sync> Host for Direct<F> {
    fn event(&self, _: RunnerEvent) {}

    async fn stream_delta(&self, event: RunnerEvent) {
        if let RunnerEvent::TextDelta(text) = event {
            (self.send)(Update::Delta { text });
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
        let result = tokio::task::spawn_blocking(move || workspace.run(&name, &args)).await;
        (self.send)(Update::Tool {
            name: call.name.clone(),
            path: call.arguments["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            success: matches!(result, Ok(Ok(_))),
        });
        match result {
            Ok(Ok(value)) => ToolOutcome::Success(value),
            Ok(Err(err)) => ToolOutcome::Failure(err.to_string()),
            Err(_) => ToolOutcome::Failure("tool worker failed".into()),
        }
    }
}

pub(super) struct Session {
    model: Arc<Provider>,
    workspace: Option<Arc<Workspace>>,
    schemas: Vec<Value>,
    history: Vec<ChatMessage>,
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
            history: Vec::new(),
        })
    }

    pub async fn turn(
        &mut self,
        prompt: String,
        send: impl Fn(Update) + Send + Sync,
    ) -> Result<String> {
        // Keep the last complete history intact on cancellation or provider errors.
        let mut messages = self.history.clone();
        messages.push(ChatMessage::user(prompt));
        let mut turn = Turn::new(self.model.clone(), messages);
        turn.tools.clone_from(&self.schemas);
        let host = Direct {
            workspace: self.workspace.clone(),
            send,
        };
        let result = moonkit_harness::run(turn, &host).await?;
        self.history = result.messages;
        Ok(result.text)
    }
}
