//! `ui.tracks`: moonframe-edit's multitrack timeline, kept by mod and `id`
//! like any hosted view. The mod gives the edit document, the playhead and
//! the selection as props and hears each gesture as a message to its
//! `update`; the view never changes the document by itself. A mod applies
//! the operations an `edit` message carries (or hands them to a provider
//! that keeps the document) and passes the new document back.
//!
//! Props: `document` (the JSON of `plans/cutaway.md` as a table),
//! `playhead`, `selected` (clip ids), `peaks` (`{ [media] = { rate,
//! values } }`), `tool` (`select`, `blade`), `snap`, `follow`, `camera`
//! (`{ seq, fit = true }` or `{ seq, zoom = pixels per second }`),
//! `scroll_needs_focus`.
//!
//! Messages: `{ selected = ids }`, `{ seek = t }`, `{ edit = { ops, label
//! } }`, `{ play = true }`, `{ open = id }`, `{ tool = name }`, `{ zoom =
//! pixels per second }`.

#[cfg(all(test, feature = "capture"))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod bench;

use {
    crate::hosted::{HostView, Messenger, Registry, ViewInit},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::Data,
    moonframe_edit::{
        Document,
        view::{Peaks, TimelineEvent, TimelineView, Tool},
    },
    std::{collections::HashMap, sync::Arc},
};

/// Registers the view as `tracks`, which `ui.tracks` names.
pub(crate) fn register(registry: &mut Registry) {
    registry.insert("tracks", TracksHost::new);
}

pub(crate) struct TracksHost {
    view: Entity<TimelineView>,
    /// The props as the mod last gave them, so an unchanged document or
    /// peaks are not read again.
    document: Data,
    peaks: Data,
    /// Why the document given is not one.
    problem: Option<String>,
    /// The last `camera` request acted on, by its `seq`.
    camera_seq: Option<Data>,
    _events: Subscription,
}

impl TracksHost {
    fn new(init: &ViewInit, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.new(TimelineView::new);
        let messenger: Messenger = init.messenger();
        let events = cx.subscribe(&view, move |_, _, event: &TimelineEvent, _| {
            messenger.send(message(event))
        });
        let mut host = Self {
            view,
            document: Data::Nil,
            peaks: Data::Nil,
            problem: None,
            camera_seq: None,
            _events: events,
        };
        host.set_props(init.props(), cx);
        host
    }
}

fn message(event: &TimelineEvent) -> Data {
    let one = |key: &str, value: Data| Data::map([(key.to_owned(), value)]);
    match event {
        TimelineEvent::Select(ids) => one(
            "selected",
            Data::List(ids.iter().cloned().map(Data::String).collect()),
        ),
        TimelineEvent::Seek(t) => one("seek", Data::Number(*t)),
        TimelineEvent::Edit { ops, label } => {
            let ops = serde_json::to_value(ops).unwrap_or_default();
            let ops = moonframe_providers::from_json(&ops).unwrap_or_default();
            one(
                "edit",
                Data::map([
                    ("ops".to_owned(), ops),
                    ("label".to_owned(), Data::String(label.clone())),
                ]),
            )
        },
        TimelineEvent::Play => one("play", Data::Bool(true)),
        TimelineEvent::Open(id) => one("open", Data::String(id.clone())),
        TimelineEvent::Tool(tool) => one("tool", Data::String(tool.name().to_owned())),
        TimelineEvent::Zoom(pps) => one("zoom", Data::Number(f64::from(*pps))),
    }
}

