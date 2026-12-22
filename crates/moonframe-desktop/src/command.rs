use {
    crate::{
        BoundedReader, Error, Kind, ObjectId, ObjectRef, Reporter, RequestId, identifiers,
        registry::Redemption,
    },
    serde::{Deserialize, Serialize},
};

identifiers!(CommandId, InstanceId);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    App,
    Document,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Preview,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum InputSpec {
    None,
    One { kind: Kind, representation: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandSpec {
    pub id: CommandId,
    pub scope: Scope,
    pub title_key: String,
    pub input: InputSpec,
    pub effect: Effect,
}

impl CommandSpec {
    pub fn play_wav() -> Self {
        Self {
            id: CommandId("audio.play-object".into()),
            scope: Scope::App,
            title_key: "player.play".into(),
            input: InputSpec::One {
                kind: Kind::audio(),
                representation: "audio/wav".into(),
            },
            effect: Effect::Preview,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandRef {
    pub instance: InstanceId,
    pub command: CommandId,
    #[serde(with = "crate::decimal")]
    pub generation: u64,
    pub document: Option<ObjectId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub request: RequestId,
    pub target: CommandRef,
    pub object: Option<ObjectRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub target: CommandRef,
    pub spec: CommandSpec,
    pub enabled: bool,
}

/// Unforgeable and consumed by open. The client cannot supply a path.
pub struct AdmittedInput(pub(crate) Option<Redemption>);

impl AdmittedInput {
    pub fn object(&self) -> Option<&ObjectRef> {
        self.0.as_ref().map(|grant| &grant.object)
    }

    pub fn open(self) -> Result<BoundedReader, Error> {
        self.0.ok_or(Error::Invalid)?.open()
    }
}

/// Called exactly once per admitted request on the worker invoking the client.
/// Retain the reporter when completing asynchronously.
pub trait CommandHandler: Send + Sync {
    fn start(&self, input: AdmittedInput, operation: Reporter) -> Result<(), Error>;
}
