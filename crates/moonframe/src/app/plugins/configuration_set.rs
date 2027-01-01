//! Configuration sets from the native file picker or a confirmed HTTPS URL.
//! Preview and install use the same in-memory snapshot, even if the file changes.

use {
    crate::{app::MoonframeApp, packages::repositories, settings},
    gpui_kit::{AnyWindowHandle, AppContext, AsyncApp, Context, PathPromptOptions, PromptLevel},
    moonframe_core::Data,
    moonframe_mcp_servers::configuration_set::Servers,
    serde::{Deserialize, Serialize},
    std::{
        collections::BTreeSet,
        fs::File,
        io::Read,
        path::{Path, PathBuf},
    },
    url::Url,
};

fn simple() -> bool {
    moonframe_providers::profile().unwrap_or(&crate::identity().name) == "simple"
}

/// Consume this link before the shell or any plugins receive app/url.
pub(in crate::app) fn handle_link(
    app: &mut MoonframeApp,
    link: &Data,
    cx: &mut Context<MoonframeApp>,
) -> bool {
    if !simple() || !matches!(link.get("host"), Some(Data::String(host)) if host == "configure") {
        return false;
    }
    let url = match link.get("query").and_then(|query| query.get("url")) {
        Some(Data::String(url)) => url.clone(),
        _ => String::new(),
    };
    from_url(app, url, cx);
    true
}

pub(super) fn choose(_: &mut MoonframeApp, cx: &mut Context<MoonframeApp>) {
    if !simple() {
        return;
    }
    let pick = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Review Configuration Set".into()),
    });
    cx.spawn(async move |this, cx| {
        let Ok(Ok(Some(paths))) = pick.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update(cx, |app, cx| begin(app, Source::File(path), cx));
    })
    .detach();
}

pub(super) fn from_url(app: &mut MoonframeApp, url: String, cx: &mut Context<MoonframeApp>) {
    if simple() {
        begin(app, Source::Web(url.trim().to_owned()), cx);
    }
}

enum Source {
    File(PathBuf),
    Web(String),
}

impl Source {
    fn read(self) -> Result<Set, String> {
        let url = match self {
            Self::File(path) => return Set::read(&path),
            Self::Web(url) => url,
        };
        address(&url, false)?;
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(20)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .new_agent();
        let mut response = agent
            .get(&url)
            .call()
            .map_err(|_| "Could not download the configuration set.")?;
        if response.status().as_u16() != 200 {
            return Err(format!(
                "The server returned HTTP {}. Use a direct HTTPS link or download the file in your browser.",
                response.status().as_u16()
            ));
        }
        Set::parse(response.body_mut().as_reader())
    }
}

async fn confirm(
    window: AnyWindowHandle,
    title: &str,
    detail: &str,
    action: &str,
    cx: &mut AsyncApp,
) -> bool {
    let Ok(answer) = cx.update_window(window, |_, window, cx| {
        window.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &[action, "Cancel"],
            cx,
        )
    }) else {
        return false;
    };
    matches!(answer.await, Ok(0))
}

fn tell(window: AnyWindowHandle, title: &str, detail: &str, cx: &mut AsyncApp) {
    let _ = cx.update_window(window, |_, window, cx| {
        let _answer = window.prompt(PromptLevel::Info, title, Some(detail), &["OK"], cx);
    });
}