/// The document a mod gave, read through JSON: a table, JSON text, or JSON
/// text in parts (as the `edit` provider shares an edit too big for a
/// table: a view's props take strings of at most 1 MiB).
pub(crate) fn document(data: &Data) -> Result<Document, String> {
    let parts: Option<Vec<&str>> = match data {
        Data::String(text) => Some(vec![text.as_str()]),
        Data::List(items) if !items.is_empty() => items
            .iter()
            .map(|item| match item {
                Data::String(text) => Some(text.as_str()),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    let doc = match parts {
        Some(parts) => {
            // Text past the most an edit weighs is not even parsed.
            if parts.iter().map(|p| p.len()).sum::<usize>() > moonframe_edit::ops::MOST_BYTES {
                return Err(format!(
                    "the document is over {} MB",
                    moonframe_edit::ops::MOST_BYTES >> 20
                ));
            }
            Document::from_json(&parts.concat())
        },
        None => Document::from_value(moonframe_providers::to_json(data)),
    }?;
    // The bounds the edit provider holds every edit to, so no mod can have
    // the window draw a document of a million clips each frame.
    doc.within_bounds()?;
    Ok(doc)
}

/// The most loudness values `peaks` keeps, all media together: hours of
/// sound at 100 a second.
const MOST_PEAKS: usize = 4_000_000;
/// The most loudness values a second of sound may have: one a sample.
const MOST_PEAK_RATE: f64 = 192_000.0;

fn peaks(data: &Data) -> HashMap<String, Peaks> {
    let Data::Map(map) = data else {
        return HashMap::new();
    };
    let mut left = MOST_PEAKS;
    map.iter()
        .filter_map(|(media, entry)| {
            // A rate a waveform can have: values a second, as many as a
            // second of sound has samples at most. Any other is dropped, so
            // no mod's prop makes the drawing index out of range.
            let rate = entry
                .get("rate")
                .and_then(Data::as_f64)
                .filter(|rate| rate.is_finite() && *rate > 0.0 && *rate <= MOST_PEAK_RATE)?
                as f32;
            let Some(Data::List(values)) = entry.get("values") else {
                return None;
            };
            // Past the budget the rest of a media's sound draws flat.
            let take = values.len().min(left);
            left -= take;
            let values = values[..take]
                .iter()
                .map(|v| v.as_f64().filter(|v| v.is_finite()).unwrap_or(0.0) as f32)
                .collect();
            Some((media.clone(), Peaks {
                rate,
                values: Arc::new(values),
            }))
        })
        .collect()
}

/// A list of strings, or the same as JSON text (`app.edit.selected_json`,
/// for a selection too big to publish as a list).
fn strings(data: Option<&Data>) -> Vec<String> {
    match data {
        Some(Data::String(text)) => serde_json::from_str::<Vec<String>>(text)
            .unwrap_or_default()
            .into_iter()
            .take(moonframe_edit::ops::MOST_CLIPS)
            .collect(),
        Some(Data::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Data::String(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn flag(props: &Data, key: &str, default: bool) -> bool {
    match props.get(key) {
        Some(Data::Bool(b)) => *b,
        _ => default,
    }
}

impl HostView for TracksHost {
    fn set_props(&mut self, given: &Data, cx: &mut Context<Self>) {
        let doc = given.get("document").cloned().unwrap_or_default();
        let read = (doc != self.document).then(|| {
            self.document = doc.clone();
            document(&doc)
        });
        let new_peaks = given.get("peaks").cloned().unwrap_or_default();
        let peaks = (new_peaks != self.peaks).then(|| {
            self.peaks = new_peaks.clone();
            peaks(&new_peaks)
        });
        let camera = given
            .get("camera")
            .filter(|c| c.get("seq") != self.camera_seq.as_ref())
            .cloned();
        if let Some(camera) = &camera {
            self.camera_seq = camera.get("seq").cloned();
        }
        let playhead = given.get("playhead").and_then(Data::as_f64);
        let selected = strings(given.get("selected"));
        let tool = match given.get("tool") {
            Some(Data::String(name)) => Tool::from_name(name),
            _ => Tool::Select,
        };
        let (snap, follow, needs) = (
            flag(given, "snap", true),
            flag(given, "follow", true),
            flag(given, "scroll_needs_focus", false),
        );
        let mut problem = self.problem.clone();
        self.view.update(cx, |view, cx| {
            match read {
                Some(Ok(doc)) => {
                    problem = None;
                    view.set_document(doc, cx);
                },
                Some(Err(why)) => problem = Some(why),
                None => {},
            }
            if let Some(peaks) = peaks {
                view.set_peaks(peaks, cx);
            }
            if let Some(t) = playhead {
                view.set_playhead(t, cx);
            }
            view.set_selected(selected, cx);
            view.set_tool(tool, cx);
            view.set_snap(snap);
            view.set_follow(follow);
            view.set_scroll_needs_focus(needs);
            if let Some(camera) = camera {
                if matches!(camera.get("fit"), Some(Data::Bool(true))) {
                    view.fit(cx);
                } else if let Some(pps) = camera.get("zoom").and_then(Data::as_f64) {
                    view.zoom_to(pps as f32, cx);
                }
            }
        });
        self.problem = problem;
        cx.notify();
    }
}

impl Render for TracksHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone().map(|problem| {
            let theme = cx.theme();
            div()
                .absolute()
                .bottom_2()
                .left_2()
                .right_2()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(theme.danger.opacity(0.15))
                .text_color(theme.danger)
                .text_xs()
                .child(problem)
        });
        div()
            .relative()
            .size_full()
            .child(self.view.clone())
            .children(problem)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{document, message},
        moonframe_core::Data,
        moonframe_edit::view::TimelineEvent,
    };

    #[test]
    fn a_luau_document_reads_with_empty_tables() {
        let clip = Data::map([
            ("id".to_owned(), Data::String("v1".into())),
            ("start".to_owned(), Data::Integer(0)),
            ("duration".to_owned(), Data::Number(2.5)),
            ("text".to_owned(), Data::String("Hi".into())),
            ("color".to_owned(), Data::List(Vec::new())),
        ]);
        let track = Data::map([
            ("id".to_owned(), Data::String("T1".into())),
            ("kind".to_owned(), Data::String("title".into())),
            ("clips".to_owned(), Data::List(vec![clip])),
        ]);
        let doc = Data::map([
            ("media".to_owned(), Data::List(Vec::new())),
            ("tracks".to_owned(), Data::List(vec![track])),
        ]);
        let doc = document(&doc).unwrap();
        assert_eq!(doc.tracks[0].clips[0].duration, 2.5);
        assert_eq!(doc.duration(), 2.5);
    }

    #[test]
    fn a_document_past_the_bounds_is_refused() {
        let clips: Vec<String> = (0..=moonframe_edit::ops::MOST_CLIPS)
            .map(|n| format!(r#"{{ "id": "c{n}", "start": {n}, "duration": 1, "text": "x" }}"#))
            .collect();
        let text = format!(
            r#"{{ "tracks": [ {{ "id": "CC", "kind": "caption", "clips": [{}] }} ] }}"#,
            clips.join(",")
        );
        assert!(
            document(&Data::String(text))
                .unwrap_err()
                .contains("at most")
        );
        let huge = "x".repeat(moonframe_edit::ops::MOST_BYTES + 1);
        assert!(document(&Data::String(huge)).unwrap_err().contains("MB"));
        let halves = Data::List(vec![
            Data::String("x".repeat(moonframe_edit::ops::MOST_BYTES / 2 + 1)),
            Data::String("x".repeat(moonframe_edit::ops::MOST_BYTES / 2 + 1)),
        ]);
        assert!(document(&halves).unwrap_err().contains("MB"));
    }

    #[test]
    fn peaks_of_no_sane_rate_are_dropped() {
        let entry = |rate: f64| {
            Data::map([
                ("rate".to_owned(), Data::Number(rate)),
                (
                    "values".to_owned(),
                    Data::List(vec![Data::Number(f64::NAN)]),
                ),
            ])
        };
        for bad in [f64::INFINITY, f64::NAN, 0.0, -1.0, 1e30] {
            let given = Data::map([("m".to_owned(), entry(bad))]);
            assert!(super::peaks(&given).is_empty(), "rate {bad}");
        }
        let kept = super::peaks(&Data::map([("m".to_owned(), entry(100.0))]));
        assert_eq!(kept["m"].values.as_slice(), &[0.0]);
    }

    #[test]
    fn a_document_reads_from_json_in_parts() {
        let json = r#"{"tracks":[{"id":"CC","kind":"caption","clips":[{"id":"c1","start":0,"duration":1,"text":"hi"}]}]}"#;
        let (a, b) = json.split_at(40);
        let parts = Data::List(vec![Data::String(a.into()), Data::String(b.into())]);
        assert_eq!(document(&parts).unwrap().clip_count(), 1);
    }

    #[test]
    fn a_selection_reads_from_json_text_too() {
        let text = Data::String(r#"["a", "b"]"#.to_owned());
        assert_eq!(super::strings(Some(&text)), vec![
            "a".to_owned(),
            "b".to_owned()
        ]);
        let list = Data::List(vec![Data::String("c".into())]);
        assert_eq!(super::strings(Some(&list)), vec!["c".to_owned()]);
    }

    #[test]
    fn a_document_reads_from_json_text_too() {
        let text = r#"{ "tracks": [ { "id": "V1", "kind": "video", "clips": [ { "id": "v", "start": 0, "duration": 3, "text": "x" } ] } ] }"#;
        let doc = document(&Data::String(text.to_owned())).unwrap();
        assert_eq!(doc.duration(), 3.0);
    }

    #[test]
    fn an_edit_reads_back_as_operations() {
        let event = TimelineEvent::Edit {
            ops: vec![moonframe_edit::Op::Split {
                clip: "v1".into(),
                at: 1.0,
            }],
            label: "Split".into(),
        };
        let data = message(&event);
        let ops = data.get("edit").and_then(|e| e.get("ops")).unwrap();
        let json = moonframe_providers::to_json(ops);
        assert_eq!(json[0]["op"], "split");
        assert_eq!(json[0]["clip"], "v1");
    }
}
