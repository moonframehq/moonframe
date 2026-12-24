use {
    meridian_look::{
        App, Error, Look, Painted, Painter, PanelInfo, Pixmap, ScreenInfo, Tab, WindowInfo,
        decode_image, read_sources,
    },
    std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

type Outcome = Result<(), Box<dyn std::error::Error>>;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, source: &str) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("look-{name}-{}", std::process::id()));
        fs::create_dir_all(&path)?;
        fs::write(path.join("look.luau"), source)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn look(window: &str) -> String {
    format!(
        "local function none() return {{}} end
         return {{ name = 'Test', frame = {{ top = 20 }}, screen = none, panel = none,
           cursor = none, window = function(w) {window} end }}"
    )
}

fn window(tabs: &[&str]) -> WindowInfo {
    let tab = |(i, title): (usize, &&str)| Tab {
        title: (*title).into(),
        app: "app".into(),
        active: i == 0,
    };
    WindowInfo {
        width: 400,
        height: 300,
        focused: true,
        tabs: tabs.iter().enumerate().map(tab).collect(),
    }
}

fn message<T>(result: Result<T, Error>) -> String {
    result.err().map(|e| e.to_string()).unwrap_or_default()
}

/// Every look in the repository draws every part, with all it must offer.
#[test]
fn shipped_looks_are_complete() -> Outcome {
    let looks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../looks");
    let mut painter = Painter::new(&[], &[], &[]);
    let apps = vec![App {
        id: "notes".into(),
        title: "Notes".into(),
        icon: "an icon nobody drew".into(),
        running: true,
        focused: true,
    }];
    let mut found = 0;
    for entry in fs::read_dir(looks)? {
        let folder = entry?.path();
        if !folder.join("look.luau").is_file() {
            continue;
        }
        found += 1;
        let name = folder.display().to_string();
        let look = Look::load(&folder)?;
        let frame = look.window(&window(&["One", "A much longer title than fits", "Three"]))?;
        for hit in ["tab:1", "tab:3", "close:1", "zoom", "resize:se"] {
            let there = frame.hits.iter().any(|h| h.name == hit);
            assert!(there || (hit == "tab:3" && !look.stack), "{name}: no {hit}");
        }
        painter.paint(&folder, &frame, (400, 300), (0, 0))?;
        let screen = look.screen(&ScreenInfo {
            width: 1280,
            height: 720,
            name: "Desk".into(),
            index: 7,
            front: true,
            apps: apps.clone(),
        })?;
        for hit in ["depth", "open:notes"] {
            assert!(
                screen.hits.iter().any(|h| h.name == hit),
                "{name}: no {hit}"
            );
        }
        painter.paint(&folder, &screen, (1280, 720), (0, 0))?;
        let (width, height, panel) = look.panel(&PanelInfo {
            time: "12:00".into(),
            screens: vec!["Desk".into()],
            front: "Desk".into(),
            apps: apps.clone(),
        })?;
        assert!(
            panel.hits.iter().any(|h| h.name == "quit"),
            "{name}: no quit"
        );
        painter.paint(&folder, &panel, (width, height), (0, 0))?;
        let (width, height, cursor) = look.cursor()?;
        painter.paint(&folder, &cursor, (width, height), (0, 0))?;
    }
    assert!(found > 0);
    Ok(())
}

#[test]
fn the_last_shape_takes_the_click() -> Outcome {
    let body = "return { x = 10, { kind = 'rect', width = 50, height = 50, hit = 'below' },
        { kind = 'rect', width = 20, height = 20, hit = 'above' } }";
    let folder = Folder::new("hit", &look(body))?;
    let drawing = Look::load(&folder.0)?.window(&window(&[]))?;
    assert_eq!(drawing.hit(15.0, 5.0), Some("above"));
    assert_eq!(drawing.hit(40.0, 40.0), Some("below"));
    assert_eq!(drawing.hit(5.0, 5.0), None);
    Ok(())
}

#[test]
fn a_look_stays_in_its_folder() -> Outcome {
    let folder = Folder::new("escape", "return use '../../secret'")?;
    assert!(message(Look::load(&folder.0)).contains("must stay"));
    let body = "return { { kind = 'image', src = '/etc/hosts', width = 9, height = 9 } }";
    let folder = Folder::new("image", &look(body))?;
    let drawing = Look::load(&folder.0)?.window(&window(&[]))?;
    let painted = Painter::new(&[], &[], &[]).paint(&folder.0, &drawing, (9, 9), (0, 0));
    assert!(message(painted).contains("must stay"));
    // Nor can it reach the system.
    let folder = Folder::new("system", "return io.open('/etc/hosts')")?;
    assert!(!message(Look::load(&folder.0)).is_empty());
    Ok(())
}

