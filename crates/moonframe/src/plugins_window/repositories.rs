//! The plugin repositories the user added, each with what it lists: shown at
//! once as they were last fetched, then fetched again behind the window.

use {
    super::*,
    crate::packages::repositories::{self, Repository},
    std::{collections::HashSet, path::Path},
};

/// Where the row numbers of each repository's plugins start, apart from one
/// another's and the reviewed ones': more than any lists.
const APART: usize = 1_000;

/// Automatic refreshes and explicit retries share the same Git process budget.
const MAX_FETCHES: usize = 3;

#[derive(Default)]
pub(super) struct Repositories {
    found: Vec<Shown>,
    // A removed row may still have an outstanding fetch.
    running: HashSet<String>,
    /// How many times they were read: only the last shows.
    reads: usize,
}

struct Shown {
    repository: Repository,
    /// Queued or already running.
    fetching: bool,
    /// Why it was not fetched again.
    problem: Option<String>,
}

/// Where they are kept.
fn cache(own: &Path) -> PathBuf {
    // A test's own, never the user's.
    if cfg!(test) {
        return own.join("cache");
    }
    crate::paths::cache()
}

impl Repositories {
    fn next_fetch(&mut self, page: &page::Page) -> Option<String> {
        if page.hidden || self.running.len() >= MAX_FETCHES {
            return None;
        }
        let shown = self
            .found
            .iter()
            .find(|shown| shown.fetching && !self.running.contains(&shown.repository.id))?;
        let id = shown.repository.id.clone();
        self.running.insert(id.clone());
        Some(id)
    }

    pub(super) fn has(&self, id: &str) -> bool {
        self.found.iter().any(|shown| shown.repository.id == id)
    }

    pub(super) fn listing(&self, id: &str) -> Option<&Listing> {
        (self.found.iter())
            .filter(|shown| id.contains(&shown.repository.id))
            .flat_map(|shown| &shown.repository.plugins)
            .find(|listing| listing.id() == id)
    }
}

/// Adds the plugin repository at `address`; false if it is none.
pub(super) fn add(own: &Path, folders: &Folders, address: &str) -> Result<bool, String> {
    let added = repositories::add(own, &cache(own), address, Some(&folders.app_name()))?;
    Ok(added.is_some())
}

