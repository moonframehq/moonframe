//! What a frame of the Plugins window costs with many plugins in its list,
//! half shipped with the app and half from repositories. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::plugins::frames -- --ignored --nocapture

use {super::*, crate::e2e::layers_frame_bench};

fn frames_of(plugins: usize, cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let user = tempfile::tempdir().unwrap();
    let mut shipped = Vec::new();
    let mut listed = Vec::new();
    for index in 0..plugins / 2 {
        let name = format!("shipped-{index}");
        package(&dir.path().join(&name), &name);
        shipped.push(format!("./{name}"));
        listed.push(serde_json::json!({
            "repository": format!("someone/listed-{index}"),
            "commit": "0123456789abcdef0123456789abcdef01234567",
            "apps": ["moonframe"],
            "title": format!("Listed {index}"),
            "description": "The time, beside the chat",
            "access": "Web requests to a clock",
        }));
    }
    let names = format!("plugins = {}", serde_json::json!(shipped));
    fs::write(dir.path().join("plugins.toml"), names).unwrap();
    let list = user.path().join("plugins.json");
    let text = serde_json::json!({ "plugins": listed }).to_string();
    fs::write(&list, text).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    launch(&folders, cx);
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    cx.update(|cx| {
        PluginsWindow::open(
            None,
            folders,
            Some(list),
            move |window, _| *then.borrow_mut() = window,
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let cx = &mut cx;
    // Reads on other threads end within this, for a list this long too; a
    // release build finds no row by its name to wait for.
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("{plugins} plugins: {}", layers_frame_bench::frames(cx));
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_list_of_plugins(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    frames_of(28, cx);
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_a_long_list_of_plugins(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    frames_of(200, cx);
}