#[test]
fn a_look_that_never_ends_is_stopped() -> Outcome {
    let folder = Folder::new("loop", &look("while true do end"))?;
    let look = Look::load(&folder.0)?;
    let start = Instant::now();
    assert!(message(look.window(&window(&[]))).contains("too long"));
    assert!(start.elapsed() < Duration::from_secs(2));
    Ok(())
}

#[test]
fn a_missing_part_is_named() -> Outcome {
    let folder = Folder::new("part", "return { name = 'x', frame = {} }")?;
    assert!(message(Look::load(&folder.0)).contains("needs a window function"));
    Ok(())
}

#[test]
fn a_metatable_loop_on_returned_table_is_stopped() -> Outcome {
    let body = "return setmetatable({}, { __index = function() while true do end end })";
    let folder = Folder::new("meta-window", &look(body))?;
    let loaded = Look::load(&folder.0)?;
    let start = Instant::now();
    assert!(message(loaded.window(&window(&[]))).contains("too long"));
    assert!(start.elapsed() < Duration::from_secs(2));

    let module_loop = "return setmetatable({ name = 'x', frame = {} }, {
        __index = function() while true do end end
    })";
    let folder = Folder::new("meta-load", module_loop)?;
    let start = Instant::now();
    assert!(message(Look::load(&folder.0)).contains("too long"));
    assert!(start.elapsed() < Duration::from_secs(2));

    let panel_loop = "local function none() return {} end
        return { name = 'Test', frame = {}, window = none, screen = none, cursor = none,
            panel = function()
                return setmetatable({}, { __index = function() while true do end end })
            end }";
    let folder = Folder::new("meta-panel", panel_loop)?;
    let loaded = Look::load(&folder.0)?;
    let start = Instant::now();
    let info = PanelInfo {
        time: "12:00".into(),
        screens: vec!["Desk".into()],
        front: "Desk".into(),
        apps: Vec::new(),
    };
    assert!(message(loaded.panel(&info)).contains("too long"));
    assert!(start.elapsed() < Duration::from_secs(2));
    Ok(())
}

#[test]
fn aliased_empty_groups_are_bounded() -> Outcome {
    let body = "local g = { false, false, false, false, false, false, false, false, false, false }
        for _ = 1, 7 do g = { g, g, g, g, g, g, g, g, g, g } end
        return g";
    let folder = Folder::new("dag", &look(body))?;
    let loaded = Look::load(&folder.0)?;
    let start = Instant::now();
    assert!(message(loaded.window(&window(&[]))).contains("too many shapes"));
    assert!(start.elapsed() < Duration::from_secs(2));
    Ok(())
}

fn save_solid_png(path: &Path, width: u32, height: u32, rgba: [u8; 4]) -> Outcome {
    let mut map = Pixmap::new(width, height).ok_or("empty pixmap")?;
    for pixel in map.data_mut().as_chunks_mut::<4>().0 {
        *pixel = rgba;
    }
    map.save_png(path)?;
    Ok(())
}

#[test]
fn image_cache_stays_within_its_byte_limit() -> Outcome {
    let body = "return {
        { kind = 'image', src = 'a.png', width = 32, height = 32 },
        { kind = 'image', src = 'b.png', width = 32, height = 32 },
        { kind = 'image', src = 'c.png', width = 32, height = 32 },
    }";
    let folder = Folder::new("cache-cap", &look(body))?;
    for (name, color) in [
        ("a.png", [255, 0, 0, 255]),
        ("b.png", [0, 255, 0, 255]),
        ("c.png", [0, 0, 255, 255]),
    ] {
        save_solid_png(&folder.0.join(name), 32, 32, color)?;
    }
    let drawing = Look::load(&folder.0)?.window(&window(&[]))?;
    // Each 32x32 RGBA picture is 4,096 bytes; cap at 2 pictures.
    let mut painter = Painter::new(&[], &[], &[]).with_image_limit(8_192);
    painter.paint(&folder.0, &drawing, (32, 32), (0, 0))?;
    assert_eq!(painter.cached_image_bytes(), 8_192);
    Ok(())
}

