//! Several writers at one board, in one app and in two.

use {
    super::*,
    std::{
        collections::BTreeMap,
        process::{Child, Command, Stdio},
    },
};

const WRITERS: usize = 4;
/// Changes made in all.
const CHANGES: usize = 1_000;
/// Where the test asks a second process to write.
const FILE: &str = "MOONFRAME_BOARDS_TEST";

fn made(desk: &Desk) -> String {
    let ask = json!({ "ask": "make", "title": "Order flow", "kind": "diagram", "chat": "a" });
    desk.done(&ask).unwrap()["board"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A small random generator, the same at every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// A copy of a board kept by changes alone, as a window's is.
#[derive(Default)]
struct Copy {
    revision: u64,
    items: BTreeMap<String, Value>,
}

impl Copy {
    fn hear(&mut self, read: &Value) {
        if read["since"].is_null() {
            self.items.clear();
        }
        for item in read["items"].as_array().unwrap() {
            let id = item["id"].as_str().unwrap().to_owned();
            self.items.insert(id, item.clone());
        }
        for id in read["removed"].as_array().unwrap() {
            self.items.remove(id.as_str().unwrap());
        }
        self.revision = read["revision"].as_u64().unwrap();
    }

    fn read(&mut self, desk: &Desk, board: &str) {
        let ask = json!({ "ask": "read", "board": board, "since": self.revision });
        self.hear(&desk.done(&ask).unwrap());
    }

    fn random(&self, dice: &mut Dice) -> Value {
        let of = |kind: &str| -> Vec<&String> {
            let items = self.items.iter();
            items
                .filter(|(_, item)| item["kind"] == kind)
                .map(|(id, _)| id)
                .collect()
        };
        let shapes = of("shape");
        let mut pick = |ids: &[&String]| {
            let at = usize::try_from(dice.roll(ids.len().max(1) as u64)).unwrap();
            ids.get(at)
                .map_or_else(|| "none".to_owned(), |id| (*id).clone())
        };
        let (one, two, link) = (pick(&shapes), pick(&shapes), pick(&of("link")));
        let new = format!("n{}", dice.roll(60));
        let at = dice.roll(900);
        match dice.roll(12) {
            0..3 => json!([{ "op": "put", "id": new, "kind": "shape", "fields":
                { "page": "p", "kind": "box", "x": at, "y": at, "w": 90, "h": 40 } }]),
            3..5 => json!([{ "op": "put", "id": format!("l{new}"), "kind": "link", "fields":
                { "page": "p", "from": one, "to": two } }]),
            5..7 => json!([{ "op": "set", "id": one, "fields": { "x": at } },
                { "op": "set", "id": two, "fields": { "y": at } }]),
            7 | 8 => json!([{ "op": "set", "id": one, "fields": { "label": new } }]),
            9 => json!([{ "op": "move", "id": one, "after": two }]),
            10 => json!([{ "op": "remove", "id": one }]),
            _ => json!([{ "op": "remove", "id": link }]),
        }
    }
}

/// Makes `count` changes from what it last read, which others have moved on
/// from; returns those made, with their revisions.
fn write(desk: &Desk, board: &str, by: &str, count: usize) -> Vec<(u64, Value)> {
    let mut dice = Dice(by.bytes().fold(7, |seed, byte| seed * 31 + u64::from(byte)));
    let mut copy = Copy::default();
    let mut done = Vec::new();
    for number in 0..count {
        if dice.roll(4) == 0 || number == 0 {
            copy.read(desk, board);
        }
        let change = json!({
            "ask": "change", "board": board, "id": number.to_string(), "by": by,
            "seen": copy.revision, "ops": copy.random(&mut dice),
        });
        let mut answer = desk.ask(&change).unwrap();
        if dice.roll(10) == 0 {
            // Its answer was lost, so it is sent again.
            let again = desk.ask(&change).unwrap();
            if !answer["error"].is_string() {
                assert_eq!(again["revision"], answer["revision"]);
            }
            if !again["error"].is_string() {
                answer = again;
            }
        }
        if let Some(revision) = answer["revision"].as_u64() {
            // One that found all as it wanted made none.
            if answer["new"] == true {
                done.push((revision, change));
            }
        }
    }
    done
}

fn start(desk: &Desk, board: &str) -> (u64, Value) {
    let change = json!({
        "ask": "change", "board": board, "id": "page", "by": "first", "seen": 0,
        "ops": [{ "op": "put", "id": "p", "kind": "page", "fields": { "title": "One" } }],
    });
    let revision = desk.done(&change).unwrap()["revision"].as_u64().unwrap();
    (revision, change)
}

/// The board as `done` makes it, one after another on an empty one, is the
/// one there: nothing that was made is lost, and nothing else is there.
fn is_all(desk: &Desk, board: &str, mut done: Vec<(u64, Value)>) {
    done.sort_by_key(|(revision, _)| *revision);
    let mut again = crate::board::Board::new(board, "Order flow", "diagram");
    for (revision, mut change) in done {
        let asked = change.as_object_mut().unwrap();
        for extra in ["ask", "board"] {
            asked.remove(extra);
        }
        let change = serde_json::from_value(change).unwrap();
        assert_eq!(again.apply(&change).unwrap().revision, revision);
    }
    let ask = json!({ "ask": "read", "board": board });
    assert_eq!(again.read(None), desk.done(&ask).unwrap());
}

/// Follows a board until it is at `last`.
fn follow(desk: &Desk, board: &str, last: &Mutex<Option<u64>>) -> Copy {
    let mut copy = Copy::default();
    copy.read(desk, board);
    while last.lock().unwrap().is_none_or(|last| copy.revision < last) {
        let ask = json!({ "ask": "wait", "board": board, "since": copy.revision });
        copy.hear(&desk.done(&ask).unwrap());
    }
    copy
}

#[test]
fn a_thousand_changes_by_four_writers_leave_all_with_one_board() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    // Two apps of one user, two writers in each.
    let desks = [Desk::new(&file), Desk::new(&file)];
    let board = made(&desks[0]);
    let mut done = vec![start(&desks[0], &board)];
    desks[1]
        .done(&json!({ "ask": "list", "chat": "b" }))
        .unwrap();
    assert!(desks[0].keeps() && !desks[1].keeps());

    let last = Mutex::new(None);
    thread::scope(|scope| {
        let copies: Vec<_> = desks
            .iter()
            .map(|desk| scope.spawn(|| follow(desk, &board, &last)))
            .collect();
        let writers: Vec<_> = (0..WRITERS)
            .map(|number| {
                let (desk, board) = (&desks[number % 2], &board);
                scope.spawn(move || write(desk, board, &format!("w{number}"), CHANGES / WRITERS))
            })
            .collect();
        for writer in writers {
            done.extend(writer.join().unwrap());
        }
        // One more, which those who follow end at.
        let end = json!({
            "ask": "change", "board": board, "id": "end", "by": "first", "seen": u64::MAX,
            "ops": [{ "op": "set", "id": "p", "fields": { "title": "End" } }],
        });
        // Held until its revision is known, so that nobody waits for more.
        let mut held = last.lock().unwrap();
        let revision = desks[1].done(&end).unwrap()["revision"].as_u64().unwrap();
        *held = Some(revision);
        drop(held);
        done.push((revision, end));

        let whole = desks[0]
            .done(&json!({ "ask": "read", "board": board }))
            .unwrap();
        let mut one = Copy::default();
        one.hear(&whole);
        for copy in copies {
            let copy = copy.join().unwrap();
            assert_eq!((copy.revision, &copy.items), (one.revision, &one.items));
        }
    });
    assert!(done.len() > CHANGES / 4, "{} were made", done.len());
    is_all(&desks[1], &board, done);
}

/// Runs in a process of its own, for the tests below.
#[test]
fn second_process() {
    let Ok(file) = std::env::var(FILE) else {
        return;
    };
    let desk = Desk::new(Path::new(&file));
    let done = write(&desk, "order-flow", "other", 200);
    assert!(!desk.keeps());
    std::fs::write(
        Path::new(&file).with_extension("done"),
        serde_json::to_string(&done).unwrap(),
    )
    .unwrap();
}

fn second(file: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "desk::tests::second_process"])
        .env(FILE, file)
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn two_processes_change_one_board() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    let desk = Desk::new(&file);
    let board = made(&desk);
    let mut done = vec![start(&desk, &board)];
    let mut other = second(&file);
    done.extend(write(&desk, &board, "this", 200));
    assert!(other.wait().unwrap().success());
    let theirs = std::fs::read_to_string(file.with_extension("done")).unwrap();
    let theirs: Vec<(u64, Value)> = serde_json::from_str(&theirs).unwrap();
    assert!(!theirs.is_empty());
    done.extend(theirs);
    is_all(&desk, &board, done);
}

