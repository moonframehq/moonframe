//! A change of 500 operations to a board of 5,000 items: applied, kept in
//! the file, and read by a window that follows. `cargo bench -p
//! moonframe-boards`.

use {
    moonframe_boards::desk::Desk,
    serde_json::{Value, json},
    std::time::{Duration, Instant},
};

const ROUNDS: usize = 100;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let desk = Desk::new(&dir.path().join("boards.sqlite"));
    let ask = |asked: Value| -> Result<Value, String> {
        let answer = desk.ask(&asked)?;
        match answer["error"].as_str() {
            Some(error) => Err(error.to_owned()),
            None => Ok(answer),
        }
    };
    ask(json!({ "ask": "make", "title": "Bench", "kind": "diagram", "chat": "a" }))?;
    let change = |id: String, ops: Vec<Value>| {
        ask(
            json!({ "ask": "change", "board": "bench", "id": id, "by": "a", "seen": 0, "ops": ops }),
        )
    };
    change("page".into(), vec![
        json!({ "op": "put", "id": "p", "kind": "page", "fields": { "title": "One" } }),
    ])?;
    for part in 0..10 {
        let count = if part == 9 {
            499
        } else {
            500
        };
        let put = (0..count).map(|n| {
            json!({ "op": "put", "id": format!("s{}", part * 500 + n), "kind": "shape", "fields":
                { "page": "p", "kind": "box", "x": n, "y": part, "w": 130, "h": 56, "label": "A shape" } })
        });
        change(format!("put{part}"), put.collect())?;
    }
    for size in [1, 500] {
        let (mut changed, mut read) = (Vec::new(), Vec::new());
        for round in 0..ROUNDS {
            let set = (0..size).map(|n| {
                let id = format!("s{}", (n * 7 + round) % 4_999);
                json!({ "op": "set", "id": id, "fields": { "x": round * 3 + 1, "y": n } })
            });
            let ops = set.collect();
            let since = Instant::now();
            let done = change(format!("set{size}-{round}"), ops)?;
            changed.push(since.elapsed());
            let before = done["revision"].as_u64().unwrap_or(1) - 1;
            let since = Instant::now();
            ask(json!({ "ask": "read", "board": "bench", "since": before }))?;
            read.push(since.elapsed());
        }
        println!("{size} operations on 5,000 items: {}", told(changed));
        println!("  read by a window that follows: {}", told(read));
    }
    Ok(())
}

fn told(mut times: Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |part: usize| {
        times
            .get(times.len() * part / 100)
            .copied()
            .unwrap_or_default()
    };
    format!("median {:.2?}, 95% under {:.2?}", at(50), at(95))
}
