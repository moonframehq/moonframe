//! Exercise the checked Luau tree, Rune's displayed colors and native hit paths.
use {
    crate::{
        Ui,
        tests::{folder, open},
    },
    moonframe_core::{Data, SHELL},
    rune::{Key, KeyEvent, Mods, Runtime},
    std::time::Instant,
};

const STEP: f64 = 1. / 120.;
const PAGE: &str = r##"
return mod {
    styles = {
        [".signal"] = { background = "#ff00ff", transition = "fade 300ms" },
        [".signal:on"] = { background = "#00ff00" },
    },
    init = function() return { page = "start" } end,
    update = function(state, msg)
        if type(msg) == "table" then msg = msg.msg end
        if string.find(msg, "-") then return state, {{ to="provider:test", msg=msg }} end
        state.page = msg
        return state
    end,
    view = function(state)
        local mode = "MODE"
        local page = state.page
        local ids = ({ start="abc", prepend="xabc", reorder="bcxa", remove="cxa" })[page]
        local changed = page ~= "start"
        local list = if mode == "mount" and changed then "other" else "rows"
        return ui.list { id=list, height=220, row_height=48, count=#ids, row=function(i)
            local id = string.sub(ids, i, i)
            local key = if mode == "explicit" then "k-" .. id else nil
            local target = "target/:%2F>" .. id
            if mode == "duplicate" then key = "same" end
            if mode == "rebind" then key = tostring(i) end
            if mode == "action" then key = id end
            if mode == "alias" then target = "same" end
            local semantic = if mode == "anonymous" or mode == "explicit" then nil
                else {action=if mode == "action" and changed then "view" else "open", id=target}
            local on = id == "x" or (id == "b" and page == "prepend") or id == "c"
            local phase = if on then "on" else "off"
            local avatar = ui.row { key="avatar", width=60, height=40,
                class="signal", state=phase, msg=`inspect-{id}-{i}`, ui.text(id) }
            local badge = ui.row { key="badge", width=60, height=40,
                class="signal", state=if on then "off" else "on" }
            return ui.row { key=key, semantic=semantic, msg=`open-{id}-{i}`,
                class="signal", state=phase,
                if changed then badge else avatar, if changed then avatar else badge,
                if mode == "focus" then ui.input { id="edit-" .. id, placeholder=id,
                    focus=id=="b", submit=`save-{id}-{i}`, width=120 } else nil,
            }
        end }
    end,
}
"##;

fn change(window: &mut Runtime<Ui>, page: &str) {
    window.update(|ui, _| ui.workspace_mut().send(SHELL, SHELL, Data::from(page)));
    window.frame(STEP);
}

fn sample(window: &Runtime<Ui>, id: &str) -> [u8; 2] {
    let ws = window.state.workspace();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let elements = window.elements();
    let text = elements
        .iter()
        .find(|el| !el.exiting && el.text.as_deref() == Some(id))
        .unwrap();
    let avatar = &elements[text.parent.unwrap()];
    let row = &elements[avatar.parent.unwrap()];
    [row, avatar].map(|el| (el.fill.premul_srgb(1.)[1] * 255.).round() as u8)
}

fn click(window: &mut Runtime<Ui>, x: f32, y: f32, expected: &str) {
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    window.frame(STEP);
    assert_eq!(window.state.workspace_mut().take_outbox(), vec![(
        "test".into(),
        SHELL.into(),
        Data::from(expected)
    )]);
}

#[test]
fn prepend_then_interrupt_with_same_length_reorder() {
    for mode in ["explicit", "semantic"] {
        let dir = folder(&PAGE.replace("MODE", mode));
        let mut window = open(dir.path());
        assert_eq!(sample(&window, "b"), [0; 2]);
        change(&mut window, "prepend");
        assert_eq!(sample(&window, "x"), [255; 2], "{mode}");
        assert_eq!(sample(&window, "c"), [255; 2]);
        for _ in 0..6 {
            window.frame(STEP);
        }
        let before = sample(&window, "b");
        assert!(
            before.iter().all(|g| (1..255).contains(g)),
            "{mode} {before:?}"
        );
        change(&mut window, "reorder");
        let after = sample(&window, "b");
        println!("{mode} interrupted {before:?} -> {after:?}");
        assert!(
            after
                .iter()
                .zip(before)
                .all(|(&g, old)| g.abs_diff(old) < 60 && g > 0)
        );
        assert_eq!(sample(&window, "c"), [255; 2]);
        assert_eq!(sample(&window, "a"), [0; 2]);
        // Once b has cleared the other moving rows its color is
        // still settling. Use the displayed hit path in that frame.
        for _ in 0..18 {
            window.frame(STEP);
        }
        assert!((1..255).contains(&sample(&window, "b")[0]));
        click(&mut window, 400., 24., "open-b-1");
        for _ in 0..120 {
            window.frame(STEP);
        }
        assert_eq!(sample(&window, "b"), [0; 2]);
        assert!(!window.frame(STEP));
        click(&mut window, 90., 24., "inspect-b-1");
    }
}

#[test]
fn ambiguous_retargeted_and_replaced_rows_land_cold() {
    for mode in [
        "duplicate",
        "alias",
        "anonymous",
        "rebind",
        "action",
        "mount",
    ] {
        let dir = folder(&PAGE.replace("MODE", mode));
        let mut window = open(dir.path());
        change(&mut window, "prepend");
        for _ in 0..6 {
            window.frame(STEP);
            assert_eq!(sample(&window, "x"), [255; 2], "{mode}");
            assert_eq!(sample(&window, "a"), [0; 2], "{mode}");
            assert_eq!(sample(&window, "b"), [255; 2], "{mode}");
        }
        click(&mut window, 400., 24., "open-x-1");
    }
}

