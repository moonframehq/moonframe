//! third [--reuse] [--samples N]
//!
//! Commonplace Library, offline. Each scenario opens a new workspace, receives
//! a page (initial 0), warms up (update 0), then measures updates 1..=N.
//! Time one synchronous send or row dispatch including redraw. Construct the
//! input, run an independent unmodified Library and verify outside the timer.
use {
    moonframe_core::{Action, Data, ListWindow, Node, Workspace},
    std::{
        env, fs,
        io::{self, Write},
        time::{Duration, Instant},
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PAGE: usize = 200;
const WINDOW: usize = ListWindow::FIRST.len;
const LIBRARY: &str = include_str!("../../../apps/commonplace/mods/library/main.luau");

// Wrap the shipped callback without copying its implementation. Fail if
// source changes make the insertion point ambiguous.
fn variant(source: &str) -> Result<String> {
    let start = "row = function(i)";
    let end = "\n\t\t\tend,\n\t\t},";
    if source.matches(start).count() != 1 {
        return Err("expected one Library row callback".into());
    }
    let (before, rest) = source.split_once(start).ok_or("missing Library row")?;
    let (body, after) = rest.split_once(end).ok_or("missing end of Library row")?;
    // Source lines are part of node equality. Keep the helper on line one
    // before the Library header comment, leaving every ui call in place.
    let helper = include_str!("third/reuse.luau")
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("--"))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(format!(
        "{helper} {before}row = reuse(rows, offset, state, function(i){body}\n\t\t\tend),\n\t\t}},{after}"
    ))
}

fn open(library: &str) -> Result<(tempfile::TempDir, Workspace)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for folder in ["mods/library", "mods/feedback", "components"] {
        fs::create_dir_all(root.join(folder))?;
    }
    for (path, source) in [
        (
            "main.luau",
            include_str!("../../../apps/commonplace/main.luau"),
        ),
        (
            "style.luau",
            include_str!("../../../apps/commonplace/style.luau"),
        ),
        ("mods/library/main.luau", library),
        (
            "mods/feedback/main.luau",
            include_str!("../../../app/mods/feedback/main.luau"),
        ),
        (
            "components/note-page.luau",
            include_str!("../../../apps/commonplace/components/note-page.luau"),
        ),
        (
            "components/icon-button.luau",
            include_str!("../../../app/components/icon-button.luau"),
        ),
        (
            "components/segmented.luau",
            include_str!("../../../app/components/segmented.luau"),
        ),
    ] {
        fs::write(root.join(path), source)?;
    }
    let mut ws = Workspace::open_for_window(root, false, None, Default::default());
    ws.set_host("notes", Data::map([("available", true.into())]));
    let requests = ws.take_outbox();
    let expected = Data::map([
        ("id", "list".into()),
        ("kind", "list".into()),
        ("folder", "notes".into()),
        ("offset", 0.into()),
        ("limit", i64::try_from(PAGE)?.into()),
    ]);
    if !ws.problems().is_empty()
        || ws.style_error().is_some()
        || !requests.iter().any(|(to, from, msg)| {
            to == "notes" && from == "library" && msg.get("watch") == Some(&expected)
        })
    {
        return Err(format!(
            "Library startup: {:?}, {:?}, {requests:?}",
            ws.problems(),
            ws.style_error()
        )
        .into());
    }
    Ok((dir, ws))
}

struct Note {
    path: String,
    title: String,
    excerpt: String,
}

impl Note {
    fn new(index: usize) -> Self {
        Self {
            path: format!("notes/field-{index:03}.md"),
            title: format!("Field report {index}"),
            excerpt: format!("Observation {index} version A"),
        }
    }

    fn data(&self) -> Data {
        Data::map([
            ("path", self.path.clone().into()),
            ("title", self.title.clone().into()),
            (
                "excerpt",
                self.excerpt.replace(" version", "\n  version").into(),
            ),
        ])
    }
}

