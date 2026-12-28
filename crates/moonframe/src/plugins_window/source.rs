//! Where a plugin comes from, beside its name: the repository, or `core` for
//! one that ships with the app.

use {super::*, crate::packages::repositories::repository_of};

/// What a plugin that ships with the app comes from.
const CORE: &str = "core";

/// Where the plugin `id` comes from, as its row says it: none for a folder of
/// the user's, which has a label of its own. `needed` ones are the app's.
pub(super) fn named(id: &str, needed: bool) -> Option<&str> {
    if needed || id.starts_with("bundled/") {
        return Some(CORE);
    }
    if id.starts_with("local/") {
        return None;
    }
    // One of a repository the user added is from that.
    let id = repository_of(id).unwrap_or(id);
    Some(id.strip_prefix("github.com/").unwrap_or(id))
}

impl PluginsWindow {
    /// The same beside its name: one on GitHub opens its repository.
    pub(super) fn source(
        key: &'static str,
        index: usize,
        id: &str,
        needed: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.theme();
        let name = SharedString::from(named(id, needed)?.to_owned());
        let words = div()
            .id((key, index))
            .debug_selector(move || format!("{key}-{index}"))
            // A long one is cut short, never the plugin's name before it.
            .min_w_0()
            .truncate()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(name.clone());
        if name == CORE {
            let whole = format!("Comes with {}", crate::title());
            return Some(
                words
                    .flex_none()
                    .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))
                    .into_any_element(),
            );
        }
        let words = words.tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx));
        let id = repository_of(id).unwrap_or(id);
        if !id.starts_with("github.com/") {
            return Some(words.into_any_element());
        }
        let url = format!("https://{id}");
        Some(
            words
                .cursor_pointer()
                .hover(|link| link.text_color(theme.foreground).underline())
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn a_plugin_names_its_repository_or_core() {
        assert_eq!(named("bundled/notes", false), Some("core"));
        assert_eq!(named("github.com/ann/clock", false), Some("ann/clock"));
        assert_eq!(
            named("gitlab.com/ann/clock", false),
            Some("gitlab.com/ann/clock")
        );
        assert_eq!(
            named("repository/github.com/acme/plugins/clock", false),
            Some("acme/plugins")
        );
        assert_eq!(named("local/mine", false), None);
        // What the app requires is its own, wherever it is.
        assert_eq!(named("local/projects", true), Some("core"));
    }
}
