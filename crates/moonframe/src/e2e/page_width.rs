//! `page { width }` holds its content to a width it does not pass: centred
//! in a wide pane, and as wide as a narrower one, rather than clipped.

use super::*;

const PAGE: &str = r##"
local page = use "page"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.column { grow = true,
			page { title = "Workstreams", width = 720,
				ui.row { class = "body", ui.text "Each stream, its agents and its branch." } },
		})
	end,
}
"##;

#[gpui_kit::test]
fn a_page_width_is_a_cap_centred_in_a_wide_pane_and_shrinking_in_a_narrow_one(
    cx: &mut TestAppContext,
) {
    let mut window = open(cx, PAGE);
    window
        .cx
        .simulate_resize(gpui_kit::size(px(1200.), px(700.)));
    window.settle();
    let wide = window.bounds("page-content");
    assert_eq!(wide.size.width, px(720.));
    let middle = f32::from(wide.center().x);
    assert!((middle - 600.).abs() < 1., "centred: {wide:?}");

    window
        .cx
        .simulate_resize(gpui_kit::size(px(500.), px(700.)));
    window.settle();
    let narrow = window.bounds("page-content");
    assert!(narrow.size.width < px(500.), "{narrow:?}");
    assert!(
        narrow.left() >= px(0.) && narrow.right() <= px(500.),
        "not clipped: {narrow:?}"
    );
    // The header spans what the body does.
    let body = window.bounds("body");
    assert!(
        body.right() <= narrow.right() + px(0.5),
        "{body:?} in {narrow:?}"
    );
}
