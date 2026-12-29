#![allow(clippy::expect_used, clippy::unwrap_used)]

use super::*;

#[test]
fn every_popular_theme_is_in_the_collection() {
    assert_eq!(
        POPULAR.len(),
        POPULAR_NAMES.len() + HANDWRITTEN.len(),
        "a theme failed to load"
    );
}

#[test]
fn no_theme_is_listed_twice() {
    let mut names: Vec<&str> = POPULAR.iter().chain(MORE.iter()).map(|s| s.name).collect();
    let count = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), count);
    assert!(!names.contains(&DEFAULT) && !names.contains(&omarchy::NAME));
    assert!(find(DEFAULT).is_none());
}

#[test]
fn the_popular_themes_come_before_the_rest_each_by_name() {
    for dark in [true, false] {
        let sections = sections(dark);
        let titles: Vec<&str> = sections.iter().map(|section| section.title).collect();
        assert_eq!(titles, ["", "Popular", "More"]);
        assert_eq!(sections[0].names[0], DEFAULT);
        for section in &sections[1..] {
            let names = section.names.iter().map(|name| name.to_lowercase());
            assert!(names.is_sorted(), "{}", section.title);
        }
    }
}

#[test]
fn light_and_dark_each_list_their_own_themes() {
    let names = |dark| -> Vec<&str> {
        let sections = sections(dark).into_iter();
        sections.flat_map(|section| section.names).collect()
    };
    let (dark, light) = (names(true), names(false));
    assert!(dark.contains(&"Gruvbox Dark") && !dark.contains(&"Gruvbox Light"));
    assert!(light.contains(&"Gruvbox Light") && !light.contains(&"Gruvbox Dark"));
    // The stock look is in both.
    assert_eq!(dark.len() + light.len(), POPULAR.len() + MORE.len() + 2);

    assert_eq!(fits(DEFAULT, true), Ok(None));
    assert_eq!(fits("Nord", true).unwrap().unwrap().name, "Nord");
    assert!(fits("Nord", false).unwrap_err().contains("is a dark theme"));
    assert!(fits("Nope", false).unwrap_err().contains("no theme called"));
}

#[test]
fn a_preview_for_the_other_appearance_gives_way_to_the_picked_theme() {
    let nord = find("Nord");
    let dawn = find("Rose Pine Dawn");
    // Previewing in the appearance it is for.
    assert_eq!(shown(Some(dawn), None, false), dawn);
    // The stock look previewed fits either.
    assert_eq!(shown(Some(None), nord, true), None);
    // The window turned dark while a light theme was previewed.
    assert_eq!(shown(Some(dawn), nord, true), nord);
    // No preview: the picked one, only where it fits.
    assert_eq!(shown(None, nord, true), nord);
    assert_eq!(shown(None, nord, false), None);
}

#[test]
fn the_listing_has_the_stock_look_for_each_the_popular_and_the_picked() {
    let rest = MORE.iter().find(|scheme| scheme.dark());
    let list = |picked| match listing(STOCK_LIGHT, STOCK_DARK, picked) {
        Data::List(themes) => themes,
        _ => panic!("not a list"),
    };
    let themes = list([None, find("Nord")]);
    assert_eq!(themes.len(), POPULAR.len() + 2);
    let field = |theme: &Data, key: &str| match theme {
        Data::Map(fields) => fields.get(key).cloned().unwrap_or_default(),
        _ => Data::Nil,
    };
    let with_rest = list([None, rest]);
    assert_eq!(with_rest.len(), themes.len() + 1);
    let last = with_rest.last().unwrap();
    assert_eq!(field(last, "name"), Data::from(rest.unwrap().name));
    assert_eq!(field(&themes[0], "name"), Data::from(DEFAULT));
    assert_eq!(field(&themes[0], "dark"), Data::Bool(false));
    assert_eq!(field(&themes[1], "dark"), Data::Bool(true));
    assert_eq!(field(&themes[1], "background"), Data::from("#0a0a0a"));
    let gruvbox = themes
        .iter()
        .find(|theme| field(theme, "name") == Data::from("Gruvbox Dark"))
        .unwrap();
    assert_eq!(field(gruvbox, "dark"), Data::Bool(true));
    assert_eq!(field(gruvbox, "background"), Data::from("#282828"));
    assert_eq!(field(gruvbox, "accent"), Data::from("#458588"));
    let Data::List(colors) = field(gruvbox, "colors") else {
        panic!("no colors");
    };
    assert_eq!(colors.len(), 6);
    assert_eq!(colors[0], Data::from("#cc241d"));
}

#[test]
fn a_ghostty_file_reads_its_colors() {
    let scheme = Scheme::parse(
        "Test",
        "# comment\npalette = 1=#ff0000\nbackground = #fafafa\nforeground = 101010\n\
         selection-background = #cccccc\nfont-family = ignored",
    )
    .unwrap();
    assert_eq!(scheme.background, 0xfafafa);
    assert_eq!(scheme.foreground, 0x101010);
    assert_eq!(scheme.cursor, 0x101010);
    assert_eq!(scheme.selection, Some(0xcccccc));
    assert_eq!(scheme.ansi[1], 0xff0000);
    assert_eq!(scheme.ansi[2], XTERM[2]);
    assert!(!scheme.dark());
    assert!(Scheme::parse("Bad", "background = #12").is_err());
}

#[test]
fn the_window_takes_the_scheme_colors() {
    let gruvbox = find("Gruvbox Dark").unwrap();
    assert!(gruvbox.dark());
    let config = gruvbox.config();
    assert_eq!(config.mode, ThemeMode::Dark);
    assert_eq!(config.colors.background.as_deref(), Some("#282828"));
    // Panels, and the terminals in them, are the scheme's background.
    assert_eq!(config.colors.popover.as_deref(), Some("#282828"));
    assert_eq!(config.colors.primary.as_deref(), Some("#458588"));
    assert_eq!(config.colors.danger.as_deref(), Some("#cc241d"));
    assert_eq!(gruvbox.palette()[1], (0xcc, 0x24, 0x1d));
    assert_eq!(
        find("Gruvbox Light").unwrap().config().mode,
        ThemeMode::Light
    );
}
