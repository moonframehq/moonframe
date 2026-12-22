//! Real prebuilt Wasm desktop guest fixture running on the Rune host through
//! `Moonframe::desktop_capabilities` and `launch::setup` (`start_configured`),
//! with both desktop present and desktop absent.

use {
    crate::{
        Moonframe, Ui,
        launch::setup,
        poll,
        tests::{FRAME, folder, open, shows},
    },
    moonframe_providers::desktop::{
        ACTIONS_CAPABILITY, DesktopBinding, DesktopCapabilities, OBJECTS_CAPABILITY,
        moonframe_desktop::{
            AdmittedInput, BytesSource, CommandHandler, CommandSpec, Error, ObjectRef, Registry,
            Reporter,
        },
    },
    std::{
        fs,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const FIXTURE_WASM: &[u8] =
    include_bytes!("../../../moonframe-providers/tests/fixtures/desktop-guest/provider.wasm");

const VIEW_SHELL: &str = r#"
return mod {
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

fn open_rune(desktop: DesktopCapabilities) -> (tempfile::TempDir, rune::Runtime<Ui>) {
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
    let configured = Moonframe::new("rune-desktop-wasm").desktop_capabilities(desktop);
    assert!(configured.errors.is_empty(), "{:?}", configured.errors);
    let mut window = open(dir.path());
    window.poll = Some(poll);
    window.state.provider_options = Some(configured.provider_options);
    setup(&mut window.state, Arc::new(|| {}));
    (dir, window)
}

fn wait_for_text(window: &mut rune::Runtime<Ui>, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        window.frame(FRAME);
        if shows(window, text) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for `{text}` in Rune view"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn wait_for_prefix(window: &mut rune::Runtime<Ui>, prefix: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        window.frame(FRAME);
        if let Some(found) = window.elements().iter().find_map(|el| {
            el.text
                .as_deref()
                .and_then(|t| t.strip_prefix(prefix))
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        }) {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for prefix `{prefix}` in Rune view"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn prebuilt_desktop_wasm_guest_runs_on_rune_and_receives_events() {
    let registry = Registry::new();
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

    let (_dir, mut window) = open_rune(desktop);
    wait_for_text(&mut window, "label:Pacific.wav");
    wait_for_text(&mut window, "offer:player.play");
    let offer = wait_for_prefix(&mut window, "offer_id:");

    window
        .state
        .providers
        .as_mut()
        .unwrap()
        .send(
            "guest",
            "shell",
            moonframe_providers::from_json(&serde_json::json!({
                "cmd": "invoke",
                "request": "rune-req-1",
                "offer": offer,
            }))
            .unwrap(),
        )
        .unwrap();
    wait_for_text(&mut window, "state:accepted");
    let op = wait_for_prefix(&mut window, "op_id:");
    let reporter = rx.recv_timeout(Duration::from_secs(10)).unwrap();

    window
        .state
        .providers
        .as_mut()
        .unwrap()
        .send(
            "guest",
            "shell",
            moonframe_providers::from_json(&serde_json::json!({
                "cmd": "watch",
                "op": op,
                "after": "1",
            }))
            .unwrap(),
        )
        .unwrap();
    let sub = wait_for_prefix(&mut window, "sub_id:");
    assert!(sub.starts_with("sub-"), "{sub}");
    assert!(reporter.running());
    assert!(reporter.complete());
    wait_for_text(&mut window, "event:completed");
}

#[test]
fn prebuilt_desktop_wasm_guest_reports_unavailable_when_desktop_absent_on_rune() {
    let (_dir, mut window) = open_rune(DesktopCapabilities::unavailable());
    wait_for_text(&mut window, "code:unavailable");
}
