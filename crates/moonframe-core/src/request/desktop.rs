//! Static command and component contracts and local desktop requests.
//! The sender supplies no origin, credentials, handler, path or launch target.

use {
    crate::{
        Data, Error,
        read::{Cx, Read},
    },
    std::collections::{BTreeMap, BTreeSet},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopScope {
    App,
    Document,
}

/// A root command declaration. Only the host can bind this to an installed handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopCommand {
    pub id: String,
    pub title_key: String,
    pub scope: DesktopScope,
    pub kind: String,
    pub representation: String,
    pub effect: String,
}

/// Bounded layout hints declared by a root connected component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopComponentSize {
    pub min_width: u16,
    pub min_height: u16,
    pub default_width: u16,
    pub default_height: u16,
    pub max_width: Option<u16>,
    pub max_height: Option<u16>,
}

/// Public read-only state schema declared by a connected component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopStateSchema {
    pub name: String,
    pub version: u16,
    pub fields: Vec<String>,
}

/// A root connected component declaration. Opening a view never grants file
/// access, audio capture or recorder privileges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopComponent {
    pub id: String,
    pub version: u16,
    pub title_key: String,
    pub size: DesktopComponentSize,
    pub state_schema: DesktopStateSchema,
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Desktop {
    pub commands: Vec<DesktopCommand>,
    pub components: Vec<DesktopComponent>,
}

impl Read for Desktop {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        // Also rejects mixed array/map tables and applies the VM data budget.
        let data = <Data as Read>::read(value, cx)?;
        let fields = record(&data, &["commands", "components"]).map_err(|e| cx.fail(e))?;
        let commands = match fields.get("commands") {
            Some(Data::List(items)) if items.len() <= 64 => {
                let mut ids = BTreeSet::new();
                let mut parsed = Vec::with_capacity(items.len());
                for (offset, item) in items.iter().enumerate() {
                    let at = cx.key("commands").index(offset + 1);
                    let command = DesktopCommand::parse(item).map_err(|e| at.fail(e))?;
                    if !ids.insert(command.id.clone()) {
                        return Err(at.fail(format!("duplicate command id `{}`", command.id)));
                    }
                    parsed.push(command);
                }
                parsed
            },
            Some(Data::Map(empty)) if empty.is_empty() => Vec::new(),
            None if fields.contains_key("components") => Vec::new(),
            _ => return Err(cx.fail("desktop.commands must be a list of up to 64 commands")),
        };
        let components = match fields.get("components") {
            None => Vec::new(),
            Some(Data::Map(empty)) if empty.is_empty() => Vec::new(),
            Some(Data::List(items)) if items.len() <= 16 => {
                let mut ids = BTreeSet::new();
                let mut parsed = Vec::with_capacity(items.len());
                for (offset, item) in items.iter().enumerate() {
                    let at = cx.key("components").index(offset + 1);
                    let component = DesktopComponent::parse(item).map_err(|e| at.fail(e))?;
                    if !ids.insert(component.id.clone()) {
                        return Err(at.fail(format!("duplicate component id `{}`", component.id)));
                    }
                    parsed.push(component);
                }
                parsed
            },
            _ => return Err(cx.fail("desktop.components must be a list of up to 16 components")),
        };
        Ok(Self {
            commands,
            components,
        })
    }
}

impl DesktopCommand {
    fn parse(data: &Data) -> Result<Self, Error> {
        let fields = record(data, &["id", "title_key", "scope", "accepts", "effect"])?;
        let accepts = record(
            fields
                .get("accepts")
                .ok_or_else(|| Error::new("needs `accepts`"))?,
            &["kind", "representation"],
        )?;
        let scope = match token(fields, "scope")?.as_str() {
            "app" => DesktopScope::App,
            "document" => DesktopScope::Document,
            _ => return Err(Error::new("scope must be app or document")),
        };
        let effect = token(fields, "effect")?;
        if effect != "preview" {
            return Err(Error::new("only the preview effect is supported"));
        }
        let Some(Data::String(representation)) = accepts.get("representation") else {
            return Err(Error::new("needs a representation"));
        };
        let valid_part = |part: &str| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-+._".contains(&b))
        };
        if representation.len() > 128
            || !representation
                .split_once('/')
                .is_some_and(|(a, b)| valid_part(a) && valid_part(b))
        {
            return Err(Error::new(
                "representation must be a media type such as audio/wav",
            ));
        }
        Ok(Self {
            id: token(fields, "id")?,
            title_key: token(fields, "title_key")?,
            scope,
            kind: token(accepts, "kind")?,
            representation: representation.clone(),
            effect,
        })
    }
}

