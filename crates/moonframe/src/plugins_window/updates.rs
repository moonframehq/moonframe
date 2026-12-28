//! Newer versions in the Plugins window: which plugins have one, putting it
//! in place, and going back.

use {
    super::{view::Pill, *},
    plugins::{Newer, Versions},
};

/// The versions of what is installed, as last read.
#[derive(Default)]
pub(super) struct Updates {
    versions: Versions,
    /// How many reads were started: only the last shows.
    reads: usize,
}

impl PluginsWindow {
    /// Reads the versions again, off the main thread, against the lists that
    /// have arrived.
    pub(super) fn read_versions(&mut self, cx: &mut Context<Self>) {
        let Some(own) = self.own.clone() else {
            return;
        };
        self.updates.reads += 1;
        let reads = self.updates.reads;
        let listed = match &self.listed {
            Listed::Ready(listed) => listed.as_slice(),
            _ => &[],
        };
        let listings: Vec<Listing> = (self.bundled.iter().chain(listed))
            .filter(|listing| self.is_installed(&listing.id()))
            .cloned()
            .collect();
        let read = cx
            .background_executor()
            .spawn(async move { plugins::versions(&own, &listings) });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.updates.reads != reads {
                    return;
                }
                match read {
                    Ok(versions) if versions != this.updates.versions => {
                        this.updates.versions = versions;
                        cx.notify();
                    },
                    Ok(_) => {},
                    Err(problem) => tracing::warn!("the plugins' versions: {problem}"),
                }
            });
        })
        .detach();
    }

    /// The change just started replaces a plugin that is installed.
    fn updating(&mut self) {
        if let Some(busy) = &mut self.busy {
            busy.updating = true;
        }
    }

    fn update_plugin(&mut self, listing: Listing, cx: &mut Context<Self>) {
        let shipped = self.folders.shipped();
        let (id, title) = (listing.id(), listing.title.clone());
        self.change(id, title, None, cx, move |own, asked| {
            let may = |asks| wait_for_answer(asked, asks);
            plugins::update(own, &shipped, &listing, &may)
        });
        self.updating();
    }

    /// Fetches a plugin added by its address again.
    fn fetch_again(&mut self, id: String, title: String, cx: &mut Context<Self>) {
        let shipped = self.folders.shipped();
        let from = Some(id.clone());
        self.change(id.clone(), title, from, cx, move |own, asked| {
            let may = |asks| wait_for_answer(asked, asks);
            match plugins::update_address(own, &shipped, &id, &may)? {
                true => Ok(()),
                false => Err("it is up to date".to_owned()),
            }
        });
        self.updating();
    }

    fn go_back(&mut self, id: String, title: String, cx: &mut Context<Self>) {
        let shipped = self.folders.shipped();
        self.change(id.clone(), title, None, cx, move |own, asked| {
            let may = |asks| wait_for_answer(asked, asks);
            plugins::go_back(own, &shipped, &id, &may)
        });
        self.updating();
    }

    fn newer(&self, plugin: &Plugin) -> Option<&Newer> {
        self.updates.versions.newer.get(&plugin.id)
    }

    /// The version installed, beside the plugin's name.
    pub(super) fn version(&self, plugin: &Plugin, cx: &Context<Self>) -> Option<AnyElement> {
        let version = self.updates.versions.here.get(&plugin.id)?;
        let version = div()
            .flex_none()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(version.clone());
        Some(version.into_any_element())
    }

    /// What is new, under what the plugin does.
    pub(super) fn news(&self, plugin: &Plugin, cx: &Context<Self>) -> Option<AnyElement> {
        let newer = self.newer(plugin)?;
        let words = div()
            .debug_selector(|| "plugin-news".to_owned())
            .text_sm()
            .child(news(newer));
        let words = words.when(newer.needs.is_some(), |words| {
            words.text_color(cx.theme().muted_foreground)
        });
        Some(words.into_any_element())
    }

    /// Update, or that it is at it.
    pub(super) fn update_button(
        &self,
        index: usize,
        plugin: &Plugin,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        if (self.busy.as_ref()).is_some_and(|busy| busy.updating && busy.id == plugin.id) {
            return Some(Self::at_it("Updating", cx));
        }
        let newer = self.newer(plugin)?;
        if newer.needs.is_some() {
            return None;
        }
        let listing = self.listing(plugin)?.clone();
        let button = Self::pill(("plugin-update", index), Pill::Soft, cx)
            .debug_selector(move || format!("plugin-update-{index}"))
            .label("Update")
            .accessibility_label(format!("Update {}", listing.title))
            .disabled(!self.can_change())
            .on_click(cx.listener(move |this, _, _, cx| this.update_plugin(listing.clone(), cx)));
        Some(button.into_any_element())
    }

    /// The lines of a plugin's menu about its versions.
    pub(super) fn version_items(
        &self,
        index: usize,
        plugin: &Plugin,
        title: &str,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + 'static {
        let this = cx.entity().downgrade();
        let (id, title) = (plugin.id.clone(), title.to_owned());
        let before = self.updates.versions.before.get(&plugin.id).cloned();
        // The others say by themselves when there is one. One added by its
        // address follows that, also where the list has it.
        let by_address = self.updates.versions.by_address.contains(&plugin.id);
        let fetches = !plugin.link
            && crate::packages::repositories::repository_of(&plugin.id).is_none()
            && (by_address || self.listing(plugin).is_none());
        let item =
            move |selector: &'static str,
                  label: String,
                  run: fn(&mut Self, String, String, &mut Context<Self>)| {
                let (this, id, title) = (this.clone(), id.clone(), title.clone());
                PopupMenuItem::element(move |_, _| {
                    div()
                        .debug_selector(move || format!("{selector}-{index}"))
                        .child(label.clone())
                })
                .on_click(move |_, _, cx| {
                    let (id, title) = (id.clone(), title.clone());
                    let _ = this.update(cx, |this, cx| run(this, id, title, cx));
                })
            };
        move |menu| {
            menu.when(fetches, |menu| {
                menu.item(item(
                    "plugin-fetch",
                    "Check for Update".to_owned(),
                    Self::fetch_again,
                ))
            })
            .when_some(before.clone(), |menu, before| {
                let label = match before {
                    Some(version) => format!("Go Back to {version}"),
                    None => "Go Back to Previous Version".to_owned(),
                };
                menu.item(item("plugin-back", label, Self::go_back))
            })
        }
    }

    /// The heading of what is installed, `total` of it, with whether it updates by itself.
    pub(super) fn installed_heading(&self, total: String, cx: &Context<Self>) -> AnyElement {
        let label = "Update automatically";
        let about = "Only when the new version asks for nothing more, and you have not changed \
                     the plugin's files.";
        div()
            .flex()
            .items_end()
            .justify_between()
            .child(Self::heading("Installed", total, cx))
            .child(
                div()
                    .id("plugins-automatic")
                    .debug_selector(|| "plugins-automatic".to_owned())
                    .px_3()
                    .pb_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .tooltip(move |window, cx| Tooltip::new(about).build(window, cx))
                    .child(label)
                    .child(
                        Switch::new("plugins-automatic-on")
                            .small()
                            .checked(self.updates.versions.automatic)
                            .disabled(!self.can_change())
                            .accessibility_label(label)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.update_by_itself(*on, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn update_by_itself(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(own) = self.own.clone() else {
            return;
        };
        self.updates.versions.automatic = on;
        cx.notify();
        let set = cx
            .background_executor()
            .spawn(async move { plugins::set_automatic(&own, on) });
        cx.spawn(async move |this, cx| {
            let set = set.await;
            let _ = this.update(cx, |this, cx| {
                this.problem = set.err();
                this.read_versions(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

fn news(newer: &Newer) -> String {
    let version = match &newer.version {
        Some(version) => format!("Version {version}"),
        None => "A new version".to_owned(),
    };
    if let Some(needs) = &newer.needs {
        return format!("{version} needs Moonframe {needs}.");
    }
    let news = match &newer.news {
        Some(news) => format!("{version}: {news}"),
        None => format!("{version} is available."),
    };
    if newer.edited {
        return format!("{news} It replaces any changes you made, which Go Back brings back.");
    }
    news
}

#[cfg(test)]
mod tests {
    use super::{Newer, news};

    #[test]
    fn a_newer_version_says_what_it_brings_or_needs() {
        let mut newer = Newer::sample("2.0", "Talks faster.");
        assert_eq!(news(&newer), "Version 2.0: Talks faster.");
        newer.edited = true;
        assert!(news(&newer).ends_with("which Go Back brings back."));
        newer.needs = Some("9.0".to_owned());
        assert_eq!(news(&newer), "Version 2.0 needs Moonframe 9.0.");
    }
}
