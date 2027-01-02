use {
    serde::Deserialize,
    std::{collections::HashSet, env, fs::File, io::Read, path::Path, process::Command},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    targets: Vec<Target>,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Target {
    // keep-sorted start
    Local { id: String, local: Local },
    Ssh { id: String, ssh: Ssh },
    // keep-sorted end
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Local {
    program: String,
    config: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ssh {
    destination: String,
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn valid_alias(alias: &str) -> bool {
    alias.len() <= 253 && alias.split('.').all(valid_id)
}

impl Target {
    pub(crate) fn load(id: &str) -> Result<Self, &'static str> {
        let home = env::var_os("HOME")
            .filter(|s| Path::new(s).is_absolute())
            .ok_or("missing absolute HOME")?;
        let file = File::open(Path::new(&home).join(".config/simple/targets.json"))
            .map_err(|_| "cannot open targets.json")?;
        let mut bytes = Vec::new();
        file.take(crate::LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "cannot read targets.json")?;
        Self::parse(id, &bytes)
    }

    fn parse(id: &str, bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() as u64 > crate::LIMIT {
            return Err("targets.json too large");
        }
        // Serde also decodes named structs from positional arrays. Require
        // objects, then decode the original bytes to catch duplicate fields.
        let raw: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| "invalid targets.json")?;
        let entries = raw["targets"].as_array().ok_or("expected targets array")?;
        if entries
            .iter()
            .any(|entry| !entry["local"].is_object() && !entry["ssh"].is_object())
        {
            return Err("expected local or ssh object");
        }
        let config: Config = serde_json::from_slice(bytes).map_err(|_| "invalid targets.json")?;
        let mut seen = HashSet::new();
        for target in &config.targets {
            if !valid_id(target.id()) || !seen.insert(target.id()) {
                return Err("invalid or duplicate target ID");
            }
            match target {
                Self::Local { local, .. } => {
                    for path in [&local.program, &local.config] {
                        if !Path::new(path).is_absolute() || path.contains('\0') {
                            return Err("expected absolute worker and config paths");
                        }
                    }
                },
                Self::Ssh { ssh, .. } if !valid_alias(&ssh.destination) => {
                    return Err("invalid SSH alias");
                },
                Self::Ssh { .. } => {},
            }
        }
        config
            .targets
            .into_iter()
            .find(|t| t.id() == id)
            .ok_or("unknown target")
    }

    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Local { id, .. } | Self::Ssh { id, .. } => id,
        }
    }

    pub(crate) fn command(&self) -> Command {
        match self {
            Self::Local { local, .. } => {
                let mut cmd = Command::new(&local.program);
                cmd.args(["serve", "--config", &local.config]);
                cmd
            },
            Self::Ssh { ssh, .. } => {
                let mut cmd = Command::new("ssh");
                cmd.args([
                    "-T",
                    "-oBatchMode=yes",
                    "-oStrictHostKeyChecking=yes",
                    "-oForwardAgent=no",
                    "-oForwardX11=no",
                    "-oClearAllForwardings=yes",
                    "-oControlPath=none",
                    "-oConnectionAttempts=1",
                    "-oUpdateHostKeys=no",
                    "--",
                    &ssh.destination,
                    "simple-worker serve",
                ]);
                cmd
            },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::config::{Target, valid_id},
        serde_json::json,
    };

    #[test]
    fn stable_ids() {
        for id in ["", "-bad", "_bad", "é", "a.b", "a\n", &"b".repeat(65)] {
            assert!(!valid_id(id));
        }
        assert!(valid_id("0_f-A"));
        assert!(valid_id(&"x".repeat(64)));
    }

    #[test]
    fn fail_closed_on_ambiguous_or_invalid_config() {
        let ssh = json!({"id":"x","ssh":{"destination":"box"}});
        for entries in [
            json!([ssh, ssh]),
            json!([{"id":"x","local":["/bin/a","/cfg"]}]),
            json!([{"id":"x","ssh":["box"]}]),
            json!([ssh,{"id":"b","local":{"program":"relative","config":"/cfg"}}]),
            json!([{"id":"x","ssh":{"destination":"box","flags":[]}}]),
            json!([{"id":"x","ssh":{"destination":"box"},"local":{"program":"/bin/a","config":"/cfg"}}]),
            json!([{"id":"x","ssh":{"destination":"box"},"local":null}]),
        ] {
            assert!(Target::parse("x", json!({"targets":entries}).to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn ssh_command_is_fixed() {
        let parse = |dest: &str| {
            Target::parse(
                "x",
                json!({"targets":[{"id":"x","ssh":{"destination":dest}}]})
                    .to_string()
                    .as_bytes(),
            )
        };
        for alias in [
            "",
            "-oProxyCommand=x",
            "user@box",
            "box:22",
            "a b",
            "box\n",
            "box;id",
            "a/b",
            "a.-x",
        ] {
            assert!(parse(alias).is_err());
        }
        let cmd = parse("trusted-1.lab").unwrap().command();
        assert_eq!(cmd.get_program(), "ssh");
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.ends_with(&["--", "trusted-1.lab", "simple-worker serve"]));
        for opt in [
            "-T",
            "-oBatchMode=yes",
            "-oStrictHostKeyChecking=yes",
            "-oForwardAgent=no",
            "-oControlPath=none",
        ] {
            assert!(args.contains(&opt));
        }
    }
}
