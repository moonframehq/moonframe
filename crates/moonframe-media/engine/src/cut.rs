//! A small edit as the document that plays it: shots that follow each other
//! with their own sound, titles over them and music under them. For a player
//! that keeps no document of its own (`clip-editor`).
//!
//! `{ id, shots = { { path, from, to } }, titles = { { text, at, length } },
//! music = { { path, volume, at, from, length } }, hidden = { video, titles,
//! music } }`: a shot without `to` runs to its file's end, and music without
//! `length` to the end of its file or of the cut.

use {
    serde_json::{Value, json},
    std::collections::BTreeMap,
};

/// The most shots and titles.
const MOST: usize = 200;
/// The shortest shot, in seconds.
const LEAST: f64 = 0.04;
/// How long titles take to come and go, and music to end.
const TITLE_FADE: f64 = 0.3;
const MUSIC_FADE: f64 = 1.5;
const MUSIC_VOLUME: f64 = 0.3;

/// The document for `cut`, asking `probe` what each file holds.
pub fn document(
    cut: &Value,
    probe: impl Fn(&str) -> Result<Value, String>,
) -> Result<Value, String> {
    let list = |key: &str| cut[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let hidden = |key: &str| cut["hidden"][key] == json!(true);
    let shots = list("shots");
    if shots.is_empty() || shots.len() + list("titles").len() + list("music").len() > MOST {
        return Err(format!(
            "a cut has 1 to {MOST} shots, titles and pieces of music"
        ));
    }
    let mut media = BTreeMap::new();
    let mut found: BTreeMap<&str, (String, Value)> = BTreeMap::new();
    let (mut pictures, mut sounds) = (Vec::new(), Vec::new());
    let (mut start, mut format) = (0., None::<Value>);
    for (at, shot) in shots.iter().enumerate() {
        let path = shot["path"].as_str().ok_or("a shot needs a `path`")?;
        if !found.contains_key(path) {
            let id = format!("m{}", found.len() + 1);
            media.insert(id.clone(), json!({ "path": path }));
            found.insert(path, (id, probe(path)?));
        }
        let (id, holds) = &found[path];
        let end = holds["duration"].as_f64().unwrap_or(0.);
        let from = shot["from"].as_f64().unwrap_or(0.).clamp(0., end);
        let to = shot["to"].as_f64().unwrap_or(end).min(end);
        let length = to - from;
        if length < LEAST {
            continue;
        }
        let clip = |kind: &str| json!({ "id": format!("{kind}{at}"), "media": id, "start": start, "in": from, "duration": length });
        if holds["video"] == json!(true) {
            pictures.push(clip("v"));
            format.get_or_insert_with(|| holds.clone());
        }
        if holds["audio"] == json!(true) {
            sounds.push(clip("a"));
        }
        start += length;
    }
    if start <= 0. {
        return Err("nothing is left of this cut".into());
    }
    let format = format.unwrap_or_default();
    let size = |key: &str, or: u64| format[key].as_u64().filter(|n| *n > 0).unwrap_or(or);
    let titles: Vec<Value> = list("titles")
        .iter()
        .enumerate()
        .filter_map(|(at, title)| {
            let from = title["at"].as_f64().unwrap_or(0.).max(0.);
            // One past the end would make the movie longer, over black.
            let length = title["length"].as_f64().unwrap_or(3.).min(start - from);
            let fade = TITLE_FADE.min(length / 3.);
            (length >= LEAST).then(|| json!({
                "id": format!("t{at}"), "text": title["text"], "start": from, "duration": length,
                "fade_in": fade, "fade_out": fade,
            }))
        })
        .collect();
    // Each on a track of its own: titles may overlap, clips on one track may not.
    let mut tracks: Vec<Value> = titles
        .into_iter()
        .enumerate()
        .map(|(at, title)| json!({ "id": format!("T{at}"), "kind": "title", "hidden": hidden("titles"), "clips": [title] }))
        .collect();
    tracks
        .push(json!({ "id": "V", "kind": "video", "hidden": hidden("video"), "clips": pictures }));
    tracks.push(json!({ "id": "A", "kind": "audio", "clips": sounds }));
    // A track each, as for titles.
    let heard = music(list("music"), start, &probe)?;
    for (at, piece) in heard.iter().enumerate() {
        let id = format!("s{at}");
        media.insert(id.clone(), json!({ "path": piece.path }));
        // One that goes on in the next piece does not fade in between.
        let near = |a: f64, b: f64| (a - b).abs() < LEAST;
        let goes_on = heard.iter().any(|next| {
            next.path == piece.path
                && near(next.at, piece.at + piece.length)
                && near(next.from, piece.from + piece.length)
        });
        let fade = if goes_on {
            0.
        } else {
            MUSIC_FADE.min(piece.length / 2.)
        };
        tracks.push(json!({
            "id": format!("M{at}"), "kind": "audio", "muted": hidden("music"), "clips": [{
                "id": format!("music{at}"), "media": id, "start": piece.at, "in": piece.from,
                "duration": piece.length, "gain_db": 20. * piece.volume.log10(), "fade_out": fade,
            }],
        }));
    }
    Ok(json!({
        "fps": format["fps"].as_f64().filter(|fps| *fps >= 1.).unwrap_or(30.),
        "width": size("width", 1280),
        "height": size("height", 720),
        "media": media,
        "tracks": tracks,
    }))
}

/// A piece of music as it is heard: from `at` in the cut and `from` in its
/// file.
struct Piece<'a> {
    path: &'a str,
    at: f64,
    from: f64,
    length: f64,
    volume: f64,
}

