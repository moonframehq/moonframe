//! What a list and a search cost with years of chats: 5,000 of them, with
//! 100,000 messages. A result is due within one frame at 120 Hz.

use {
    super::{
        Told,
        db::{Db, Record},
        heard,
        pages::{Now, Place},
        said::{self, Said},
        save::{When, Words},
    },
    crate::{Phase, State, room},
    std::{
        collections::HashSet,
        time::{Duration, Instant},
    },
};

const CHATS: usize = 5_000;
const EACH: usize = 20;
const FRAME: Duration = Duration::from_micros(8_333);

/// The same numbers at every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % below as u64).unwrap()
    }

    /// Words as often as in a language: a few come all the time.
    fn word(&mut self, words: &[String]) -> usize {
        let most = self.next(words.len()) + 1;
        self.next(most).min(self.next(most))
    }
}

fn vocabulary(dice: &mut Dice) -> Vec<String> {
    const SOUNDS: [&str; 20] = [
        "a", "the", "é", "to", "in", "re", "co", "st", "ing", "er", "on", "ma", "pi", "lo", "ver",
        "qu", "sha", "ul", "ny", "bo",
    ];
    (0..20_000)
        .map(|n| {
            let sounds = 1 + n.min(3) / 2 + dice.next(3);
            let mut word: String = (0..sounds).map(|_| SOUNDS[dice.next(20)]).collect();
            if n > 200 {
                word.push_str(&(n % 97).to_string());
            }
            word
        })
        .collect()
}

fn fill(db: &Db) -> Vec<String> {
    let mut dice = Dice(88_172_645_463_325_252);
    let words = vocabulary(&mut dice);
    db.whole(|db| {
        for chat in 0..CHATS {
            db.run(
                "INSERT INTO chats (id, owner, agent, cwd, created, title, reply, updated, aged, heard)
                 VALUES (?1, 'shell', 'claude', '/tmp', ?2, 'A chat of some length', 'Done', ?2, ?2, 1)",
                rusqlite::params![format!("c{chat}"), i64::try_from(chat).unwrap() * 60_000],
            )?;
            let n = db.sqlite.last_insert_rowid();
            let said: Vec<Said> = (0..EACH)
                .map(|at| {
                    let length = if at % 2 == 0 { 12 } else { 80 };
                    let text: Vec<&str> =
                        (0..length).map(|_| words[dice.word(&words)].as_str()).collect();
                    match at % 2 {
                        0 => Said::user(text.join(" ")),
                        _ => Said::agent(text.join(" ")),
                    }
                })
                .collect();
            db.say(n, 0, &said)?;
            db.index(n, "A chat of some length", &said.iter().collect::<Vec<_>>())?;
        }
        Ok(())
    })
    .unwrap();
    words
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat history_cost -- --ignored --nocapture"]
fn history_cost() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("chats.sqlite")).unwrap();
    let started = Instant::now();
    let words = fill(&db);
    println!(
        "{CHATS} chats, {} messages in {:?}",
        CHATS * EACH,
        started.elapsed()
    );
    let size = std::fs::metadata(dir.path().join("chats.sqlite"))
        .unwrap()
        .len();
    println!("{} MiB on disk", size >> 20);

    let working = HashSet::new();
    let now = Now {
        time: 400_000_000,
        working: &working,
    };
    let common: Vec<String> = words[..40].to_vec();
    let rare: Vec<String> = words[15_000..15_040].to_vec();
    let prefixes = |letters: usize| -> Vec<String> {
        let mut cut: Vec<String> = words
            .iter()
            .map(|word| word.chars().take(letters).collect())
            .collect();
        cut.sort_unstable();
        cut.dedup();
        cut.truncate(60);
        cut
    };
    let pairs: Vec<String> = common
        .iter()
        .zip(&rare)
        .map(|(a, b)| format!("{a} {b}"))
        .collect();
    let two: Vec<String> = common.windows(2).map(|two| two.join(" ")).collect();
    let mut late = Vec::new();
    for (name, texts) in [
        ("common words", common),
        ("rare words", rare),
        ("1 letter", prefixes(1)),
        ("2 letters", prefixes(2)),
        ("a common and a rare word", pairs),
        ("two common words", two),
        ("no such word", vec!["zzzz".to_owned()]),
    ] {
        let mut took = Vec::new();
        let mut hits = 0;
        for _ in 0..400usize.div_ceil(texts.len()) {
            for text in &texts {
                let started = Instant::now();
                let found = db.search(text, (Place::All, None), None, 50, &now).unwrap();
                took.push(started.elapsed());
                hits = hits.max(found["hits"].as_array().unwrap().len());
            }
        }
        took.sort_unstable();
        let at = |part: usize| took[(took.len() - 1) * part / 100];
        println!(
            "{name}: p50 {:?}, p95 {:?}, max {:?}, up to {hits} hits",
            at(50),
            at(95),
            at(100)
        );
        if at(95) > FRAME {
            late.push(name);
        }
    }
    let timed = |name: &str, work: &dyn Fn()| {
        let started = Instant::now();
        (0..50).for_each(|_| work());
        println!("{name}: {:?}", started.elapsed() / 50);
    };
    timed("a page of 100", &|| {
        db.page((Place::All, None), None, 100, &now).unwrap();
    });
    timed("app.chat.history", &|| {
        db.summary().unwrap();
    });
    timed("a chat's index again", &|| {
        let said = db.messages(1).unwrap();
        db.index(1, "A title", &said.iter().collect::<Vec<_>>())
            .unwrap();
    });
    assert!(late.is_empty(), "over a frame at p95: {late:?}");
}