#[test]
fn another_app_takes_over_when_the_first_closes_and_undo_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    let (first, second) = (Desk::new(&file), Desk::new(&file));
    let board = made(&first);
    let (revision, _) = start(&first, &board);
    thread::scope(|scope| {
        let waits = scope
            .spawn(|| second.done(&json!({ "ask": "wait", "board": board, "since": revision })));
        while !second.role_is_guest() {
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(50));
        first.close();
        assert!(first.ask(&json!({ "ask": "list", "chat": "a" })).is_err());
        let undo = json!({ "ask": "undo", "board": board, "by": "first", "id": "u" });
        assert_eq!(second.done(&undo).unwrap()["revision"], revision + 1);
        assert_eq!(waits.join().unwrap().unwrap()["removed"], json!(["p"]));
    });
    assert!(second.keeps());
}

impl Desk {
    fn role_is_guest(&self) -> bool {
        matches!(*self.role(), Role::Guest(_))
    }
}

#[test]
fn a_chat_uses_its_own_boards_until_it_is_over() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::new(&dir.path().join("boards.sqlite"));
    let board = made(&desk);
    assert_eq!(
        (board.as_str(), made(&desk).as_str()),
        ("order-flow", "order-flow-2")
    );
    let allowed = |chat: &str| {
        let ask = json!({ "ask": "open", "chat": chat, "board": board });
        desk.done(&ask).unwrap()["allowed"] == true
    };
    assert!(allowed("a") && !allowed("b"));
    desk.done(&json!({ "ask": "allow", "chat": "b", "board": board }))
        .unwrap();
    desk.done(&json!({ "ask": "revoke", "chat": "a" })).unwrap();
    assert!(!allowed("a") && allowed("b"));
    desk.done(&json!({ "ask": "remove", "board": board }))
        .unwrap();
    assert!(
        desk.done(&json!({ "ask": "read", "board": board }))
            .is_err()
    );
}