impl DesktopComponent {
    fn parse(data: &Data) -> Result<Self, Error> {
        let fields = record(data, &[
            "id",
            "version",
            "title_key",
            "size",
            "state_schema",
            "commands",
        ])?;
        let version = positive_u16(fields, "version")?;
        let size = DesktopComponentSize::parse(
            fields
                .get("size")
                .ok_or_else(|| Error::new("needs `size`"))?,
        )?;
        let state_schema = DesktopStateSchema::parse(
            fields
                .get("state_schema")
                .ok_or_else(|| Error::new("needs `state_schema`"))?,
        )?;
        let commands = match fields.get("commands") {
            Some(Data::Map(empty)) if empty.is_empty() => Vec::new(),
            Some(Data::List(items)) if items.len() <= 16 => {
                let mut seen = BTreeSet::new();
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let Some(Data::String(cmd)) = Some(item) else {
                        return Err(Error::new("component commands must be strings"));
                    };
                    if !matches!(cmd.as_str(), "pause" | "resume" | "seek" | "stop") {
                        return Err(Error::new(format!("unsupported transport command `{cmd}`")));
                    }
                    if !seen.insert(cmd.as_str()) {
                        return Err(Error::new(format!("duplicate component command `{cmd}`")));
                    }
                    out.push(cmd.clone());
                }
                out
            },
            _ => {
                return Err(Error::new(
                    "component needs a `commands` list of up to 16 items",
                ));
            },
        };
        Ok(Self {
            id: token(fields, "id")?,
            version,
            title_key: token(fields, "title_key")?,
            size,
            state_schema,
            commands,
        })
    }
}

impl DesktopComponentSize {
    fn parse(data: &Data) -> Result<Self, Error> {
        let fields = record(data, &[
            "min_width",
            "min_height",
            "default_width",
            "default_height",
            "max_width",
            "max_height",
        ])?;
        let min_width = positive_u16(fields, "min_width")?;
        let min_height = positive_u16(fields, "min_height")?;
        let default_width = positive_u16(fields, "default_width")?;
        let default_height = positive_u16(fields, "default_height")?;
        let max_width = optional_positive_u16(fields, "max_width")?;
        let max_height = optional_positive_u16(fields, "max_height")?;
        if default_width < min_width
            || default_height < min_height
            || max_width.is_some_and(|max| max < default_width)
            || max_height.is_some_and(|max| max < default_height)
        {
            return Err(Error::new("component size constraints are inconsistent"));
        }
        Ok(Self {
            min_width,
            min_height,
            default_width,
            default_height,
            max_width,
            max_height,
        })
    }
}

impl DesktopStateSchema {
    fn parse(data: &Data) -> Result<Self, Error> {
        let fields = record(data, &["name", "version", "fields"])?;
        let name = token(fields, "name")?;
        let version = positive_u16(fields, "version")?;
        let Some(Data::List(items)) = fields.get("fields") else {
            return Err(Error::new("state_schema.fields must be a non-empty list"));
        };
        if items.is_empty() || items.len() > 32 {
            return Err(Error::new("state_schema.fields must have 1 to 32 entries"));
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let Data::String(name) = item else {
                return Err(Error::new(
                    "state_schema.fields entries must be identifiers",
                ));
            };
            if !valid_token(name) || !seen.insert(name.as_str()) {
                return Err(Error::new(format!(
                    "invalid or duplicate schema field `{name}`"
                )));
            }
            out.push(name.clone());
        }
        Ok(Self {
            name,
            version,
            fields: out,
        })
    }
}

/// The workspace supplies the sender's generation before queueing. A request
/// parsed outside the workspace carries no valid origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopRequest {
    Choose {
        request: String,
        ticket: String,
        command: String,
        generation: u64,
    },
    Cancel {
        request: String,
        op: String,
        generation: u64,
    },
    Mount {
        component: String,
        op: String,
        target: Option<String>,
        read_only: bool,
        generation: u64,
    },
    Unmount {
        mount: String,
        generation: u64,
    },
    Visibility {
        mount: String,
        visible: bool,
        generation: u64,
    },
    Control {
        mount: String,
        command: String,
        frame: Option<u64>,
        generation: u64,
    },
}

impl DesktopRequest {
    pub(crate) fn bind(&mut self, owner_generation: u64) {
        match self {
            Self::Choose { generation, .. }
            | Self::Cancel { generation, .. }
            | Self::Mount { generation, .. }
            | Self::Unmount { generation, .. }
            | Self::Visibility { generation, .. }
            | Self::Control { generation, .. } => *generation = owner_generation,
        }
    }

    /// Side-effecting playback and mount grants require an interactive user gesture.
    pub(crate) const fn requires_gesture(&self) -> bool {
        matches!(
            self,
            Self::Choose { .. } | Self::Cancel { .. } | Self::Mount { .. } | Self::Control { .. }
        )
    }
}

