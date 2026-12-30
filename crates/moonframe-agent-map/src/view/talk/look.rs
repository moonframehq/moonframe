//! How each person and kind of message looks: a color for each chat, one for
//! each group of kinds, and an icon and a word for each kind.

use {
    crate::{
        talk::{Access, Approval, Group, Kind, Person, Role, Talk},
        view::{COLORS, stage::Ink},
    },
    gpui_kit::{component::ActiveTheme as _, *},
};

/// Each chat's color, by its person: those that say most have their own.
#[derive(Default)]
pub(super) struct Look {
    chats: Vec<usize>,
}

impl Look {
    pub(super) fn new(talk: &Talk) -> Self {
        let mut said = vec![0_usize; talk.people.len()];
        for line in &talk.lines {
            said[talk.chat_of(line)] += 1;
        }
        let mut order: Vec<usize> = (0..said.len())
            .filter(|at| matches!(talk.people[*at].role, Role::Chat(_)))
            .collect();
        order.sort_by_key(|at| std::cmp::Reverse(said[*at]));
        let mut chats = vec![COLORS; said.len()];
        for (color, chat) in order.into_iter().take(COLORS).enumerate() {
            chats[chat] = color;
        }
        Self { chats }
    }

    fn color(&self, person: &Person, cx: &App) -> Hsla {
        let own = matches!(person.role, Role::Chat(_) | Role::Helper(_));
        let hue = self.chats.get(person.chat).filter(|_| own);
        let color = hue.and_then(|hue| Ink::of(cx).palette().get(*hue));
        color.map_or(cx.theme().muted_foreground, |color| rgb(*color).into())
    }

    /// A chat's disc with its first letter, a sub-agent's smaller one in the
    /// chat's color, a square for a shared thing.
    pub(super) fn face(&self, person: &Person, cx: &App) -> Div {
        let color = self.color(person, cx);
        let size = match person.role {
            Role::Helper(_) => 14.0,
            _ => 18.0,
        };
        let face = div()
            .size(px(size))
            .m(px((18.0 - size) / 2.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(10.0))
            .font_weight(FontWeight::BOLD)
            .text_color(cx.theme().background);
        let letter = || person.name.chars().find(|letter| letter.is_alphanumeric());
        let letter = letter().map(|letter| letter.to_uppercase().to_string());
        match person.role {
            Role::You => face
                .rounded_full()
                .bg(cx.theme().foreground)
                .child(icon("user", 11.0).text_color(cx.theme().background)),
            Role::Chat(_) => face.rounded_full().bg(color).children(letter),
            Role::Helper(_) => face
                .rounded_full()
                .bg(color.opacity(0.25))
                .border_1()
                .border_color(color),
            Role::Thing => face
                .rounded(px(4.0))
                .bg(group(Group::Shared, cx))
                .child(icon("layers", 11.0).text_color(cx.theme().background)),
            Role::Unknown => face
                .rounded_full()
                .border_1()
                .border_color(color)
                .text_color(color)
                .child("?"),
        }
    }
}

/// An icon, blank until it is given a color.
pub(super) fn icon(name: &'static str, size: f32) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(size))
        .flex_shrink_0()
}

/// Hues of the groups, for dark themes and for light ones.
pub(super) fn group(group: Group, cx: &App) -> Hsla {
    let (dark, light) = match group {
        Group::Talk => (0x5f_a8_f5, 0x25_63_eb),
        Group::Control => (0xf0_7c_6c, 0xc8_3a_1e),
        Group::Chats => (0xb3_93_f7, 0x7a_3f_d6),
        Group::Shared => (0x4c_c3_b0, 0x0a_80_72),
        // And one a later Moonkit reads.
        _ => return cx.theme().muted_foreground,
    };
    rgb(if cx.theme().is_dark() {
        dark
    } else {
        light
    })
    .into()
}

pub(super) fn group_name(group: Group) -> &'static str {
    match group {
        Group::Talk => "Talk",
        Group::Control => "Control",
        Group::Chats => "Chats",
        Group::Shared => "Shared",
        Group::Own => "Wake-ups",
        // One a later Moonkit reads.
        _ => "Other",
    }
}

pub(super) fn group_hint(group: Group) -> &'static str {
    match group {
        Group::Talk => "Prompts, replies, tasks, answers, questions and messages",
        Group::Control => "Permissions, plans, stops and failures",
        Group::Chats => "Chats that start, report to or type into another",
        Group::Shared => "Boards, memory and locks that agents look at or change",
        Group::Own => "Agents woken by a command of their own",
        _ => "Everything else",
    }
}

/// Its word and its icon.
pub(super) fn kind(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Prompt => ("Prompt", "message-square"),
        Kind::Reply => ("Reply", "reply"),
        Kind::Task => ("Task", "arrow-right"),
        Kind::Answer => ("Answer", "check"),
        Kind::Question => ("Question", "circle-question-mark"),
        Kind::Message => ("Message", "send"),
        Kind::Permission(Approval::Asked) => ("Asks", "shield"),
        Kind::Permission(Approval::Given) => ("Allowed", "shield"),
        Kind::Permission(Approval::Refused) => ("Refused", "shield"),
        Kind::Plan(_) => ("Plan", "clipboard-list"),
        Kind::Stop => ("Stop", "octagon-x"),
        Kind::Failure => ("Failure", "triangle-alert"),
        Kind::Start => ("Start", "rocket"),
        Kind::Report => ("Report", "flag"),
        Kind::Typed => ("Typed", "terminal"),
        Kind::Continued => ("Goes on", "corner-down-right"),
        Kind::Shared(Access::Read) => ("Look", "eye"),
        Kind::Shared(Access::Changed) => ("Change", "pencil"),
        Kind::Woken => ("Woken", "alarm-clock"),
        // One a later Moonkit reads.
        _ => ("Message", "send"),
    }
}

/// The words of a row, or what stands for them.
pub(super) fn words(talk: &Talk, row: &crate::talk::Row, at: i64) -> (SharedString, bool) {
    if let Some(folded) = row.folded(talk, at) {
        return (folded.into(), true);
    }
    let line = &talk.lines[row.first()];
    if line.sealed {
        return ("Codex keeps these words private".into(), true);
    }
    if line.words.is_empty() {
        let about = match line.kind {
            Kind::Woken => "By a command of its own",
            Kind::Stop => "Stopped",
            _ => "No words in the log",
        };
        return (about.into(), true);
    }
    (
        SharedString::from(std::sync::Arc::clone(&line.words)),
        false,
    )
}

#[cfg(test)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use {
        super::{Access, Approval, Kind, kind},
        gpui_kit::AssetSource as _,
    };

    #[test]
    fn every_icon_is_in_the_kit() {
        let kinds = [
            Kind::Prompt,
            Kind::Reply,
            Kind::Task,
            Kind::Answer,
            Kind::Question,
            Kind::Message,
            Kind::Permission(Approval::Asked),
            Kind::Plan(Approval::Asked),
            Kind::Stop,
            Kind::Failure,
            Kind::Start,
            Kind::Report,
            Kind::Typed,
            Kind::Continued,
            Kind::Shared(Access::Read),
            Kind::Shared(Access::Changed),
            Kind::Woken,
        ];
        let own = [
            "inbox", "radio", "send", "user", "layers", "play", "pause", "lock", "users",
        ];
        for name in kinds.map(|one| kind(one).1).into_iter().chain(own) {
            let found = gpui_kit::assets::AllAssets.load(&format!("icons/{name}.svg"));
            assert!(matches!(found, Ok(Some(_))), "no icon {name}");
        }
    }
}
