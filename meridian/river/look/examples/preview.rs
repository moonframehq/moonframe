//! Draw a whole desktop in a look, without a compositor.
//!
//! `cargo run -p meridian-look --example preview -- looks/low-tide out.png [FONTS...]`

use {
    meridian_look::{App, Look, Painter, PanelInfo, Pixmap, ScreenInfo, Tab, WindowInfo},
    std::{path::Path, time::Instant},
};

fn app(id: &str, title: &str, icon: &str, running: bool, focused: bool) -> App {
    App {
        id: id.into(),
        title: title.into(),
        icon: icon.into(),
        running,
        focused,
    }
}

type Place = (i32, i32, i32, i32);
type Windows<'a> = &'a [(Place, bool, &'a [&'a str])];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [folder, out, fonts @ ..] = args.as_slice() else {
        return Err("usage: preview LOOK_FOLDER OUT.png [FONT_FOLDER...]".into());
    };
    let fonts: Vec<_> = fonts.iter().map(Path::new).collect();
    let mut painter = Painter::new(&fonts, &["Inter", "Helvetica Neue", "DejaVu Sans"], &[
        "DejaVu Sans Mono",
        "Menlo",
    ]);
    let look = Look::load(Path::new(folder))?;
    let (width, height, offset) = (1280, 720, 270);
    let mut map = Pixmap::new(width as u32, height as u32).ok_or("no picture")?;
    let apps = vec![
        app("sleeve", "Sleeve", "picture", true, false),
        app("files", "Files", "folder", true, false),
        app("terminal", "Terminal", "terminal", true, true),
        app("recorder", "Recorder", "tape", true, false),
        app("notes", "Notes", "note", false, false),
    ];
    let screens: [(&str, usize, i32, Windows); 2] = [
        ("Studio", 2, 0, &[
            ((40, 60, 620, 330), false, &["Field recorder"]),
            ((760, 84, 320, 260), false, &["Clips"]),
        ]),
        ("Low Tide", 1, offset, &[
            ((150, 60, 420, 420), false, &["Sleeve"]),
            ((620, 56, 440, 270), false, &["Files", "Tapes", "Press"]),
            ((420, 190, 420, 230), true, &["Terminal", "Notes"]),
        ]),
    ];
    for (name, index, y, windows) in screens {
        let info = ScreenInfo {
            width,
            height,
            name: name.into(),
            index,
            front: y > 0,
            apps: if y > 0 {
                apps.clone()
            } else {
                Vec::new()
            },
        };
        let start = Instant::now();
        let picture =
            painter.paint(look.folder(), &look.screen(&info)?, (width, height), (0, 0))?;
        println!("screen {name}: {:?}", start.elapsed());
        Painter::stamp(&mut map, &picture, 0, y);
        for &((wx, wy, w, h), focused, titles) in windows {
            let info = WindowInfo {
                width: w,
                height: h,
                focused,
                tabs: titles
                    .iter()
                    .enumerate()
                    .map(|(i, title)| Tab {
                        title: title.to_string(),
                        app: title.to_lowercase(),
                        active: i == 0,
                    })
                    .collect(),
            };
            let s = look.frame.shadow;
            let start = Instant::now();
            let size = (w + s * 2, h + s * 2);
            let picture = painter.paint(look.folder(), &look.window(&info)?, size, (s, s))?;
            println!("window {w}x{h}: {:?}", start.elapsed());
            Painter::stamp(&mut map, &picture, wx - s, wy - s + y);
        }
    }
    let info = PanelInfo {
        time: "09:41".into(),
        screens: vec!["Low Tide".into(), "Studio".into()],
        front: "Low Tide".into(),
        apps,
    };
    let start = Instant::now();
    let (w, h, drawing) = look.panel(&info)?;
    let picture = painter.paint(look.folder(), &drawing, (w, h), (0, 0))?;
    println!("panel {w}x{h}: {:?}", start.elapsed());
    Painter::stamp(&mut map, &picture, width - w, offset + look.bar);
    map.save_png(out)?;
    Ok(())
}
