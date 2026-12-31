//! The colors a word of a chat answer may take, as `:green[pass]`. They are
//! the theme's, moved toward the text's own color until they read on the
//! theme's background: a light theme's yellow would not.

use gpui_kit::{Hsla, Rgba, component::Theme};

/// The least contrast a word may have, WCAG's for text (AA).
const READABLE: f32 = 4.5;
/// How many steps lead from a hue to the text's color.
const STEPS: u8 = 10;

/// A color's name, as `chat-colors` lists them for agents, and where the
/// theme has it.
#[derive(Clone, Copy)]
pub(super) struct Hue(&'static str, fn(&Theme) -> Rgba);

const HUES: &[Hue] = &[
    // keep-sorted start
    Hue("accent", |theme| theme.primary.into()),
    Hue("blue", |theme| theme.blue.into()),
    Hue("green", |theme| theme.success.into()),
    Hue("orange", |theme| {
        mix(theme.danger.into(), theme.warning.into(), 0.5)
    }),
    Hue("purple", |theme| theme.magenta.into()),
    Hue("red", |theme| theme.danger.into()),
    Hue("yellow", |theme| theme.warning.into()),
    // keep-sorted end
];

impl PartialEq for Hue {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl std::fmt::Debug for Hue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl Hue {
    pub(super) fn named(name: &str) -> Option<Self> {
        HUES.iter().find(|hue| hue.0 == name).copied()
    }

    /// The hue as a word among text colored `body` takes it.
    pub(super) fn on(self, body: Hsla, theme: &Theme) -> Hsla {
        let hue = (self.1)(theme);
        let body = Rgba::from(body);
        let background = Rgba::from(theme.background);
        (0..STEPS)
            .map(|step| mix(hue, body, f32::from(step) / f32::from(STEPS)))
            .find(|color| contrast(*color, background) >= READABLE)
            .unwrap_or(body)
            .into()
    }
}

fn mix(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let channel = |from: f32, to: f32| from + (to - from) * part;
    Rgba {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: channel(from.a, to.a),
    }
}

/// WCAG's contrast ratio, from 1 to 21.
fn contrast(one: Rgba, other: Rgba) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn luminance(color: Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{HUES, READABLE, contrast},
        gpui_kit::{Hsla, Rgba, component::Theme, rgb},
        std::collections::BTreeSet,
    };

    #[test]
    fn a_hue_reads_on_a_light_and_a_dark_background() {
        for (background, body) in [(0xffffff, 0x0a0a0a), (0x101014, 0xf5f5f5)] {
            let mut theme = Theme::default();
            theme.background = rgb(background).into();
            // Neither reads on white, nor the last on black.
            theme.warning = rgb(0xe5e510).into();
            theme.success = rgb(0x23d18b).into();
            theme.blue = rgb(0x000080).into();
            let body: Hsla = rgb(body).into();
            for hue in HUES {
                let drawn = Rgba::from(hue.on(body, &theme));
                let ratio = contrast(drawn, rgb(background));
                // A hair under, for the way through HSL and back.
                assert!(ratio >= READABLE - 0.05, "{hue:?}: {ratio}");
                assert_ne!(Hsla::from(drawn), body, "{hue:?} lost its color");
            }
        }
    }

    #[test]
    fn agents_are_told_of_the_hues_there_are() {
        let dir = tempfile::tempdir().unwrap();
        let main = r#"local colors: any = use "chat-colors"
return mod { view = function()
    return ui.markdown { text = table.concat(colors { names = true }, " ") }
end }"#;
        std::fs::create_dir(dir.path().join("components")).unwrap();
        std::fs::write(
            dir.path().join("components/chat-colors.luau"),
            include_str!("../../../../../app/components/chat-colors.luau"),
        )
        .unwrap();
        std::fs::write(dir.path().join("main.luau"), main).unwrap();
        let workspace = moonframe_core::Workspace::open(dir.path(), false);
        let slot = workspace.slot("shell").unwrap();
        let Some(moonframe_core::Node::Markdown(doc)) = slot.view() else {
            panic!("expected markdown: {:?}", slot.error());
        };
        let told: BTreeSet<&str> = doc.text.split(' ').collect();
        let drawn: BTreeSet<&str> = HUES.iter().map(|hue| hue.0).collect();
        assert_eq!(told, drawn);
    }
}