impl PluginsWindow {
    /// Reads them as last fetched, and fetches again those that were not for
    /// a while.
    pub(super) fn read_repositories(&mut self, cx: &mut Context<Self>) {
        if self.page.hidden {
            self.catalogs_pending = true;
            return;
        }
        let Some(own) = self.own.clone() else {
            return;
        };
        self.repositories.reads += 1;
        let reads = self.repositories.reads;
        let app = self.folders.app_name();
        let read = cx.background_executor().spawn(async move {
            let found = repositories::added(&own, &cache(&own), Some(&app))?;
            let pictures = found.iter().map(|one| tile::listed(&one.plugins));
            let pictures: tile::Named = pictures.flatten().collect();
            Ok::<_, String>((found, pictures))
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.repositories.reads != reads {
                    return;
                }
                match read {
                    Ok((found, pictures)) => this.show_repositories(found, pictures),
                    Err(problem) => this.problem = Some(problem),
                }
                this.draw_pictures(cx);
                this.start_fetches(cx);
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    fn show_repositories(&mut self, found: Vec<Repository>, pictures: tile::Named) {
        let mut before = std::mem::take(&mut self.repositories.found);
        for repository in found {
            let was = (before.iter()).position(|shown| shown.repository.id == repository.id);
            let was = was.map(|at| before.swap_remove(at));
            let fetching = was.as_ref().is_some_and(|was| was.fetching);
            // One that failed is asked again by hand, or with the window.
            let problem = was.and_then(|was| was.problem);
            let fetching = fetching || (repository.stale && problem.is_none());
            self.repositories.found.push(Shown {
                repository,
                fetching,
                problem,
            });
        }
        self.pictures.repositories = pictures;
    }

    /// Queue an explicit retry alongside the automatic refreshes.
    fn fetch_repository(&mut self, id: String, cx: &mut Context<Self>) {
        let shown = (self.repositories.found.iter_mut()).find(|shown| shown.repository.id == id);
        let Some(shown) = shown else {
            return;
        };
        if shown.fetching {
            return;
        }
        shown.fetching = true;
        shown.problem = None;
        self.start_fetches(cx);
        self.notify_visible(cx);
    }

    pub(super) fn start_fetches(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.own.clone() else {
            return;
        };
        while let Some(id) = self.repositories.next_fetch(&self.page) {
            self.start_fetch(own.clone(), id, cx);
        }
    }

    fn start_fetch(&mut self, own: PathBuf, id: String, cx: &mut Context<Self>) {
        let app = self.folders.app_name();
        let (finish, finished) = oneshot::channel();
        let asked = id.clone();
        let started = std::thread::Builder::new()
            .name("plugin-repository".to_owned())
            .spawn(move || {
                let fetched = repositories::refresh(&own, &cache(&own), &asked, Some(&app));
                let _ = finish.send(fetched.map(|repository| {
                    let pictures = tile::listed(&repository.plugins);
                    (repository, pictures)
                }));
            });
        if let Err(error) = started {
            tracing::warn!("cannot start fetching a plugin repository: {error}");
        }
        cx.spawn(async move |this, cx| {
            let fetched = (finished.await)
                .unwrap_or_else(|_| Err("it stopped before it was done".to_owned()));
            let _ = this.update(cx, |this, cx| {
                this.repositories.running.remove(&id);
                let Some(shown) = this
                    .repositories
                    .found
                    .iter_mut()
                    .find(|shown| shown.repository.id == id)
                else {
                    this.start_fetches(cx);
                    return;
                };
                shown.fetching = false;
                match fetched {
                    Ok((repository, pictures)) => {
                        // A picture that is no longer there goes too.
                        for before in &shown.repository.plugins {
                            let id = before.id().to_lowercase();
                            this.pictures.repositories.remove(&id);
                        }
                        shown.repository = repository;
                        this.pictures.repositories.extend(pictures);
                        this.draw_pictures(cx);
                    },
                    Err(problem) => {
                        tracing::warn!("{id}: {problem}");
                        shown.problem = Some(in_short(&problem).to_owned());
                    },
                }
                this.start_fetches(cx);
                this.notify_visible(cx);
            });
        })
        .detach();
    }

    pub(super) fn remove_repository(&mut self, id: String, name: String, cx: &mut Context<Self>) {
        self.change(id.clone(), name, None, cx, move |own, _| {
            repositories::remove(own, &id)
        });
    }

    /// Each repository's name over the plugins it lists that are not
    /// installed.
    pub(super) fn repository_rows(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (at, shown) in self.repositories.found.iter().enumerate() {
            let repository = &shown.repository;
            let first = (at + 1) * APART;
            let mut found: Vec<AnyElement> = (repository.plugins.iter().enumerate())
                .filter(|(_, listing)| {
                    let texts = [&*listing.title, &*listing.description, &*repository.name];
                    view::matches(query, &texts) && !self.is_installed(&listing.id())
                })
                .map(|(index, listing)| self.available_row(first + index, listing, cx))
                .collect();
            if found.is_empty() && !query.is_empty() {
                continue;
            }
            let note = match (&shown.problem, repository.plugins.is_empty()) {
                (Some(problem), _) => Some(format!("Not updated ({problem})")),
                (None, true) if shown.fetching => Some("Loading plugins…".to_owned()),
                (None, true) => Some(format!("It has no plugins for {}.", crate::title())),
                (None, false) if found.is_empty() => {
                    Some("All its plugins are installed.".to_owned())
                },
                (None, false) => None,
            };
            rows.push(self.repository_heading(at, shown, cx));
            rows.extend(note.map(|note| {
                div()
                    .debug_selector(move || format!("plugins-repository-note-{at}"))
                    .px_3()
                    .py_1()
                    .child(Self::note(note, cx))
                    .into_any_element()
            }));
            rows.append(&mut found);
        }
        rows
    }

    fn repository_heading(&self, at: usize, shown: &Shown, cx: &Context<Self>) -> AnyElement {
        let (id, name) = (shown.repository.id.clone(), shown.repository.name.clone());
        let page = id
            .starts_with("github.com/")
            .then(|| format!("https://{id}"));
        let this = cx.entity().downgrade();
        let menu = Button::new(("plugins-repository", at))
            .debug_selector(move || format!("plugins-repository-{at}"))
            .small()
            .ghost()
            .icon(Icon::default().path("icons/ellipsis.svg"))
            .accessibility_label(format!("More for {name}"))
            .disabled(self.busy.is_some())
            .dropdown_menu_with_anchor(Anchor::TopRight, {
                let (id, name) = (id.clone(), name.clone());
                move |menu, _, _| {
                    let (fetch, remove) = (this.clone(), this.clone());
                    let (fetched, id, name) = (id.clone(), id.clone(), name.clone());
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .debug_selector(move || format!("plugins-repository-fetch-{at}"))
                                .child("Check for New Plugins")
                        })
                        .on_click(move |_, _, cx| {
                            let id = fetched.clone();
                            let _ = fetch.update(cx, |this, cx| this.fetch_repository(id, cx));
                        }),
                    )
                    .when_some(page.clone(), |menu, page| {
                        menu.item(
                            PopupMenuItem::new("View on GitHub")
                                .on_click(move |_, _, cx| cx.open_url(&page)),
                        )
                    })
                    .item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .debug_selector(move || format!("plugins-repository-remove-{at}"))
                                .child("Remove Repository…")
                        })
                        .on_click(move |_, _, cx| {
                            let (id, name) = (id.clone(), name.clone());
                            let _ = remove.update(cx, |this, cx| {
                                this.question = Some(Question::RemoveRepository { id, name });
                                cx.notify();
                            });
                        }),
                    )
                }
            });
        let muted = cx.theme().muted_foreground;
        div()
            .px_3()
            .pt_4()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(muted)
            .child(Self::heading_name(name).text_color(cx.theme().foreground))
            .child(div().flex_1().min_w_0().truncate().child(id))
            .children(shown.fetching.then(|| Spinner::new().small()))
            .child(menu)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use crate::plugins_window::{
        page::Page,
        repositories::{MAX_FETCHES, Repositories, Repository, Shown},
    };

    #[test]
    fn catalog_fetches_are_bounded_even_when_a_running_row_disappears() {
        let mut page = Page::default();
        let mut repos = Repositories::default();
        for index in 0..MAX_FETCHES + 2 {
            repos.found.push(Shown {
                repository: Repository {
                    id: index.to_string(),
                    name: index.to_string(),
                    plugins: Vec::new(),
                    stale: true,
                },
                fetching: true,
                problem: None,
            });
        }
        for index in 0..MAX_FETCHES {
            assert_eq!(repos.next_fetch(&page), Some(index.to_string()));
        }
        repos.found.remove(0);
        repos.found.remove(MAX_FETCHES - 1);
        assert_eq!(repos.next_fetch(&page), None);
        // A completion frees a slot while another Settings page is visible.
        // Do not consume the waiting row until Plugins is shown again.
        page.hidden = true;
        repos.running.remove("0");
        assert_eq!(repos.next_fetch(&page), None);
        assert_eq!(repos.running.len(), MAX_FETCHES - 1);
        page.hidden = false;
        assert_eq!(repos.next_fetch(&page), Some((MAX_FETCHES + 1).to_string()));
        assert_eq!(repos.next_fetch(&page), None);
    }
}
