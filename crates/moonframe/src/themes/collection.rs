//! Every color scheme of iTerm2-Color-Schemes, compiled in as one small file
//! (`scripts/pack-themes.py` makes it; see `assets/themes/NOTICE.md`).

use super::{Scheme, luminance};

/// A theme a line: its name, a tab, then its background, foreground, cursor,
/// selection and 16 terminal colors, as `rrggbb`.
const PACKED: &str = include_str!("../../../../assets/themes/collection.txt");

/// The schemes whose name is `wanted`, by name without regard to case. Only
/// their colors are read.
pub(super) fn schemes(wanted: impl Fn(&str) -> bool) -> impl Iterator<Item = Scheme> {
    PACKED
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(move |(name, _)| wanted(name))
        .filter_map(|(name, colors)| {
            let scheme = scheme(name, colors);
            if scheme.is_none() {
                tracing::warn!("theme {name}: bad colors");
            }
            scheme
        })
}

fn scheme(name: &'static str, colors: &str) -> Option<Scheme> {
    let mut colors = colors
        .split(' ')
        .map(|color| u32::from_str_radix(color, 16).ok());
    let mut next = || colors.next().flatten();
    let (background, foreground, cursor, selection) = (next()?, next()?, next()?, next()?);
    let mut ansi = [0; 16];
    for slot in &mut ansi {
        *slot = next()?;
    }
    Some(Scheme {
        name,
        background,
        foreground,
        cursor,
        selection: Some(selection),
        accent: ansi[4],
        dark: luminance(background) < 0.5,
        ansi,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_a_theme() {
        assert!(schemes(|_| true).count() > 1);
        assert_eq!(schemes(|_| true).count(), PACKED.lines().count());
    }

    #[test]
    fn a_line_reads_its_colors_in_order() {
        let gruvbox = schemes(|name| name == "Gruvbox Dark").next().unwrap();
        assert_eq!(gruvbox.background, 0x282828);
        assert_eq!(gruvbox.foreground, 0xebdbb2);
        assert_eq!(gruvbox.ansi[1], 0xcc241d);
        assert_eq!(gruvbox.accent, gruvbox.ansi[4]);
        assert!(gruvbox.dark());
        assert!(scheme("Short", "ffffff 000000").is_none());
    }

    /// `cargo test --release -p moonframe --lib themes::collection -- --ignored --nocapture`
    #[test]
    #[ignore = "a benchmark: run it with --ignored in release"]
    fn reading_the_collection() {
        let mut times: Vec<_> = (0..200)
            .map(|_| {
                let start = std::time::Instant::now();
                std::hint::black_box(schemes(|_| true).collect::<Vec<_>>());
                start.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!("the whole collection: median {:?}", times[times.len() / 2]);
    }
}
