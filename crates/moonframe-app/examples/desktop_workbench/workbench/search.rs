//! Worker-side search for this shell. Only the last page can be activated.
use {
    super::{
        Catalog, CommandSpec, Data, DesktopRuntime, Error, Handle, Kind, Origin, RequestId, SHELL,
    },
    moonframe_desktop::{
        ChangeGuard, CommandRef, DesktopSearch, MAX_SEARCH_RESULTS, SearchEntry, SearchId,
        SearchKind, search_projection,
    },
    std::sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    // keep-sorted start
    Cabinet { key: String, wav: bool },
    Play(CommandRef),
    Runtime(Box<SearchId>),
    // keep-sorted end
}

type Row = SearchEntry<Target>;

struct Scope {
    revision: i64,
    search: DesktopSearch,
    originals: Vec<SearchEntry<SearchId>>,
    rows: Vec<Row>,
}

// Use the same bounded, path-free listing Cabinet shows, including non-audio
// files. Cabinet rotates WAV keys on replacement and other keys on rescan.
fn cabinet(catalog: &Catalog, rows: &mut Vec<Row>) {
    let listing = catalog.latest();
    let Some(Data::List(files)) = listing
        .as_ref()
        .and_then(|m| m.get("cabinet"))
        .and_then(|c| c.get("files"))
    else {
        return;
    };
    for file in files {
        let Some(label) = file.get("name").and_then(Data::as_str) else {
            continue;
        };
        let Some(key) = file.get("key").and_then(Data::as_str) else {
            continue;
        };
        if label.len() > 128 || label.trim().is_empty() || label.chars().any(char::is_control) {
            continue;
        }
        rows.push(SearchEntry {
            id: Target::Cabinet {
                key: key.into(),
                wav: file.get("wav").and_then(Data::as_bool) == Some(true),
            },
            label: label.into(),
            kind: SearchKind::Collection,
            source: "Cabinet · Recordings".into(),
        });
    }
}

fn scope(runtime: &DesktopRuntime, catalog: &Catalog) -> Result<Scope, Error> {
    let revision = catalog.revision();
    let mut search = DesktopSearch::new(runtime);
    for app in runtime.installed() {
        search.add_application(runtime, &app.app)?;
    }
    for item in runtime.shelf().list(None, 16)?.items {
        // A revoked or offline item doesn't prevent searching the rest.
        let _ = search.add_object(runtime, &item);
    }
    let mut rows = Vec::new();
    let originals = search.query(runtime, "", MAX_SEARCH_RESULTS)?;
    for entry in &originals {
        let source = match entry.kind {
            SearchKind::Application => "Application",
            SearchKind::Object => "Shared shelf",
            _ => continue,
        };
        rows.push(SearchEntry {
            id: Target::Runtime(Box::new(entry.id.clone())),
            kind: entry.kind,
            label: entry.label.clone(),
            source: source.into(),
        });
    }
    commands(runtime, &mut rows)?;
    cabinet(catalog, &mut rows);
    Ok(Scope {
        revision,
        search,
        originals,
        rows,
    })
}

fn commands(runtime: &DesktopRuntime, rows: &mut Vec<Row>) -> Result<(), Error> {
    // This navigates to the existing Play button. There is deliberately
    // no pre-approved invocation or object grant to add to DesktopSearch.
    for candidate in runtime.directory().eligible(
        &Kind::audio(),
        "audio/wav",
        Some(&CommandSpec::play_wav().id),
    )? {
        if candidate.offer.enabled {
            rows.push(SearchEntry {
                id: Target::Play(candidate.offer.target),
                kind: SearchKind::Command,
                label: format!("Play with {}", candidate.app_title),
                source: "Command".into(),
            });
        }
    }
    Ok(())
}

