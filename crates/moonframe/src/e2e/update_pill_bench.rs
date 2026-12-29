//! What a frame of the main window costs with no update to offer, as nearly
//! every frame is, and with the pill offering one. Run in release:
//!
//!   cargo test --release -p moonframe --features updates --lib e2e::update_pill_bench -- --ignored --nocapture

use {super::*, crate::e2e::layers_frame_bench::frames};

const SHELL: &str = r#"
return mod {
	view = function()
		local rows = {}
		for i = 1, 200 do
			table.insert(rows, ui.row { ui.text { `Stop {i}` }, ui.spacer(), ui.text { "Open", tone = "muted" } })
		end
		return ui.column { grow = true, scroll = true, table.unpack(rows) }
	end,
}
"#;

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_with_and_without_an_offer(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    println!("no offer: {}", frames(window.cx));
    let release = crate::update::Release {
        version: "9.0.0".to_owned(),
        page: "https://example.com/release".to_owned(),
        asset: None,
        sums: None,
        notes: Vec::new(),
    };
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.offer_update(release, cx));
    window.settle();
    println!("an offer: {}", frames(window.cx));
}