fn begin(app: &mut MoonframeApp, source: Source, cx: &mut Context<MoonframeApp>) {
    let Some(window) = cx
        .windows()
        .into_iter()
        .find(|w| w.window_id() == app.main_window)
    else {
        return;
    };
    let folders = app.folders.clone();
    cx.spawn(async move |this, cx| {
        if let Source::Web(url) = &source {
            if address(url, false).is_err() || url.len() > 2048 {
                tell(window, "Invalid configuration link",
                    "Copy a direct HTTPS URL without a username, password, query or fragment.", cx);
                return;
            }
            if !confirm(window, "Download this configuration for review?", url, "Download", cx).await {
                return;
            }
        }
        let result = cx.background_spawn(async move {
            let own = folders.own().ok_or("This session cannot save settings.")?;
            source.read()?.prepare(own)
        }).await;
        let plan = match result {
            Ok(plan) => plan,
            Err(error) => return tell(window, "Cannot install configuration set", &error, cx),
        };
        if !confirm(window, "Install configuration set?", &plan.review, "Install", cx).await {
            return;
        }
        let catalogs = !plan.set.repositories.is_empty();
        let mcp = !plan.set.mcp.is_empty();
        let installed = cx.background_spawn(async move { plan.install() }).await;
        // Catalogs are committed first. A later store can fail independently.
        if catalogs {
            cx.update(|cx| cx.set_global(crate::plugins_window::CatalogsImported));
        }
        let pending = match installed {
            Ok(names) => names,
            Err(error) => {
                let detail = format!("{error}\n\nEarlier changes may have been saved. You can safely retry the same file.");
                return tell(window, "Installation incomplete", &detail, cx);
            }
        };
        if mcp {
            let _ = this.update(cx, |app, cx| {
                app.hub.update(cx, |hub, _| {
                    let _ = hub.send_provider("mcp", "shell", Data::map([("look", true.into())]));
                });
                moonframe_providers::mcp::changed();
                #[cfg(feature = "connections")]
                if !pending.is_empty() {
                    app.show_settings(crate::settings_window::Page::Add, cx);
                }
            });
        }
        if cfg!(feature = "connections") && !pending.is_empty() {
            return;
        }
        let mut next = vec!["Your configuration has been saved.".to_owned()];
        if catalogs {
            next.push("Open Plugins to fetch the catalogs with your Git credentials.".into());
        }
        if !pending.is_empty() {
            next.push(format!("Sign in to {} under Connections.", pending.join(", ")));
        }
        tell(window, "Configuration set installed", &next.join("\n"), cx);
    }).detach();
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    version: u32,
    #[serde(default)]
    repositories: Vec<String>,
    #[serde(default)]
    mcp: Vec<Remote>,
    #[serde(default)]
    preferences: toml::Table,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Remote {
    name: String,
    url: String,
    auth: Option<String>,
    client_id: Option<String>,
    header: Option<String>,
}

struct Plan {
    own: PathBuf,
    set: Set,
    servers: Servers,
    review: String,
}

impl Plan {
    fn install(self) -> Result<Vec<String>, String> {
        repositories::register(&self.own, &self.set.repositories, false)?;
        let pending = self.servers.install()?;
        if !self.set.preferences.is_empty() {
            settings::update(&self.own.join("settings.toml"), |table| {
                self.set.merge(table)
            })?;
        }
        Ok(pending)
    }
}

fn printable(word: &str) -> bool {
    !word.is_empty() && word.bytes().all(|b| b.is_ascii_graphic())
}

fn address(raw: &str, git: bool) -> Result<(), String> {
    let invalid = "Use HTTPS without credentials, query or fragment, or ssh://git@host/path for a repository.";
    let url = Url::parse(raw).map_err(|_| invalid)?;
    let scheme = (raw.starts_with("https://") && url.username().is_empty() && !raw.contains('@'))
        || (git
            && raw.starts_with("ssh://git@")
            && url.username() == "git"
            && raw.matches('@').count() == 1);
    if !scheme
        || !printable(raw)
        || raw.contains('\\')
        || url.host_str().is_none()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid.into());
    }
    Ok(())
}

