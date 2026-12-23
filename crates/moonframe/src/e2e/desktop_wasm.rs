//! Real prebuilt Wasm desktop guest fixture running on the GPUI host through
//! `Moonframe::desktop_capabilities` and `Hub::install`, with both desktop
//! present and desktop absent.

use {
    super::*,
    crate::{
        Moonframe,
        app::{main_windows, open_main_window},
    },
    moonframe_core::TextOf,
    moonframe_providers::desktop::{
        ACTIONS_CAPABILITY, DesktopBinding, DesktopCapabilities, OBJECTS_CAPABILITY,
        moonframe_desktop::{
            AdmittedInput, BytesSource, CommandHandler, CommandSpec, Error, ObjectRef,
            Registry as DesktopRegistry, Reporter,
        },
    },
    std::{
        fs,
        sync::mpsc,
        time::{Duration, Instant},
    },
};

const FIXTURE_WASM: &[u8] =
    include_bytes!("../../../moonframe-providers/tests/fixtures/desktop-guest/provider.wasm");

const VIEW_SHELL: &str = r#"
return mod {
    update = function(state, msg)
        if type(msg) == "table" and msg.cmd then
            return state, { { to = "provider:guest", msg = msg } }
        end
    end,
    view = function(_, app)
        local g = app.guest
        if not g then
            return ui.text "waiting"
        end
        local last = g.last or {}
        if last.op == "auto" then
            local desc = last.describe or {}
            local disc = last.discover or {}
            if desc.ok and disc.ok then
                local first = (disc.value and disc.value[1]) or {}
                return ui.column {
                    ui.text("label:" .. (desc.value.label or "")),
                    ui.text("offer:" .. (first.title_key or "")),
                    ui.text("offer_id:" .. (first.offer or "")),
                }
            end
            return ui.text("code:" .. (desc.code or "none"))
        end
        local evs = g.events or {}
        local last_ev = evs[#evs]
        local op_id = (last.value and last.value.op) or ""
        local sub_id = (last.value and last.value.subscription) or ""
        local state = (last.value and last.value.state) or (last.code or "none")
        local ev_state = (last_ev and last_ev.state) or "no-event"
        return ui.column {
            ui.text("op_id:" .. op_id),
            ui.text("sub_id:" .. sub_id),
            ui.text("state:" .. state),
            ui.text("event:" .. ev_state),
        }
    end,
}
"#;

struct Sink(mpsc::Sender<Reporter>);

impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut input.open()?, &mut bytes).map_err(|_| Error::Denied)?;
        assert_eq!(bytes, [4, 5, 6]);
        let _ = self.0.send(reporter);
        Ok(())
    }
}

fn setup_gpui(
    cx: &mut TestAppContext,
    desktop: DesktopCapabilities,
) -> (TempDir, Entity<MoonframeApp>) {
    cx.executor().allow_parking();
    let dir = folder(VIEW_SHELL);
    let provider = dir.path().join("providers/guest");
    fs::create_dir_all(&provider).unwrap();
    fs::write(provider.join("provider.wasm"), FIXTURE_WASM).unwrap();
    fs::write(
        provider.join("provider.toml"),
        format!(
            "kind = 'wasm'\ninterval = 60\ncapabilities = ['{OBJECTS_CAPABILITY}', '{ACTIONS_CAPABILITY}']\n[settings]\nauto = true\nobject = 'obj-fixture'\n"
        ),
    )
    .unwrap();
    let configured = Moonframe::new("gpui-desktop-wasm").desktop_capabilities(desktop);
    assert!(configured.errors.is_empty(), "{:?}", configured.errors);
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: None,
        profile: None,
        bundled: None,
    };
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        let workspace = Workspace::open(dir.path(), false);
        Hub::install(
            &workspace,
            Natives::new(),
            Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: configured.providers,
                folders,
                backends: Arc::new(Backends::for_app("e2e-desktop-wasm")),
                views: Registry::default(),
                chrome: workspace.chrome(),
                windows: Default::default(),
            },
            cx,
        );
        open_main_window(cx);
    });
    cx.run_until_parked();
    let app = cx.update(|cx| main_windows(cx).pop().unwrap());
    (dir, app)
}

fn wait_for_text(cx: &mut TestAppContext, app: &Entity<MoonframeApp>, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    let target = TextOf::Mod("shell".into());
    loop {
        // A burst can exhaust the hub's delivery budget between "running"
        // and "completed". Wall-clock sleep doesn't fire GPUI's test timers.
        cx.executor().advance_clock(Duration::from_millis(2));
        cx.run_until_parked();
        let text = app.read_with(cx, |app, _| {
            app.workspace.drawn_text(&target).unwrap_or_default()
        });
        if text.contains(needle) {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for `{needle}` in GPUI view; last text: `{text}`"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn extract_line<'a>(text: &'a str, prefix: &str) -> &'a str {
    text.lines()
        .find_map(|line| line.strip_prefix(prefix))
        .expect("missing prefixed line")
}

#[gpui_kit::test]
fn prebuilt_desktop_wasm_guest_runs_on_gpui_and_receives_events(cx: &mut TestAppContext) {
    let registry = DesktopRegistry::new();
    let (tx, rx) = mpsc::channel();
    let registration = Arc::new(
        registry
            .register("player", CommandSpec::play_wav(), Arc::new(Sink(tx)))
            .unwrap(),
    );
    let source = Arc::new(BytesSource::wav("Pacific.wav", vec![4, 5, 6]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let registration = registration.clone();
        let source = source.clone();
        let object = object.clone();
        move |caller| {
            if caller.provider != "guest" {
                return None;
            }
            let client = registry.client();
            let mut binding = DesktopBinding::new(client.clone());
            binding
                .bind_object("obj-fixture", &registry, object.clone(), source.clone())
                .ok()?;
            let grant = registry
                .offer(&client, &registration, object.clone(), source.clone())
                .ok()?;
            binding.keep_grant(grant);
            Some(binding)
        }
    });

    let (_dir, app) = setup_gpui(cx, desktop);
    let shown = wait_for_text(cx, &app, "label:Pacific.wav");
    assert!(shown.contains("offer:player.play"), "{shown}");
    let offer = extract_line(&shown, "offer_id:").to_owned();

    app.update(cx, |app, cx| {
        app.deliver(
            "shell",
            moonframe_providers::from_json(&serde_json::json!({
                "cmd": "invoke",
                "request": "gpui-req-1",
                "offer": offer,
            }))
            .unwrap(),
            cx,
        );
    });
    let invoked = wait_for_text(cx, &app, "state:accepted");
    let op = extract_line(&invoked, "op_id:").to_owned();
    let reporter = rx.recv_timeout(Duration::from_secs(10)).unwrap();

    app.update(cx, |app, cx| {
        app.deliver(
            "shell",
            moonframe_providers::from_json(&serde_json::json!({
                "cmd": "watch",
                "op": op,
                "after": "1",
            }))
            .unwrap(),
            cx,
        );
    });
    wait_for_text(cx, &app, "sub_id:sub-");
    assert!(reporter.running());
    assert!(reporter.complete());
    wait_for_text(cx, &app, "event:completed");
    cx.quit();
}

#[gpui_kit::test]
fn prebuilt_desktop_wasm_guest_reports_unavailable_when_desktop_absent_on_gpui(
    cx: &mut TestAppContext,
) {
    let (_dir, app) = setup_gpui(cx, DesktopCapabilities::unavailable());
    wait_for_text(cx, &app, "code:unavailable");
    cx.quit();
}
