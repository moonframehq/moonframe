//! What a frame of `ui.tracks` costs: a headless window showing edits of
//! 100 to 10,000 clips over six tracks, the sound with waveforms, drawn
//! idle, while the playhead scrubs and with every clip selected (Select
//! All), fitted and zoomed in. Run in release:
//!
//!   cargo test --release -p moonframe --features capture,tracks tracks::bench -- --ignored --nocapture

use {
    gpui_kit::{AppContext as _, HeadlessAppContext, px, size},
    moonframe_edit::{
        Clip, Document, Track, TrackKind,
        view::{Peaks, TimelineView},
    },
    std::{
        collections::HashMap,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// `n` clips spread over six tracks, one second each, the video and sound
/// reading one long recording whose waveform is known.
fn edit(n: usize) -> Document {
    let kinds = [
        ("CC", TrackKind::Caption),
        ("T1", TrackKind::Title),
        ("V2", TrackKind::Video),
        ("V1", TrackKind::Video),
        ("A1", TrackKind::Audio),
        ("A2", TrackKind::Audio),
    ];
    let mut doc = Document::default();
    doc.media.insert("m".into(), moonframe_edit::Media {
        path: "/take.mov".into(),
        duration: Some(1.0e6),
        ..Default::default()
    });
    for (id, kind) in kinds {
        let mut track = Track::new(id, kind, id);
        let per = n / kinds.len();
        for i in 0..per {
            let start = i as f64 * 1.2;
            let clip = if kind.generated() {
                Clip::text(format!("{id}-{i}"), format!("words {i}"), start, 1.0)
            } else {
                Clip::media(format!("{id}-{i}"), "m", start, start, 1.0)
            };
            track.clips.push(clip);
        }
        doc.tracks.push(track);
    }
    doc
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort();
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_idle_and_scrubbing() {
    let mut cx = HeadlessAppContext::with_platform(
        crate::render_entry::window::text_system(),
        Arc::new(crate::assets::Assets::new(None)),
        gpui_platform_capture::current_headless_renderer,
    );
    cx.update(gpui_kit::init);
    for n in [100, 1000, 5000, 10_000] {
        let mut view = None;
        let handle = cx
            .open_window(size(px(1600.0), px(400.0)), |_, cx| {
                let made = cx.new(TimelineView::new);
                view = Some(made.clone());
                made
            })
            .expect("a headless window");
        let view = view.expect("the view");
        let draw = |cx: &mut HeadlessAppContext| {
            let start = Instant::now();
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("drawn");
            start.elapsed()
        };
        // 100 values a second, as the media engine's peaks come.
        let values: Vec<f32> = (0..2_000_000)
            .map(|i| (i as f32 * 0.37).sin() * 0.5 + 0.5)
            .collect();
        let peaks = HashMap::from([("m".to_owned(), Peaks {
            rate: 100.0,
            values: Arc::new(values),
        })]);
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.set_document(edit(n), cx);
                v.set_peaks(peaks.clone(), cx);
            })
        });
        for _ in 0..3 {
            draw(&mut cx);
        }
        for fitted in [true, false] {
            cx.update(|cx| {
                view.update(cx, |v, cx| {
                    if fitted {
                        v.fit(cx)
                    } else {
                        v.zoom_to(120.0, cx)
                    }
                })
            });
            draw(&mut cx);
            let idle: Vec<Duration> = (0..30).map(|_| draw(&mut cx)).collect();
            let scrub: Vec<Duration> = (0..60)
                .map(|k| {
                    cx.update(|cx| view.update(cx, |v, cx| v.set_playhead(k as f64 * 0.25, cx)));
                    draw(&mut cx)
                })
                .collect();
            let all: Vec<String> = edit(n)
                .tracks
                .iter()
                .flat_map(|t| t.clips.iter().map(|c| c.id.clone()))
                .collect();
            cx.update(|cx| view.update(cx, |v, cx| v.set_selected(all, cx)));
            let chosen: Vec<Duration> = (0..30).map(|_| draw(&mut cx)).collect();
            cx.update(|cx| view.update(cx, |v, cx| v.set_selected(Vec::new(), cx)));
            let pps = cx.update(|cx| view.read(cx).camera().pps);
            println!(
                "{n:>5} clips ({pps:>7.1} px/s): idle {:>8.2?}, scrubbing {:>8.2?}, all selected {:>8.2?}",
                median(idle),
                median(scrub),
                median(chosen)
            );
        }
    }
}