/// What the end of a turn costs: on the thread that reads the chat program,
/// with the chats locked, and then on the history's own.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat turn_cost -- --ignored --nocapture"]
fn turn_cost() {
    let half = |mut took: Vec<Duration>| {
        took.sort_unstable();
        (took[took.len() / 2], took[took.len() * 95 / 100])
    };
    for turns in [5, 50, 500] {
        let answer = "An answer of a few lines, with `code` in it. ".repeat(20);
        let mut chat = room::tests::busy(0, turns, Phase::Live);
        let transcript = chat.transcript.as_mut().unwrap();
        for entry in &mut transcript.entries {
            if let herdr_chat_protocol::EntryKind::Agent { text } = &mut entry.kind {
                *text = format!("{} {answer}", entry.id.0);
            }
        }
        let transcript = transcript.clone();
        let words = Words {
            record: Record::of(&chat),
            said: said::of(&transcript),
            title: None,
            when: When::Finished,
            seen: false,
        };
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("chats.sqlite")).unwrap();
        // As after the turn before: all but the last is kept already.
        let mut before = words.clone();
        before.said.truncate(before.said.len() - 2);
        let mut state = State::default();
        let (jobs, taken) = std::sync::mpsc::channel();
        state.history.jobs = Some(jobs);
        state.chats.push(chat);
        let (mut reads, mut streams, mut saves) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..60 {
            let started = Instant::now();
            heard(&mut state, "c0", Told::TurnEnded);
            reads.push(started.elapsed());
            drop(taken.try_iter().collect::<Vec<_>>());
            let started = Instant::now();
            (0..100).for_each(|_| heard(&mut state, "c0", Told::Other));
            streams.push(started.elapsed() / 100);
            db.run("DELETE FROM chats", []).unwrap();
            db.save(&before, 1).unwrap();
            let started = Instant::now();
            db.save(&words, 2).unwrap();
            saves.push(started.elapsed());
        }
        let bytes: usize = words.said.iter().map(|said| said.text.len()).sum();
        println!("{turns} turns, {} KiB said (p50, p95):", bytes >> 10);
        println!(
            "  chat's thread, a turn's end {:?}, each other message {:?}",
            half(reads),
            half(streams)
        );
        println!("  chat-history thread, the save {:?}", half(saves));
    }
}
