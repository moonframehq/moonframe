//! The question about a plugin an agent wants on, off or loaded again: a row
//! for each thing it asks to do, in a dialog of the app's own (see
//! [`question`]).

use {
    crate::{
        packages::plugins::{Ask, Managed},
        plugins_window::{
            asks,
            tile::{self, Picture},
        },
        question,
    },
    gpui_kit::{Div, component::Theme},
};

/// What the user reads before they say yes.
#[derive(Clone)]
pub(super) struct Question {
    pub(super) heading: String,
    /// What the plugin says of itself.
    description: String,
    picture: Option<Picture>,
    pub(super) asks: Vec<Ask>,
    /// What else would load, a line each.
    pub(super) also: Vec<String>,
    /// What the button that says yes reads.
    yes: &'static str,
}

impl Question {
    pub(super) fn new(
        verb: &str,
        yes: &'static str,
        plugin: &Managed,
        asks: Vec<Ask>,
        also: &[String],
    ) -> Self {
        let icon = plugin.icon.clone().map(Picture::from);
        let miniature = || plugin.miniature.clone().map(Picture::Miniature);
        Self {
            heading: format!("{verb} “{}”?", plugin.title),
            description: plugin.description.clone(),
            picture: icon.or_else(miniature),
            asks,
            also: also.to_vec(),
            yes,
        }
    }

    /// How many characters the user would have to read.
    pub(super) fn length(&self) -> usize {
        let asks = self.asks.iter().map(|ask| &ask.what);
        asks.chain(&self.also)
            .map(|line| line.chars().count())
            .sum()
    }

    /// The card that asks it. Left alone for `patience`, it goes away as a no.
    pub(super) fn card(self, patience: std::time::Duration) -> question::Question {
        let picture = self.picture.clone();
        let answers = [self.yes, "Don't Allow"];
        let (heading, about) = (self.heading.clone(), self.description.clone());
        question::Question {
            mark: Box::new(move |theme| tile::square(picture.as_ref(), theme)),
            lead: self.count(),
            patience: Some(patience),
            rows: Some(Box::new(move |theme| self.rows(theme))),
            ..question::Question::new("plug", heading, about, &answers)
        }
    }

    fn rows(&self, theme: &Theme) -> Vec<Div> {
        let Self { asks, also, .. } = self;
        let mut rows = asks::rows(asks, theme);
        if rows.is_empty() && also.is_empty() {
            let what = "It only draws in the app's window.";
            rows.push(asks::row(
                "shield-check",
                "Nothing beyond the app",
                what,
                theme,
            ));
        }
        if !also.is_empty() {
            let title = "Load what else changed";
            rows.push(asks::row("refresh-cw", title, also.join("\n"), theme));
        }
        rows
    }

    /// How many things the list holds, so one out of sight is missed by
    /// nobody.
    fn count(&self) -> String {
        let count = self.asks.len() + usize::from(!self.also.is_empty());
        let agent = "An agent in a chat asks for this.";
        match count {
            0 => agent.to_owned(),
            1 => format!("{agent} It needs 1 permission:"),
            _ => format!("{agent} It needs {count} permissions:"),
        }
    }
}