fn deliver(ws: &mut Workspace, notes: &[Note], click: Option<usize>) -> Result<Duration> {
    let start;
    if let Some(index) = click {
        let Some(Node::Stack(row)) = ws
            .list("library", "notes")
            .and_then(|list| list.rows.get(index))
        else {
            return Err("no note to click".into());
        };
        let action = row.action.clone().ok_or("no click action")?;
        start = Instant::now();
        ws.dispatch("library", &action);
    } else {
        let data = Data::map([
            ("offset", 0.into()),
            ("total", i64::try_from(notes.len())?.into()),
            ("rows", Data::List(notes.iter().map(Note::data).collect())),
        ]);
        let msg = Data::map([("view", "list".into()), ("data", data)]);
        start = Instant::now();
        ws.send("provider:notes", "library", msg);
    }
    let elapsed = start.elapsed();
    if !ws.problems().is_empty() {
        return Err(format!("Library update: {:?}", ws.problems()).into());
    }
    Ok(elapsed)
}

fn validate(
    ws: &mut Workspace,
    fresh: &mut Workspace,
    notes: &[Note],
    selected: &str,
    opened: bool,
) -> Result<u64> {
    let outbox = ws.take_outbox();
    if outbox != fresh.take_outbox()
        || outbox.len()
            != if opened {
                2
            } else {
                0
            }
    {
        return Err(format!("unexpected effects {outbox:?}").into());
    }
    for ((to, from, msg), kind) in outbox.iter().zip(["note", "context"]) {
        let watch = Data::map([
            ("id", kind.into()),
            ("kind", kind.into()),
            ("path", selected.into()),
        ]);
        if to != "notes" || from != "library" || msg.get("watch") != Some(&watch) {
            return Err(format!("wrong {kind} watch for {selected}: {msg:?}").into());
        }
    }
    fn view(ws: &Workspace) -> Option<&Node> {
        ws.slot("library")?.view()
    }
    if view(ws) != view(fresh) {
        return Err("Library view differs from fresh construction".into());
    }
    let list = ws.list("library", "notes").ok_or("missing notes list")?;
    if list.start != 0 || list.count != notes.len() || list.rows.len() != WINDOW {
        return Err("wrong notes window".into());
    }
    // FNV-1a over displayed text, open targets and selection in visual order.
    let mut hash = 0xcbf29ce484222325_u64;
    let mut add = |s: &str| {
        for byte in s.bytes().chain([0]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    };
    for (row, note) in list.rows.iter().zip(notes) {
        let Node::Stack(stack) = row else {
            return Err("expected a note stack".into());
        };
        let Some(Action::Send { to: None, msg }) = &stack.action else {
            return Err("expected a local note action".into());
        };
        let path = msg
            .get("open")
            .and_then(Data::as_str)
            .ok_or("missing open target")?;
        if path != note.path || stack.selected != (selected == path) {
            return Err(format!("wrong target or selection for {}", note.path).into());
        }
        add(path);
        add(if stack.selected {
            "selected"
        } else {
            ""
        });
        let expected = [&note.title, &note.excerpt, &note.path];
        if stack.children.len() != expected.len() {
            return Err("unexpected note children".into());
        }
        for (node, value) in stack.children.iter().zip(expected) {
            let Node::Text(text) = node else {
                return Err("missing note text".into());
            };
            if text.text != *value {
                return Err(format!("expected {value}, saw {}", text.text).into());
            }
            add(&text.text);
        }
    }
    Ok(hash)
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Selection,
    Edit,
    Reorder,
}

fn replay(out: &mut impl Write, reuse: bool, samples: u32) -> Result<()> {
    writeln!(out, "scenario,stage,sample,reuse,ns,total,rows,fingerprint")?;
    let library = if reuse {
        variant(LIBRARY)?
    } else {
        LIBRARY.to_owned()
    };
    for (name, scenario) in [
        ("selection", Scenario::Selection),
        ("edit", Scenario::Edit),
        ("reorder", Scenario::Reorder),
    ] {
        let (_dir, mut ws) = open(&library)?;
        let (_reference, mut fresh) = open(LIBRARY)?;
        let mut notes: Vec<_> = (0..PAGE).map(Note::new).collect();
        let mut selected = notes.first().ok_or("empty page")?.path.clone();
        for step in 0..=samples.checked_add(1).ok_or("too many samples")? {
            let mut click = None;
            if step > 0 {
                match scenario {
                    Scenario::Selection => {
                        let index = if step % 2 == 1 {
                            WINDOW - 1
                        } else {
                            0
                        };
                        selected = notes.get(index).ok_or("missing selection")?.path.clone();
                        click = Some(index);
                    },
                    Scenario::Edit => {
                        let version = if step % 2 == 1 {
                            "B"
                        } else {
                            "A"
                        };
                        for (index, note) in notes.iter_mut().enumerate().step_by(4) {
                            note.excerpt = format!("Observation {index} version {version}");
                        }
                    },
                    Scenario::Reorder => {
                        notes.get_mut(..WINDOW).ok_or("short page")?.rotate_left(1);
                    },
                }
            }
            let elapsed = deliver(&mut ws, &notes, click)?;
            deliver(&mut fresh, &notes, click)?;
            let hash = validate(
                &mut ws,
                &mut fresh,
                &notes,
                &selected,
                step == 0 || click.is_some(),
            )?;
            let (stage, sample) = if step == 0 {
                ("initial", 0)
            } else {
                ("update", step - 1)
            };
            writeln!(
                out,
                "{name},{stage},{sample},{reuse},{},{PAGE},{WINDOW},{hash:016x}",
                elapsed.as_nanos()
            )?;
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mut reuse = false;
    let mut samples = 30;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--reuse" => reuse = true,
            "--samples" => samples = args.next().ok_or("missing sample count")?.parse()?,
            _ => return Err("usage: third [--reuse] [--samples N]".into()),
        }
    }
    replay(&mut io::stdout().lock(), reuse, samples)
}

#[cfg(test)]
mod tests {
    use crate::{LIBRARY, Note, PAGE, Result, WINDOW, deliver, open, replay, validate, variant};

    #[test]
    fn moved_rows_reuse_frozen_trees_and_open_the_right_note() -> Result<()> {
        // Each path/selection pair should be built only once in this sequence.
        // Guard the shipped builder itself, independently of the cache lookup.
        let guarded = LIBRARY.replace(
            "row = function(i)",
            "row = function(i) local path = rows[i - offset].path \
             local key = path .. tostring(path == state.open) \
             assert(not built[key], 'rebuilt ' .. key) built[key] = true",
        );
        let checked = variant(&format!("local built = {{}} {guarded}"))?.replace(
            "return entry.tree",
            "assert(table.isfrozen(entry.tree) and table.isfrozen(entry.tree.msg)) \
             for _, child in ipairs(entry.tree) do assert(table.isfrozen(child)) end \
             return entry.tree",
        );
        let (_dir, mut ws) = open(&checked)?;
        let (_reference, mut fresh) = open(LIBRARY)?;
        let mut notes: Vec<_> = (0..PAGE).map(Note::new).collect();
        let initial = notes[0].path.clone();
        for (step, click) in [None, None, Some(0)].into_iter().enumerate() {
            if step == 1 {
                notes[..WINDOW].rotate_left(1);
            }
            let selected = if click.is_some() {
                &notes[0].path
            } else {
                &initial
            };
            deliver(&mut ws, &notes, click)?;
            deliver(&mut fresh, &notes, click)?;
            validate(&mut ws, &mut fresh, &notes, selected, step != 1)?;
        }
        Ok(())
    }

    fn hashes(reuse: bool) -> Result<Vec<String>> {
        let mut output = Vec::new();
        replay(&mut output, reuse, 2)?;
        let csv = String::from_utf8(output)?;
        let mut lines = csv.lines().skip(1);
        let mut hashes = Vec::new();
        for scenario in ["selection", "edit", "reorder"] {
            for (stage, sample) in [
                ("initial", "0"),
                ("update", "0"),
                ("update", "1"),
                ("update", "2"),
            ] {
                let fields: Vec<_> = lines
                    .next()
                    .ok_or("missing Library sample")?
                    .split(',')
                    .collect();
                assert_eq!(&fields[..3], &[scenario, stage, sample]);
                assert_eq!(fields[3], reuse.to_string());
                assert!(fields[4].parse::<u128>()? > 0);
                assert_eq!(fields[5].parse::<usize>()?, PAGE);
                assert_eq!(fields[6].parse::<usize>()?, WINDOW);
                let hash = fields[7].to_owned();
                if stage == "update" {
                    assert_ne!(hashes.last(), Some(&hash));
                }
                hashes.push(hash);
            }
        }
        assert!(lines.next().is_none());
        Ok(hashes)
    }

    #[test]
    fn commonplace_matches_fresh_on_every_update() -> Result<()> {
        assert_eq!(hashes(false)?, hashes(true)?);
        Ok(())
    }
}

#[cfg(test)]
#[path = "third/incremental.rs"]
mod incremental;
