//! Exports drawn for real: a diagram as SVG, written as a file and as a
//! PNG through GPUI's SVG renderer, with no window (CI has no GPU).

use {
    gpui_kit::HeadlessAppContext,
    moonframe_diagram::{
        Options,
        export::{Colors, Line, NodeColors, Paint, Pen},
        layout::{Approx, Measure as _, layout},
        parse,
    },
    std::sync::Arc,
};

#[test]
fn a_diagram_exports_as_svg_and_png() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    let renderer = cx.update(|cx| cx.svg_renderer());
    let diagram =
        parse::mermaid::parse("flowchart LR\n a[Export] --> b{Works?} -->|yes| c((Done))")
            .expect("parsed");
    let laid = layout(&diagram, &Approx, &Options::default(), None);
    let mut approx = |text: &str, size: f32, _| Line {
        width: Approx.width(text, size),
        rise: size * 0.35,
    };
    let node = |_, _, _: Option<&str>| NodeColors {
        fill: Paint::solid("#ffffff"),
        outline: Paint::solid("#d4d4d8"),
        text: Paint::solid("#18181b"),
    };
    let mut pen = Pen {
        font: "Helvetica",
        node: &node,
        measure: &mut approx,
    };
    let text = moonframe_diagram::export::svg(&diagram, &laid, &Colors::light(), &[], &mut pen);
    let name = format!("test-{}", std::process::id());
    let write = |text: &str, format: &str, to: Option<&str>| {
        super::export::write(
            text,
            format,
            super::export::place("shell/board#1", &name, to)?,
            &renderer,
        )
    };
    let svg = write(&text, "svg", None).expect("svg written");
    let png = write(&text, "png", None).expect("png written");
    assert!(write(&text, "gif", None).is_err());
    // Another export of the same view writes a file of its own.
    let again = write(&text, "svg", None).expect("svg written");
    assert_ne!(again, svg);
    assert!(svg.exists());
    let written = std::fs::read_to_string(&svg).expect("svg read");
    assert!(written.contains(">Works?<"), "{written}");
    let picture = image::open(&png).expect("png decodes");
    assert!(
        picture.width() > 200 && picture.height() > 60,
        "{}x{}",
        picture.width(),
        picture.height()
    );
    // A file the user picked is written once per pick, for its mod only.
    let dir = tempfile::tempdir().expect("a folder");
    let picked = dir.path().join("Checkout.png");
    let to = picked.to_str();
    assert!(write(&text, "png", to).is_err());
    moonframe_providers::grant_save("shell/other#1", &picked);
    assert!(write(&text, "png", to).is_err());
    assert!(!picked.exists());
    moonframe_providers::grant_save("shell/board#1", &picked);
    assert_eq!(write(&text, "png", to).as_ref(), Ok(&picked));
    assert!(image::open(&picked).is_ok());
    assert!(write(&text, "png", to).is_err());
    // One that can't be drawn leaves the file as it was.
    moonframe_providers::grant_save("shell/board#1", &picked);
    assert!(write("not a drawing", "png", to).is_err());
    assert!(image::open(&picked).is_ok());
    // `KEEP_EXPORTS=<folder>` keeps them, to look at.
    if let Some(keep) = std::env::var_os("KEEP_EXPORTS") {
        let keep = std::path::PathBuf::from(keep);
        let _ = std::fs::copy(&svg, keep.join("export.svg"));
        let _ = std::fs::copy(&png, keep.join("export.png"));
        for (colors, file) in [(Colors::light(), "light.svg"), (Colors::dark(), "dark.svg")] {
            let _ = std::fs::write(
                keep.join(file),
                moonframe_diagram::export::svg(&diagram, &laid, &colors, &["b".into()], &mut pen),
            );
        }
    }
    let _ = std::fs::remove_file(again);
    let _ = std::fs::remove_file(svg);
    let _ = std::fs::remove_file(png);
}
