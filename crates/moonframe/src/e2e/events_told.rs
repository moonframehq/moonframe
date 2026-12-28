//! The provider `events` keeps what a mod did not hear, so the app tells it
//! when a mod it told is not there, and when a window closes.

use {
    super::folder,
    crate::{
        app::{Hub, Launch, main_windows},
        backends::Backends,
        hosted::Registry,
        open_main_window,
    },
    gpui_kit::TestAppContext,
    moonframe_core::{Data, Workspace},
    moonframe_packages::paths::Folders,
    moonframe_providers::{Handle, Native, Natives, native::Factory, to_json},
    serde_json::{Value, json},
    std::{
        sync::{Arc, Mutex},
        time::Duration,
    },
};

/// A shell that follows as it starts.
const SHELL: &str = r#"
return mod {
	init = function() return {}, { { to = "provider:events", msg = "follow" } } end,
	update = function(state) return state end,
	view = function(state) return shell(state, ui.text "events") end,
}
"#;

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

/// Answers who follows, and a mod that is not there, and notes all it hears.
struct Tells(Heard);

impl Native for Tells {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        host.publish(Data::map([("available", true.into())]));
        Ok(())
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        // The app says whose mod asks.
        let followed = message.get("msg") == Some(&Data::from("follow"));
        (self.0.lock().unwrap()).push((from.to_owned(), to_json(&message)));
        if followed {
            host.send(from, "event".into());
            host.send("turned-off", "event".into());
        }
    }
}

fn wait_for(cx: &mut TestAppContext, heard: &Heard, said: &(String, Value)) {
    for _ in 0..500 {
        cx.executor().advance_clock(Duration::from_millis(2));
        cx.run_until_parked();
        if heard.lock().unwrap().contains(said) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never heard {said:?}: {:?}", heard.lock().unwrap());
}

#[gpui_kit::test]
fn it_is_told_of_mods_that_are_gone_and_windows_that_close(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder(SHELL);
    let provider = dir.path().join("providers/events");
    std::fs::create_dir_all(&provider).unwrap();
    std::fs::write(
        provider.join("provider.toml"),
        "kind = 'native'\ninterval = 50\n",
    )
    .unwrap();
    let heard = Heard::default();
    let tells: Factory = {
        let heard = Arc::clone(&heard);
        Arc::new(move || Box::new(Tells(Arc::clone(&heard))))
    };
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
            Natives::from([("events".to_owned(), tells)]),
            Launch {
                view_diagnostics: None,
                entries: Default::default(),
                providers: Default::default(),
                folders,
                backends: Arc::new(Backends::for_app("e2e")),
                views: Registry::default(),
                chrome: workspace.chrome(),
                windows: Default::default(),
            },
            cx,
        );
        open_main_window(cx);
    });
    wait_for(
        cx,
        &heard,
        &(String::new(), json!({ "gone": "turned-off" })),
    );
    // The one that is there heard it: nothing is said of it.
    let gone = json!({ "gone": "shell" });
    assert!(heard.lock().unwrap().iter().all(|(_, said)| *said != gone));
    cx.update(|cx| {
        let app = main_windows(cx).pop().unwrap();
        let id = app.read(cx).main_window_id();
        let window = (cx.windows().into_iter())
            .find(|window| window.window_id() == id)
            .unwrap();
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    wait_for(cx, &heard, &(String::new(), json!({ "closed": true })));
}