pub(super) fn parse(msg: &Data) -> Result<DesktopRequest, Error> {
    match msg.get("method") {
        Some(Data::String(method)) if method == "choose" => {
            let fields = record(msg, &["method", "request", "ticket", "command"])?;
            Ok(DesktopRequest::Choose {
                request: token(fields, "request")?,
                ticket: token(fields, "ticket")?,
                command: token(fields, "command")?,
                generation: 0,
            })
        },
        Some(Data::String(method)) if method == "cancel" => {
            let fields = record(msg, &["method", "request", "op"])?;
            Ok(DesktopRequest::Cancel {
                request: token(fields, "request")?,
                op: token(fields, "op")?,
                generation: 0,
            })
        },
        Some(Data::String(method)) if method == "mount" => {
            let fields = record(msg, &["method", "component", "op", "target", "read_only"])?;
            let target = if fields.contains_key("target") {
                Some(token(fields, "target")?)
            } else {
                None
            };
            let read_only = match fields.get("read_only") {
                None => false,
                Some(Data::Bool(flag)) => *flag,
                _ => return Err(Error::new("desktop mount `read_only` must be a boolean")),
            };
            Ok(DesktopRequest::Mount {
                component: token(fields, "component")?,
                op: token(fields, "op")?,
                target,
                read_only,
                generation: 0,
            })
        },
        Some(Data::String(method)) if method == "unmount" => {
            let fields = record(msg, &["method", "mount"])?;
            Ok(DesktopRequest::Unmount {
                mount: token(fields, "mount")?,
                generation: 0,
            })
        },
        Some(Data::String(method)) if method == "visibility" => {
            let fields = record(msg, &["method", "mount", "visible"])?;
            let Some(Data::Bool(visible)) = fields.get("visible") else {
                return Err(Error::new("desktop visibility needs a boolean `visible`"));
            };
            Ok(DesktopRequest::Visibility {
                mount: token(fields, "mount")?,
                visible: *visible,
                generation: 0,
            })
        },
        Some(Data::String(method)) if method == "control" => {
            let fields = record(msg, &["method", "mount", "command", "frame"])?;
            let command = token(fields, "command")?;
            let frame = match command.as_str() {
                "seek" => Some(non_negative_u64(fields, "frame")?),
                "pause" | "resume" | "stop" => {
                    if fields.contains_key("frame") {
                        return Err(Error::new("desktop control `frame` is only valid for seek"));
                    }
                    None
                },
                _ => {
                    return Err(Error::new(
                        "desktop control command must be pause, resume, seek or stop",
                    ));
                },
            };
            Ok(DesktopRequest::Control {
                mount: token(fields, "mount")?,
                command,
                frame,
                generation: 0,
            })
        },
        _ => Err(Error::new(
            "app:desktop needs method choose, cancel, mount, unmount, visibility or control",
        )),
    }
}

type Record = BTreeMap<String, Data>;

fn record<'a>(data: &'a Data, allowed: &[&str]) -> Result<&'a Record, Error> {
    let Data::Map(fields) = data else {
        return Err(Error::new("desktop expects a record"));
    };
    if let Some(key) = fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(Error::new(format!("desktop: unknown key `{key}`")));
    }
    Ok(fields)
}

fn valid_token(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}

fn token(fields: &Record, key: &str) -> Result<String, Error> {
    match fields.get(key) {
        Some(Data::String(value)) if valid_token(value) => Ok(value.clone()),
        _ => Err(Error::new(format!(
            "desktop needs a 1–128 byte identifier in `{key}`"
        ))),
    }
}

fn positive_u16(fields: &Record, key: &str) -> Result<u16, Error> {
    let value = non_negative_u64(fields, key)?;
    u16::try_from(value)
        .ok()
        .filter(|&v| v > 0)
        .ok_or_else(|| Error::new(format!("desktop `{key}` must be between 1 and 65535")))
}

fn optional_positive_u16(fields: &Record, key: &str) -> Result<Option<u16>, Error> {
    if fields.contains_key(key) {
        positive_u16(fields, key).map(Some)
    } else {
        Ok(None)
    }
}

fn non_negative_u64(fields: &Record, key: &str) -> Result<u64, Error> {
    match fields.get(key) {
        Some(Data::Integer(n)) if *n >= 0 => Ok(*n as u64),
        Some(Data::Number(n)) if n.is_finite() && *n >= 0.0 && n.fract() == 0.0 => {
            if *n <= (1u64 << 53) as f64 {
                Ok(*n as u64)
            } else {
                Err(Error::new(format!(
                    "desktop `{key}` exceeds exact integer range"
                )))
            }
        },
        _ => Err(Error::new(format!(
            "desktop needs a non-negative integer in `{key}`"
        ))),
    }
}
