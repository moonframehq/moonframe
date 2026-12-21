use {
    super::{INPUT, OUTPUT, serve},
    serde_json::{Value, json},
    std::{
        fs,
        io::{self, Write},
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    },
};

const PANEL: &str = r#"
    return ui.panel {
        title = "Sample",
        ui.column {
            class = "card",
            ui.text { s.value, class = "result" },
            ui.input {
                id = "entry", change = "private-edit", value = s.value,
                focus = true, placeholder = "Type here", disabled = s.locked,
            },
            ui.divider(),
            ui.row {
                ui.button { "Hold", class = "primary", msg = "private-hold", disabled = s.locked },
                ui.button { "Reset", msg = "private-reset", disabled = not s.locked },
                not s.locked and ui.button { "Extra", msg = "private-extra" },
            },
        },
    }
"#;

struct Fixture(PathBuf);

impl Fixture {
    fn new(view: &str) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().canonicalize()?.join(format!(
            "meridian-ui-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path)?;
        let fixture = Self(path);
        let source = r#"
            return mod {
                init = function() return { value = "", locked = false } end,
                update = function(s, msg)
                    if type(msg) == "table" and msg.msg == "private-edit" then
                        s.value = msg.value
                    elseif msg == "private-hold" then
                        s.locked = true
                    elseif msg == "private-reset" then
                        s.value = ""
                        s.locked = false
                    else
                        error("unexpected dispatch")
                    end
                end,
                view = function(s)
                    VIEW_BODY
                end,
            }
        "#;
        fs::write(
            fixture.0.join("main.luau"),
            source.replace("VIEW_BODY", view),
        )?;
        Ok(fixture)
    }

    fn run(&self, input: &[u8]) -> io::Result<Vec<Value>> {
        let mut out = Replies::default();
        serve(&self.0, input, &mut out)?;
        assert!(out.pending.is_empty());
        Ok(out.frames)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Replies {
    pending: Vec<u8>,
    frames: Vec<Value>,
}

impl Write for Replies {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        assert!(self.pending.len() <= OUTPUT);
        let Some(line) = self.pending.strip_suffix(b"\n") else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        assert!(!line.contains(&b'\n'));
        self.frames.push(serde_json::from_slice(line)?);
        self.pending.clear();
        Ok(())
    }
}

fn rejected(frame: &Value, previous: &Value) {
    assert!(frame["error"].as_str().is_some_and(|s| !s.is_empty()));
    let mut clean = frame.clone();
    clean["error"] = json!("");
    assert_eq!(&clean, previous);
}

#[test]
fn rendered_routes_are_private_and_replaced_on_each_revision() -> io::Result<()> {
    let app = Fixture::new(PANEL)?;
    let edit = r#"{"revision":0,"event":"change","target":"input:entry","value":"a:\"\\é"}"#;
    let hold = r#"{"revision":1,"event":"click","target":"button/0/3/0"}"#;
    let requests = [
        edit,
        edit,
        hold,
        r#"{"revision":2,"event":"change","target":"input:entry","value":"new"}"#,
        r#"{"revision":2,"event":"click","target":"button/0/3/0"}"#,
        r#"{"revision":2,"event":"click","target":"button/0/3/2"}"#,
        r#"{"revision":2,"event":"click","target":"button/0/3/1"}"#,
    ];
    let frames = app.run(format!("{}\n", requests.join("\n")).as_bytes())?;
    assert_eq!(frames.len(), requests.len() + 1);
    let initial = &frames[0];
    assert_eq!(initial["title"], "Sample");
    assert_eq!(initial["revision"], 0);
    assert_eq!(initial["error"], "");
    assert!(!initial.to_string().contains("private-"));
    let column = &initial["children"][0];
    assert_eq!(column["kind"], "column");
    assert_eq!(column["style"], "card");
    let nodes = &column["children"];
    assert_eq!(nodes[0], json!({"kind":"text","style":"result","text":""}));
    assert_eq!(
        nodes[1],
        json!({
            "kind":"input","style":"","value":"","placeholder":"Type here",
            "disabled":false,"focus":true,"target":"input:entry",
        })
    );
    assert_eq!(nodes[2], json!({"kind":"divider","style":""}));
    assert_eq!(nodes[3]["kind"], "row");
    assert_eq!(
        nodes[3]["children"][0],
        json!({
            "kind":"button","style":"primary","label":"Hold",
            "disabled":false,"target":"button/0/3/0",
        })
    );
    assert_eq!(frames[1]["revision"], 1);
    let changed = &frames[1]["children"][0]["children"];
    assert_eq!(changed[0]["text"], "a:\"\\é");
    assert_eq!(changed[1]["value"], changed[0]["text"]);
    rejected(&frames[2], &frames[1]);
    assert_eq!(frames[3]["revision"], 2);
    assert_eq!(frames[3]["children"][0]["children"][1]["disabled"], true);
    for frame in &frames[4..7] {
        rejected(frame, &frames[3]);
    }
    assert_eq!(frames[7]["revision"], 3);
    assert_eq!(frames[7]["children"], initial["children"]);
    assert_eq!(frames[7]["error"], "");
    assert_eq!(app.run(b"")?[0], *initial);
    Ok(())
}

#[test]
fn strict_flat_requests_and_utf8_byte_limit() -> io::Result<()> {
    let app = Fixture::new(PANEL)?;
    let mut input = Vec::new();
    for bad in [
        r#"{"revision":1,"revi\u0073ion":0,"event":"click","target":"button/0/3/0"}"#,
        r#"{"revision":0,"event":"click","target":"button/0/3/0","value":null}"#,
        r#"{"revision":0,"event":"click","target":"button/0/3/0","msg":"private-reset"}"#,
        r#"{"revision":0.0,"event":"click","target":"button/0/3/0"}"#,
        r#"{"revision":0,"event":"click","target":"private-hold"}"#,
        r#"{"revision":0,"event":"click","target":"button/0/3/1"}"#,
        r#"{"revision":0,"event":"click","target":"input:entry"}"#,
        r#"{"revision":0,"event":"change","target":"button/0/3/0","value":"x"}"#,
        r#"{"revision":0,"event":"change","target":"input:entry","value":false}"#,
        r#"{"revision":0,"event":"change","target":"input:entry"}"#,
        r#"{"revision":0,"event":"change","target":"input:entry","value":"a\nb"}"#,
        r#"{"revision":0,"event":"change","target":"input:entry","value":"\u0000"}"#,
        r#"{"revision":0,"event":"change","target":"input:entry","value":"\u2028"}"#,
        r#"{"revision":0,"event":"change","target":"input:entry","value":"a","value":"b"}"#,
        "{}{}",
        "[]",
        "",
    ] {
        writeln!(input, "{bad}")?;
    }
    input.extend_from_slice(b"\xff\n");
    let limit = "é".repeat(128);
    for value in [format!("{limit}x"), limit.clone()] {
        let request = json!({"revision":0,"event":"change","target":"input:entry","value":value});
        writeln!(input, "{request}")?;
    }
    let frames = app.run(&input)?;
    let lines = input.split_inclusive(|b| *b == b'\n').count();
    assert_eq!(frames.len(), lines + 1);
    let end = frames.len() - 1;
    for frame in &frames[1..end] {
        rejected(frame, &frames[0]);
    }
    assert_eq!(frames[end]["revision"], 1);
    assert_eq!(frames[end]["children"][0]["children"][1]["value"], limit);
    Ok(())
}

#[test]
fn drain_overlong_frames_and_reject_unterminated_eof() -> io::Result<()> {
    let click = b"{\"revision\":0,\"event\":\"click\",\"target\":\"button/0/3/0\"}\n";
    let mut input = vec![b' '; INPUT * 3];
    input.extend_from_slice(click);
    input.resize(input.len() + INPUT - click.len(), b' ');
    input.extend_from_slice(click);
    input.extend_from_slice(br#"{"revision":1,"event":"click","target":"button/0/3/1"}"#);
    let frames = Fixture::new(PANEL)?.run(&input)?;
    let [initial, rejected_long, accepted, partial] = frames.as_slice() else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    rejected(rejected_long, initial);
    assert_eq!(accepted["revision"], 1);
    rejected(partial, accepted);
    Ok(())
}

#[test]
fn reject_unsupported_scenes_before_publishing() -> io::Result<()> {
    for child in [
        "ui.spacer()",
        "ui.panel { title = 'Nested' }",
        "ui.text { 'X', class = 'unknown' }",
        "ui.text { 'X', class = 'card muted' }",
        "ui.button { 'X', msg = {} }",
        "ui.button { 'X', msg = 'x', to = 'other' }",
        "ui.button { 'X', window = 'other' }",
        "ui.input { value = '', change = 'edit' }",
        "ui.input { id = 'x', change = 'edit' }",
        "ui.input { id = 'x', value = '', change = {}, focus = true }",
        "ui.input { id = 'x', value = '', change = 'edit', secret = true }",
        "ui.input { id = 'x', value = '', change = 'edit', multiline = true }",
        "ui.input { id = 'x', value = '', change = 'a' },
         ui.input { id = 'x', value = '', change = 'b', disabled = true }",
    ] {
        let app = Fixture::new(&format!("return ui.panel {{ title = 'Test', {child} }}"))?;
        assert_eq!(
            app.run(b"").err().map(|e| e.kind()),
            Some(io::ErrorKind::InvalidData)
        );
    }
    Ok(())
}

#[test]
fn depth_count_and_encoded_size_limits() -> io::Result<()> {
    for (levels, count, size, valid) in [
        (7, 1, 1, true),
        (8, 1, 1, false),
        (1, 127, 1, true),
        (1, 128, 1, false),
        (0, 8, 4096, false),
    ] {
        let view = format!(
            r#"
            local panel = {{ title = "Bounds" }}
            local parent = panel
            for i = 1, {levels} do
                local child = ui.column {{}}
                table.insert(parent, child)
                parent = child
            end
            for i = 1, {count} do
                table.insert(parent, ui.text(string.rep('"', {size})))
            end
            return ui.panel(panel)
        "#
        );
        assert_eq!(Fixture::new(&view)?.run(b"").is_ok(), valid);
    }
    Ok(())
}

#[test]
fn failed_projection_retires_routes_without_publishing_mutated_state() -> io::Result<()> {
    let app = Fixture::new(&format!(
        "if s.locked and s.value == '' then return ui.panel {{ title = 'Bad', ui.spacer() }} end\n{PANEL}"
    ))?;
    let input = br#"{"revision":0,"event":"click","target":"button/0/3/0"}
{"revision":0,"event":"change","target":"input:entry","value":"x"}
"#;
    let frames = app.run(input)?;
    rejected(&frames[1], &frames[0]);
    rejected(&frames[2], &frames[0]);
    Ok(())
}