/// The pieces of `asked` heard in a cut of `total` seconds.
fn music<'a>(
    asked: &'a [Value],
    total: f64,
    probe: impl Fn(&str) -> Result<Value, String>,
) -> Result<Vec<Piece<'a>>, String> {
    let mut heard = Vec::new();
    for piece in asked {
        let path = piece["path"].as_str().ok_or("music needs a `path`")?;
        let holds = probe(path)?;
        if holds["audio"] != json!(true) {
            return Err(format!("{}: no sound in it", crate::input::path(path)));
        }
        let number = |key: &str| piece[key].as_f64();
        let at = number("at").unwrap_or(0.).max(0.);
        let from = number("from").unwrap_or(0.).max(0.);
        let length = number("length")
            .unwrap_or(f64::MAX)
            .min(holds["duration"].as_f64().unwrap_or(0.) - from)
            .min(total - at);
        if length >= LEAST {
            heard.push(Piece {
                path,
                at,
                from,
                length,
                volume: number("volume").unwrap_or(MUSIC_VOLUME).clamp(0.001, 1.),
            });
        }
    }
    Ok(heard)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, moonframe_edit::Document};

    fn probe(path: &str) -> Result<Value, String> {
        match path {
            "/a.mp4" => Ok(
                json!({ "duration": 10., "video": true, "audio": true, "width": 640, "height": 360, "fps": 24. }),
            ),
            "/silent.mp4" => Ok(
                json!({ "duration": 4., "video": true, "audio": false, "width": 100, "height": 100, "fps": 30. }),
            ),
            "/song.m4a" => Ok(json!({ "duration": 60., "video": false, "audio": true })),
            _ => Err(format!("{path}: not there")),
        }
    }

    fn read(cut: Value) -> Document {
        let document = Document::from_value(document(&cut, probe).unwrap()).unwrap();
        document.within_bounds().unwrap();
        document
    }

    #[test]
    fn shots_follow_each_other_with_titles_over_and_music_under() {
        let document = read(json!({
            "shots": [{ "path": "/a.mp4", "from": 2, "to": 5 }, { "path": "/silent.mp4" }, { "path": "/a.mp4", "from": 8, "to": 99 }],
            "titles": [{ "text": "One", "at": 0, "length": 2 }, { "text": "Two", "at": 1, "length": 50 }, { "text": "Late", "at": 30 }],
            "music": [{ "path": "/song.m4a", "volume": 0.5 }],
        }));
        assert!(
            (document.duration() - 9.).abs() < 0.05,
            "{}",
            document.duration()
        );
        assert_eq!(
            (document.width, document.height, document.fps),
            (640, 360, 24.)
        );
        let track = |id: &str| document.track(id).unwrap();
        let starts: Vec<f64> = track("V")
            .clips
            .iter()
            .map(|clip| clip.start.round())
            .collect();
        assert_eq!(starts, [0., 3., 7.]);
        assert_eq!(track("A").clips.len(), 2, "the silent shot has none");
        assert!((track("M0").clips[0].gain_db.unwrap() + 6.02).abs() < 0.01);
        assert!(
            document.track("T2").is_none(),
            "one past the end is left out"
        );
    }

    #[test]
    fn music_is_heard_where_it_was_put() {
        let document = read(json!({
            "shots": [{ "path": "/a.mp4" }],
            "music": [
                { "path": "/song.m4a", "at": 1, "from": 20, "length": 3 },
                { "path": "/song.m4a", "at": 4, "from": 23 },
                { "path": "/song.m4a", "at": 2, "from": 58 },
                { "path": "/song.m4a", "at": 10 },
            ],
        }));
        let heard = |id: &str| {
            let clip = &document.track(id).unwrap().clips[0];
            let round = |seconds: f64| seconds.round();
            (
                round(clip.start),
                round(clip.source.unwrap_or(0.)),
                round(clip.duration),
                clip.fade_out.is_some_and(|fade| fade > 0.),
            )
        };
        assert_eq!(heard("M0"), (1., 20., 3., false), "goes on in the next");
        assert_eq!(heard("M1"), (4., 23., 6., true), "to the end of the cut");
        assert_eq!(heard("M2"), (2., 58., 2., true), "to the end of its file");
        assert!(document.track("M3").is_none(), "past the end");
    }

    #[test]
    fn what_can_not_play_says_why() {
        for (cut, why) in [
            (json!({ "shots": [] }), "1 to"),
            (json!({ "shots": [{ "path": "/gone.mp4" }] }), "not there"),
            (
                json!({ "shots": [{ "path": "/a.mp4", "from": 5, "to": 5 }] }),
                "nothing is left",
            ),
            (
                json!({ "shots": [{ "path": "/a.mp4" }], "music": [{ "path": "/silent.mp4" }] }),
                "no sound",
            ),
        ] {
            let error = document(&cut, probe).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
    }
}
