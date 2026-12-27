//! `ui.cells` in Rune: the pieces its squares are painted from, and what a
//! thousand that change several times a second cost.

use {
    super::*,
    rune::render::{
        Gpu, Instance, KIND_SEGMENT, KIND_TRIANGLE, OFFSCREEN_FORMAT, Offscreen, Renderer,
    },
    std::time::{Duration, Instant},
};

fn pieces(window: &Runtime<Ui>, kind: f32) -> Vec<&Instance> {
    window
        .instances
        .iter()
        .filter(|piece| piece.params[1] == kind)
        .collect()
}

fn grid(cells: &str) -> Runtime<Ui> {
    let dir = folder(&format!(
        "return mod {{ view = function() return ui.cells {{ {cells} }} end }}"
    ));
    let window = open(dir.path());
    let problems = window.state.workspace().problems().len();
    assert_eq!(problems, 0);
    window
}

#[test]
fn a_square_takes_few_pieces_that_stay_inside_it() {
    // Sharp, round, and rounded: one piece, one, and three.
    for (radius, count) in [(0, 1), (10, 1), (4, 3)] {
        let window = grid(&format!(
            r##"cells = "a", columns = 1, size = 20, radius = {radius}, looks = {{ a = "#ff0000" }}"##
        ));
        let segments = pieces(&window, KIND_SEGMENT);
        assert_eq!(segments.len(), count, "radius {radius}");
        // Every piece, its caps included, ends on the square's edges.
        let mut edges = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for piece in segments {
            let ([x0, y0, x1, y1], half) = (piece.radii, piece.params[0]);
            let cap = half * piece.params[2];
            edges = [
                edges[0].min(x0 - cap),
                edges[1].min(y0 - half),
                edges[2].max(x1 + cap),
                edges[3].max(y1 + half),
            ];
        }
        // Two pixels a point.
        let size = [edges[2] - edges[0], edges[3] - edges[1]];
        assert_eq!(size, [40., 40.], "radius {radius}");
    }
}

#[test]
fn a_translucent_square_has_no_overlapping_pieces() {
    let window =
        grid(r##"cells = "a", columns = 1, size = 20, radius = 4, looks = { a = "#ff000080" }"##);
    assert!(pieces(&window, KIND_SEGMENT).is_empty());
    assert_eq!(pieces(&window, KIND_TRIANGLE).len(), 10);
}

/// A click on the text draws other squares.
const TURNING: &str = r##"
local LETTERS = { "a", "b", "a", "b", "s", "x", "." }
return mod {
	init = function() return { turn = 0 } end,
	update = function(state) state.turn += 1 end,
	view = function(state)
		local letters = table.create(1000)
		for n = 1, 1000 do
			letters[n] = LETTERS[(n * 31 + state.turn * n) % 7 + 1]
		end
		return ui.cells {
			cells = table.concat(letters), columns = 50, size = 13, gap = 3,
			looks = { a = "#4a80e4", b = "#5c90f0", s = "#f0b03f", x = "#4c4c48", ["."] = "#1d1d1a" },
		}
	end,
}
"##;

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

/// `MOONFRAME_CELLS_PNG=/abs/file.png` also saves the last frame.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-rune frames_of_a_thousand_squares -- --ignored --nocapture"]
fn frames_of_a_thousand_squares() {
    const SIZE: (u32, u32) = (1600, 1200);
    let dir = folder(TURNING);
    let mut window = open(dir.path());
    let gpu = Gpu::headless();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let target = Offscreen::new(device, SIZE.0, SIZE.1);
    let mut renderer = Renderer::new(device, OFFSCREEN_FORMAT);
    let (mut frames, mut uploads) = (Vec::new(), Vec::new());
    for turn in 0..220 {
        window.update(|ui, _| {
            ui.workspace_mut().send(
                moonframe_core::SHELL,
                moonframe_core::SHELL,
                Data::from("turn"),
            );
        });
        let start = Instant::now();
        window.frame(FRAME);
        let frame = start.elapsed();
        let start = Instant::now();
        renderer.prepare(
            device,
            queue,
            &mut window.text.atlas,
            &window.instances,
            SIZE,
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.draw(&mut encoder, &target.view, [0.; 4]);
        target.copy(&mut encoder);
        renderer.submit(queue, encoder);
        let upload = start.elapsed();
        let pixels = target.read(device);
        if turn >= 20 {
            frames.push(frame);
            uploads.push(upload);
        }
        if turn == 219
            && let Some(path) = std::env::var_os("MOONFRAME_CELLS_PNG")
        {
            rune::render::write_png(Path::new(&path), SIZE.0, SIZE.1, &pixels).unwrap();
        }
    }
    println!(
        "1,000 squares in Rune: {} pieces, median frame {:?}, upload and submit {:?}",
        window.instances.len(),
        median(frames),
        median(uploads)
    );
}
