use {
    meridian_look::{App, Error, Look, Painter, PanelInfo, ScreenInfo, Tab, WindowInfo},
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
