//! Deterministic pointer trace, no renderer or I/O in the measured loops.
use {
    meridian_layout::{Layout, Point, Rect, ScreenId, WindowId},
    std::{hint::black_box, time::Instant},
};

const STEPS: i32 = 100_000;

fn measure(name: &str, mut step: impl FnMut(i32)) {
    for i in 0..5000 {
        step(i);
    }
    let mut samples = [0.0; 7];
    for sample in &mut samples {
        let start = Instant::now();
        for i in 0..STEPS {
            step(black_box(i));
        }
        *sample = start.elapsed().as_secs_f64() * 1e9 / f64::from(STEPS);
    }
    samples.sort_by(f64::total_cmp);
    println!("{name}: {:.1} ns/step (median of 7 x {STEPS})", samples[3]);
}

fn main() {
    let mut layout = Layout::new(Rect::new(-1920, 0, 1920, 1080));
    for s in 0..3 {
        let screen = ScreenId(s);
        assert!(layout.add_screen(screen));
        for i in 0..32 {
            let x = i * 157 % 1900 - 180;
            let y = i * 79 % 1050 - 90;
            assert!(layout.add_window(
                screen,
                WindowId(s * 32 + i as u64),
                Rect::new(x, y, 540, 360)
            ));
        }
    }
    assert!(layout.begin_drag(0));
    assert!(layout.drag_to(540));
    measure("hit", |i| {
        black_box(layout.hit_test(Point::new(i * 41 % 1920 - 1920, i * 67 % 1080)));
    });
    measure("drag + enumerate visible placements + hit", |i| {
        let y = (i % 2160 - 1080).abs();
        black_box(layout.drag_to(y));
        for screen in layout.visible_screens() {
            black_box(screen);
            for window in layout.visible_windows(screen.id) {
                black_box(window);
            }
        }
        black_box(layout.hit_test(Point::new(-960, y)));
    });
}