impl Set {
    fn read(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err("Choose a regular TOML file.".into());
        }
        Self::parse(File::open(path).map_err(|e| e.to_string())?)
    }

    fn parse(input: impl Read) -> Result<Self, String> {
        const LIMIT: u64 = 64 * 1024;
        let mut text = String::new();
        input
            .take(LIMIT + 1)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() as u64 > LIMIT {
            return Err("Configuration sets must fit in 64 KiB.".into());
        }
        toml::from_str(&text).map_err(|_| {
            "Invalid configuration set. Check the TOML fields and remove any credentials."
                .to_owned()
        })
    }

    fn prepare(self, own: PathBuf) -> Result<Plan, String> {
        if self.version != 1 {
            return Err("This build supports configuration set version 1.".into());
        }
        if cfg!(feature = "sealed") && !self.repositories.is_empty() {
            return Err("This build cannot add plugin repositories.".into());
        }
        let mut lines = Vec::new();
        for repo in &self.repositories {
            address(repo, true)?;
            lines.push(format!("Plugin repository · {repo}"));
        }
        if !self.repositories.is_empty() {
            lines.push("Plugins automatically fetches these repositories using your local Git credentials.".into());
        }
        let mut names = BTreeSet::new();
        for server in &self.mcp {
            address(&server.url, false)?;
            let auth = server.auth.as_deref().unwrap_or("oauth");
            if !names.insert(&server.name) || !printable(&server.name) {
                return Err("Give every MCP server a distinct name.".into());
            }
            if !matches!(auth, "oauth" | "none" | "bearer" | "header")
                || (auth == "header") != server.header.is_some()
                || (auth != "oauth" && server.client_id.is_some())
                || server
                    .client_id
                    .iter()
                    .chain(&server.header)
                    .any(|s| !printable(s))
            {
                return Err(format!("Check authentication for {}.", server.name));
            }
            let extra = server
                .client_id
                .as_ref()
                .or(server.header.as_ref())
                .map(|s| format!(" · {s}"))
                .unwrap_or_default();
            lines.push(format!(
                "MCP · {} · {auth}{extra}\n{}",
                server.name, server.url
            ));
        }
        for (key, value) in &self.preferences {
            let valid = match key.as_str() {
                settings::APPEARANCE => matches!(value.as_str(), Some("light" | "dark" | "system")),
                settings::ZOOM => value
                    .as_float()
                    .or_else(|| value.as_integer().map(|v| v as f64))
                    .is_some_and(|n| (0.8..=2.0).contains(&n)),
                settings::LIGHT_THEME | settings::DARK_THEME => {
                    value.as_str().is_some_and(|name| {
                        crate::themes::fits(name, key == settings::DARK_THEME).is_ok()
                    })
                },
                "show_unread_count" => value.is_bool(),
                _ => false,
            };
            if !valid {
                return Err(format!(
                    "Unsupported preference or invalid value for {key}."
                ));
            }
            lines.push(format!("Set {key} = {value}"));
        }
        if lines.is_empty() {
            return Err("This configuration set is empty.".into());
        }
        if !self.mcp.is_empty() {
            lines.push(
                "\nNew servers provide tools to all local chats. Only install sets you trust."
                    .into(),
            );
        }
        let review = lines.join("\n");
        if review.len() > 3000 {
            return Err("Too many changes to review. Split this set into smaller files.".into());
        }
        if !self.preferences.is_empty() {
            self.merge(&mut settings::read_table(&own.join("settings.toml"))?)?;
        }
        repositories::register(&own, &self.repositories, true)?;
        let values = self
            .mcp
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let servers = Servers::prepare(&values)?;
        Ok(Plan {
            own,
            set: self,
            servers,
            review,
        })
    }

    fn merge(&self, table: &mut toml::Table) -> Result<(), String> {
        for (key, value) in &self.preferences {
            let target = if key == "show_unread_count" {
                table
                    .entry("config")
                    .or_insert_with(|| toml::Value::Table(toml::Table::new()))
                    .as_table_mut()
                    .ok_or("Expected a [config] table in settings.toml.")?
            } else {
                &mut *table
            };
            target.insert(key.clone(), value.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {crate::app::plugins::configuration_set::Set, std::fs};

    #[cfg(not(feature = "sealed"))]
    #[test]
    fn configuration_set_registers_private_sources_offline_and_keeps_existing_refs() {
        let dir = tempfile::tempdir().unwrap();
        let example = include_str!("../../../../../apps/simple/configuration-set.example.toml");
        let mut set: Set = toml::from_str(example).unwrap();
        // Exercise the repository and preference stores in this isolated profile.
        set.mcp.clear();
        let path = dir.path().join("plugin-repositories.toml");
        let plan = set.prepare(dir.path().into()).unwrap();
        assert!(plan.review.contains("local Git credentials"));
        assert!(!path.exists());
        plan.install().unwrap();
        let before = fs::read_to_string(&path).unwrap();
        assert!(before.contains("ssh://git@github.com/example/team-plugins.git"));
        let conflict: Set = toml::from_str(
            "version=1\nrepositories=['https://github.com/example/team-plugins.git']",
        )
        .unwrap();
        assert!(conflict.prepare(dir.path().into()).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), before);
    }

    #[test]
    fn configuration_set_checks_theme_availability_and_appearance_before_install() {
        let dir = tempfile::tempdir().unwrap();
        for (slot, name, fits) in [
            ("light_theme", "Default", true),
            ("dark_theme", "Nord", true),
            ("light_theme", "Nord", false),
            ("dark_theme", "Catppuccin Latte", false),
            ("light_theme", "Not installed here", false),
        ] {
            let set: Set =
                toml::from_str(&format!("version=1\n[preferences]\n{slot}='{name}'")).unwrap();
            assert_eq!(
                set.prepare(dir.path().into()).is_ok(),
                fits,
                "{slot} = {name}"
            );
        }
        assert!(!dir.path().join("settings.toml").exists());
    }

    #[test]
    fn shared_link_rejects_credentials_and_never_echoes_them() {
        use crate::app::plugins::configuration_set::address;
        assert!(address("https://config.example.org/team.toml", false).is_ok());
        for url in [
            "https://user:secret@example.org/set",
            "https://example.org/set?key=secret",
            "https://example.org/set#secret",
            "http://example.org/set",
            "file:///tmp/set",
        ] {
            assert!(address(url, false).is_err());
        }
        for field in ["token", "password", "client_secret", "headers", "api_key"] {
            let raw = format!(
                "version=1\n[[mcp]]\nname='issues'\nurl='https://issues.test/mcp'\n{field}='private-value'"
            );
            let error = Set::parse(raw.as_bytes()).err().unwrap();
            assert!(!error.contains("private-value"));
        }
        assert!(Set::parse(&vec![b' '; 65537][..]).is_err());
    }

    #[test]
    fn configuration_set_previews_then_merges_the_reviewed_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("incoming.toml");
        let settings = dir.path().join("settings.toml");
        let old = "other = 42\n[config]\nkept = true";
        fs::write(&settings, old).unwrap();
        fs::write(
            &path,
            "version=1\n[preferences]\nappearance='dark'\nshow_unread_count=false",
        )
        .unwrap();
        let plan = Set::read(&path)
            .unwrap()
            .prepare(dir.path().into())
            .unwrap();
        assert!(plan.review.contains("dark"));
        assert_eq!(fs::read_to_string(&settings).unwrap(), old);
        fs::write(path, "version=2").unwrap();
        plan.install().unwrap();
        let saved: toml::Table = toml::from_str(&fs::read_to_string(settings).unwrap()).unwrap();
        assert_eq!(saved["other"].as_integer(), Some(42));
        assert_eq!(saved["appearance"].as_str(), Some("dark"));
        assert_eq!(saved["config"]["kept"].as_bool(), Some(true));
        assert_eq!(saved["config"]["show_unread_count"].as_bool(), Some(false));
    }

    #[test]
    fn configuration_set_rejects_unsafe_or_unknown_fields_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        for text in [
            "version=2",
            "version=1",
            "version=1\n[preferences]\nzoom=4",
            "version=1\n[preferences]\ntrust=true",
            "version=1\nrepositories=['file:///tmp/test']",
            "version=1\nrepositories=['https://token@host/repo']",
            "version=1\n[[mcp]]\nname='docs'\ncommand='run'",
            "version=1\n[[mcp]]\nname='docs'\nurl='https://a.test/?key=value'",
            "version=1\n[[mcp]]\nname='docs'\nurl='https://a.test/'\ntoken='value'",
        ] {
            if let Ok(set) = toml::from_str::<Set>(text) {
                assert!(set.prepare(dir.path().into()).is_err(), "{text}");
            }
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