#[test]
fn a_refill_without_a_view_run_cannot_recycle_anonymous_paint() {
    let dir = folder(&PAGE.replace("MODE", "anonymous"));
    let mut window = open(dir.path());
    assert_eq!(sample(&window, "a"), [0; 2]);
    window.update(|ui, _| {
        let mut ws = ui.workspace_mut();
        let before = ws.views_run();
        assert!(
            ws.set_list_window(SHELL, "rows", moonframe_core::ListWindow {
                start: 2,
                len: 1
            })
        );
        assert_eq!(ws.views_run(), before);
    });
    window.frame(STEP);
    assert_eq!(sample(&window, "c"), [255; 2]);
    click(&mut window, 400., 120., "open-c-3");
}

#[test]
fn a_returning_row_cannot_revive_a_recent_exit() {
    let dir = folder(&PAGE.replace("MODE", "semantic"));
    let mut window = open(dir.path());
    change(&mut window, "remove");
    change(&mut window, "prepend");
    assert_eq!(sample(&window, "b"), [255; 2]);
}

#[test]
fn focus_tracks_the_editing_row() {
    let dir = folder(&PAGE.replace("MODE", "focus"));
    let mut window = open(dir.path());
    for page in ["start", "prepend", "reorder", "remove"] {
        change(&mut window, page);
        let fields = window
            .elements()
            .into_iter()
            .filter(|el| el.focused)
            .map(|el| el.label.unwrap_or_default())
            .collect::<Vec<_>>();
        if page == "remove" {
            assert!(fields.is_empty(), "{fields:?}");
        } else {
            assert_eq!(fields, ["b"], "{page}");
            if page == "prepend" {
                assert!((1..255).contains(&sample(&window, "b")[0]));
            }
            if page == "reorder" {
                window.key(KeyEvent {
                    key: Key::Enter,
                    mods: Mods::default(),
                });
                window.frame(STEP);
                assert_eq!(window.state.workspace_mut().take_outbox(), vec![(
                    "test".into(),
                    SHELL.into(),
                    Data::from("save-b-1")
                )]);
            }
        }
    }
}

#[test]
#[ignore = "paired headless replay, run with --ignored --nocapture"]
fn replay() {
    let page = PAGE
        .replace("MODE", "semantic")
        .replace("count=#ids", "count=36")
        .replace(
            "local id = string.sub(ids, i, i)",
            "local id = if i <= #ids then string.sub(ids, i, i) else tostring(i)",
        );
    let dir = folder(&page);
    let mut window = open(dir.path());
    assert_eq!(sample(&window, "a"), [0; 2]);
    let mut samples = Vec::new();
    for round in 0..11 {
        let start = Instant::now();
        for _ in 0..20 {
            change(&mut window, "prepend");
            change(&mut window, "reorder");
        }
        if round > 0 {
            samples.push(start.elapsed().as_secs_f64() * 1000. / 40.);
        }
    }
    assert_eq!(
        window
            .state
            .workspace()
            .list(SHELL, "rows")
            .unwrap()
            .rows
            .len(),
        36
    );
    samples.sort_by(f64::total_cmp);
    println!("36 rows, ms/update {samples:?}");
}

#[test]
fn unnamed_draft_and_caret_follow_the_key_across_retarget_and_reorder() {
    let dir = folder(
        r##"
        return mod {
            styles = {
                [".paint"] = { background="#ff00ff", transition="fade 300ms" },
                [".paint:edit"] = { background="#00ff00" },
            },
            init = function() return { page="start" } end,
            update = function(state, msg)
                if type(msg) == "table" then
                    return state, {{to="provider:test", msg=msg.msg .. ":" .. msg.value}}
                end
                state.page = msg
                return state
            end,
            view = function(state)
                local ids = if state.page == "swap" then "ba" else "ab"
                local action = if state.page == "start" then "open" else "edit"
                return ui.list { id="drafts", row_height=48, count=2, height=120,
                    row=function(i)
                        local id = string.sub(ids, i, i)
                        return ui.row { key=id, class="paint", state=action, msg=id,
                            semantic={action=action, id="target~/:>" .. id},
                            ui.row {key="avatar", class="paint", state=action, ui.text(id)},
                            ui.input {placeholder="draft-" .. id, focus=id=="a",
                                submit=`{action}-{id}-{i}`},
                        }
                    end,
                }
            end,
        }
    "##,
    );
    let mut window = open(dir.path());
    let press = |window: &mut Runtime<Ui>, key| {
        window.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        window.frame(STEP);
    };
    let original_keys: Vec<_> = window.state.fields.borrow().keys().cloned().collect();
    press(&mut window, Key::Text("ac".into()));
    press(&mut window, Key::Left);
    for page in ["start", "edit", "swap"] {
        if page != "start" {
            change(&mut window, page);
            // Reset paint on retarget, but retain the field and its insertion point.
            assert_eq!(sample(&window, "a"), [255; 2]);
        }
        let fields = window.state.fields.borrow();
        let editing = fields.values().find(|field| field.edit.focused).unwrap();
        assert_eq!(editing.edit.text, "ac", "{page}");
        assert_eq!(editing.edit.focus, 1, "{page}");
        assert_eq!(fields.len(), original_keys.len(), "{page}");
        assert!(original_keys.iter().all(|key| fields.contains_key(key)));
        let elements = window.elements();
        let focused = elements.iter().find(|el| el.focused).unwrap();
        assert_eq!(focused.label.as_deref(), Some("draft-a"), "{page}");
    }
    press(&mut window, Key::Text("b".into()));
    press(&mut window, Key::Enter);
    assert_eq!(window.state.workspace_mut().take_outbox(), vec![(
        "test".into(),
        SHELL.into(),
        Data::from("edit-a-2:abc")
    )]);
}