#[test]
fn paint_cached_keeps_stale_images_and_reports_pending() -> Outcome {
    let body = "return { { kind = 'image', src = 'wall.png', width = 8, height = 8 } }";
    let folder = Folder::new("cached-img", &look(body))?;
    let wall = folder.0.join("wall.png");
    save_solid_png(&wall, 8, 8, [200, 40, 20, 255])?;
    let drawing = Look::load(&folder.0)?.window(&window(&[]))?;
    let mut painter = Painter::new(&[], &[], &[]);

    // Cold cache does not touch disk and reports the missing picture separately from stale.
    let Painted {
        picture: blank,
        missing,
        stale,
    } = painter.paint_cached(&folder.0, &drawing, (8, 8), (0, 0))?;
    assert_eq!(missing, vec!["wall.png"]);
    assert!(stale.is_empty());
    assert_eq!(painter.cached_image_bytes(), 0);
    assert_eq!(&blank.data()[..4], &[0, 0, 0, 0]);

    // Decoded off-thread and installed: now draws cleanly with nothing missing or stale.
    let decoded = decode_image(&folder.0, "wall.png")?;
    assert!(painter.insert_image(&folder.0, "wall.png", decoded));
    let Painted {
        picture: painted,
        missing,
        stale,
    } = painter.paint_cached(&folder.0, &drawing, (8, 8), (0, 0))?;
    assert!(missing.is_empty());
    assert!(stale.is_empty());
    assert_eq!(&painted.data()[..4], &[200, 40, 20, 255]);

    // After marking stale, the cached picture keeps drawing while a refresh is requested.
    painter.mark_stale();
    let Painted {
        picture: old_pic,
        missing,
        stale,
    } = painter.paint_cached(&folder.0, &drawing, (8, 8), (0, 0))?;
    assert!(missing.is_empty());
    assert_eq!(stale, vec!["wall.png"]);
    assert_eq!(&old_pic.data()[..4], &[200, 40, 20, 255]);

    // Re-inserting unchanged pixels clears staleness without signalling a change.
    let same = decode_image(&folder.0, "wall.png")?;
    assert!(!painter.insert_image(&folder.0, "wall.png", same));
    let Painted { missing, stale, .. } =
        painter.paint_cached(&folder.0, &drawing, (8, 8), (0, 0))?;
    assert!(missing.is_empty());
    assert!(stale.is_empty());

    // A genuinely new picture signals a change and updates the output.
    save_solid_png(&wall, 8, 8, [20, 180, 60, 255])?;
    let updated = decode_image(&folder.0, "wall.png")?;
    assert!(painter.insert_image(&folder.0, "wall.png", updated));
    let Painted {
        picture: fresh,
        missing,
        stale,
    } = painter.paint_cached(&folder.0, &drawing, (8, 8), (0, 0))?;
    assert!(missing.is_empty());
    assert!(stale.is_empty());
    assert_eq!(&fresh.data()[..4], &[20, 180, 60, 255]);
    Ok(())
}

#[test]
fn paint_cached_rejects_drawings_larger_than_cache_limit() -> Outcome {
    let body = "return {
        { kind = 'image', src = 'a.png', width = 32, height = 32 },
        { kind = 'image', src = 'b.png', width = 32, height = 32 },
    }";
    let folder = Folder::new("over-cap", &look(body))?;
    save_solid_png(&folder.0.join("a.png"), 32, 32, [255, 0, 0, 255])?;
    save_solid_png(&folder.0.join("b.png"), 32, 32, [0, 255, 0, 255])?;
    let drawing = Look::load(&folder.0)?.window(&window(&[]))?;
    // Each 32x32 image is 4,096 bytes; together they exceed a 6,000-byte cache limit.
    let mut painter = Painter::new(&[], &[], &[]).with_image_limit(6_000);
    let a = decode_image(&folder.0, "a.png")?;
    let b = decode_image(&folder.0, "b.png")?;
    painter.insert_image(&folder.0, "a.png", a);
    painter.insert_image(&folder.0, "b.png", b);
    assert!(
        message(painter.paint_cached(&folder.0, &drawing, (32, 32), (0, 0)))
            .contains("memory limit")
    );
    Ok(())
}

#[test]
fn look_builds_from_preloaded_sources_without_disk() -> Outcome {
    let source = "local extra = use 'helper'
        local function none() return {} end
        return { name = extra.name, frame = { top = 20 }, screen = none, panel = none,
          cursor = none, window = function() return { extra.shape } end }";
    let folder = Folder::new("preloaded", source)?;
    fs::write(
        folder.0.join("helper.luau"),
        "return { name = 'Preloaded', shape = { kind = 'rect', width = 10, height = 10, hit = 'ok' } }",
    )?;
    let sources = read_sources(&folder.0)?;
    // Delete the folder on disk before instantiating the Luau VM.
    drop(folder);
    let loaded = Look::from_sources(sources)?;
    assert_eq!(loaded.name, "Preloaded");
    let drawing = loaded.window(&window(&[]))?;
    assert_eq!(drawing.hit(5.0, 5.0), Some("ok"));
    Ok(())
}