fn destination(
    row: &Row,
    scope: &Scope,
    runtime: &DesktopRuntime,
    catalog: &Catalog,
) -> Result<Data, Error> {
    let (kind, key) = match &row.id {
        Target::Cabinet { key, wav } => {
            if *wav {
                catalog.selected(key)?.describe_file()?;
            }
            ("file", key.as_str())
        },
        Target::Play(_) => {
            let mut current = Vec::new();
            commands(runtime, &mut current)?;
            if !current.contains(row) {
                return Err(Error::Stale);
            }
            ("command", "")
        },
        Target::Runtime(id) => {
            let original = scope
                .originals
                .iter()
                .find(|r| &r.id == id.as_ref())
                .ok_or(Error::Stale)?;
            scope.search.recheck(runtime, original)?;
            match &original.id {
                SearchId::Application { .. } => ("app", ""),
                SearchId::Object { item, .. } => ("shelf", item.as_str()),
                _ => return Err(Error::Invalid),
            }
        },
    };
    // Every completed Cabinet listing, directory or shelf change rotates
    // this revision, even if a row comes back with the same label.
    if scope.revision != catalog.revision() {
        return Err(Error::Stale);
    }
    Ok(Data::map([("kind", kind.into()), ("key", key.into())]))
}

pub(super) struct Finder {
    _directory: ChangeGuard,
    _shelf: ChangeGuard,
    scope: Option<Scope>,
    shown: Vec<(String, Row)>,
    owner: Option<Origin>,
}

impl Finder {
    pub(super) fn new(runtime: &DesktopRuntime, catalog: &Arc<Catalog>, ui: &Handle) -> Self {
        let catalog = catalog.clone();
        let ui = ui.clone();
        let notify = Arc::new(move || catalog.changed(&ui, None));
        Self {
            _directory: runtime.directory().on_change(notify.clone()),
            _shelf: runtime.shelf().on_change(notify),
            scope: None,
            shown: Vec::new(),
            owner: None,
        }
    }

    fn query(
        &mut self,
        runtime: &DesktopRuntime,
        catalog: &Catalog,
        text: &str,
    ) -> Result<Data, Error> {
        if self
            .scope
            .as_ref()
            .is_none_or(|s| s.revision != catalog.revision())
        {
            self.scope = Some(scope(runtime, catalog)?);
        }
        let page = self.scope.as_ref().ok_or(Error::Unavailable)?;
        let mut results = Vec::new();
        let batch = RequestId::random();
        for row in search_projection(&page.rows, text, MAX_SEARCH_RESULTS)? {
            let token = format!("{batch}-{}", results.len());
            let kind = match row.kind {
                SearchKind::Application => "app",
                SearchKind::Collection => "file",
                SearchKind::Command => "command",
                SearchKind::Object => "shelf",
            };
            results.push(Data::map([
                ("token", token.clone().into()),
                ("kind", kind.into()),
                ("label", row.label.clone().into()),
                ("source", row.source.clone().into()),
            ]));
            self.shown.push((token, row.clone()));
        }
        if page.revision != catalog.revision() {
            self.shown.clear();
            return Err(Error::Stale);
        }
        Ok(Data::List(results))
    }

    fn reveal(
        &mut self,
        runtime: &DesktopRuntime,
        catalog: &Catalog,
        token: &str,
    ) -> Result<Data, Error> {
        let shown = std::mem::take(&mut self.shown);
        let (_, row) = shown
            .iter()
            .find(|(id, _)| id == token)
            .ok_or(Error::Stale)?;
        let scope = self.scope.take().ok_or(Error::Stale)?;
        destination(row, &scope, runtime, catalog)
    }

    pub(super) fn receive(
        &mut self,
        runtime: &DesktopRuntime,
        catalog: &Catalog,
        ui: &Handle,
        action: &str,
        msg: &Data,
    ) {
        let field = |key| msg.get(key).and_then(Data::as_str).unwrap_or_default();
        let (key, response) = match action {
            "search" => {
                if self.owner != Some(ui.origin()) {
                    self.scope = None;
                }
                self.owner = Some(ui.origin());
                self.shown.clear();
                ("results", self.query(runtime, catalog, field("text")))
            },
            _ if self.owner != Some(ui.origin()) => return,
            "reveal" => ("destination", self.reveal(runtime, catalog, field("token"))),
            _ => {
                self.shown.clear();
                self.scope = None;
                self.owner = None;
                return;
            },
        };
        ui.send(
            SHELL,
            Data::map([
                ("search_reply", field("request").into()),
                (key, response.unwrap_or(Data::Nil)),
            ]),
        );
    }
}
