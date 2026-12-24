//! What the feed reader costs at the most the provider shares: a hundred
//! feeds and three hundred entries. Each has to fit a 120 Hz frame, 8.33 ms,
//! with room to spare. A timing, run by hand.

use {super::*, std::time::Instant};

const READER: &str = "shell/feed-reader#news";
const FEEDS: i64 = 100;
const ENTRIES: i64 = 300;

fn published(round: i64) -> Data {
    let feeds = (0..FEEDS).map(|n| {
        Data::map([
            ("id", n.to_string().into()),
            ("title", format!("Feed number {n}").into()),
            ("host", "example.com".into()),
            ("unread", 3.into()),
        ])
    });
    let entries = (0..ENTRIES).map(|n| {
        Data::map([
            ("id", (1000 + n).to_string().into()),
            ("feed", (n % FEEDS).to_string().into()),
            (
                "title",
                format!("Entry {n} with a title of a usual length").into(),
            ),
            (
                "excerpt",
                "What it says at its start, cut. ".repeat(6).into(),
            ),
            ("time", (1_798_099_200 - n * 600).into()),
            // One changes each time, as when an article is opened.
            ("read", (n == round % ENTRIES).into()),
            ("starred", false.into()),
        ])
    });
    Data::map([
        ("available", true.into()),
        ("refreshing", false.into()),
        ("unread", 300.into()),
        ("feeds", Data::List(feeds.collect())),
        ("entries", Data::List(entries.collect())),
    ])
}

fn told(what: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    eprintln!("{what}: median {median:.2} ms, worst {worst:.2} ms");
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core feed_reader_cost -- --ignored --nocapture"]
fn a_full_reader() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"local reader = use "feed-reader"
return mod { view = function() return reader { id = "news" } end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    ws.set_host("feeds", published(0));
    let timed = |run: &mut dyn FnMut(i64)| -> Vec<f64> {
        (0..200)
            .map(|round| {
                let start = Instant::now();
                run(round);
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect()
    };
    let data: Vec<Data> = (0..200).map(published).collect();
    // Taken out one by one, as the host hands over what it was sent.
    let mut data = data.into_iter();
    let publications = timed(&mut |_| {
        if let Some(data) = data.next() {
            ws.set_host("feeds", data);
        }
    });
    let views = ["all", "unread", "7"];
    let picks = timed(&mut |round| {
        let view = views[round as usize % views.len()];
        ws.send(READER, READER, Data::map([("view", view.into())]));
    });
    let opens = timed(&mut |round| {
        let id = (1000 + round).to_string();
        ws.send(READER, READER, Data::map([("open", id.into())]));
        ws.take_outbox();
    });
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    told("a publication", publications);
    told("picking a view", picks);
    told("opening an entry", opens);
}