#[test]
fn only_an_app_with_the_pass_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    let (desk, guest) = (Desk::new(&file), Desk::new(&file));
    let board = made(&desk);
    let socket = address(&file);
    let remove = json!({ "ask": "remove", "board": board });
    for line in [
        remove.clone(),
        json!({ "asked": remove }),
        json!({ "pass": "", "asked": remove }),
        json!({ "pass": pass::pass("", APPS), "asked": remove }),
    ] {
        let answer = socket::ask(&socket, &line.to_string()).unwrap();
        assert_eq!(answer, json!({ "closed": true }).to_string());
    }
    guest
        .done(&json!({ "ask": "read", "board": board }))
        .unwrap();
    assert!(!guest.keeps());
}

#[test]
fn a_wait_ends_when_it_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    let desks = [Desk::new(&file), Desk::new(&file)];
    let board = made(&desks[0]);
    for (number, desk) in desks.iter().enumerate() {
        desk.done(&json!({ "ask": "list", "chat": "a" })).unwrap();
        let token = number.to_string();
        let wait = json!({ "ask": "wait", "board": board, "since": 0, "token": token });
        // Told before it began, then while it waits.
        desk.wake(&token);
        assert_eq!(desk.done(&wait).unwrap()["revision"], 0);
        thread::scope(|scope| {
            let waits = scope.spawn(|| desk.done(&wait));
            thread::sleep(Duration::from_millis(50));
            desk.wake("another");
            thread::sleep(Duration::from_millis(50));
            assert!(!waits.is_finished());
            desk.wake(&token);
            assert_eq!(waits.join().unwrap().unwrap()["revision"], 0);
        });
    }
}
