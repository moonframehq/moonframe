//! What a frame of the Linux menu bar costs, closed and with a menu and its
//! submenu open, drawn headlessly frame after frame: `just bench-menu`.
use {
    crate::linux_menu::{Bar, OpenMenu, OwnedMenu, OwnedMenuItem},
    anyhow::{Context as _, Result},
    moonframe::{
        Data,
        gpui_kit::{self as kit, AppContext as _, HeadlessAppContext, NoAction, px, size},
    },
    std::{
        sync::Arc,
        time::{Duration, Instant},
    },
};

const WARM: usize = 200;
const SAMPLES: usize = 3000;

fn menu(name: &str, child: Option<OwnedMenu>) -> OwnedMenu {
    let mut items: Vec<_> = (0..14)
        .map(|index| {
            if index % 5 == 4 {
                return OwnedMenuItem::Separator;
            }
            OwnedMenuItem::Action {
                name: format!("Command {index}"),
                action: Box::new(NoAction),
                checked: index == 1,
                disabled: index % 3 == 2,
                os_action: None,
            }
        })
        .collect();
    items.extend(child.map(OwnedMenuItem::Submenu));
    OwnedMenu {
        name: name.to_owned().into(),
        disabled: false,
        items,
    }
}

// The Mac's platform is made only on the main thread, which no test runs on.
#[cfg(target_os = "macos")]
fn text_system() -> Arc<dyn kit::PlatformTextSystem> {
    Arc::new(gpui_apple_capture::AppleTextSystem::new())
}

#[cfg(not(target_os = "macos"))]
fn text_system() -> Arc<dyn kit::PlatformTextSystem> {
    kit::platform::current_platform(true).text_system()
}

#[test]
#[ignore = "a timing, run by `just bench-menu`"]
fn menu_bar_frames() -> Result<()> {
    let mut cx = HeadlessAppContext::with_platform(
        text_system(),
        Arc::new(()),
        kit::platform::current_headless_renderer,
    );
    cx.update(kit::init);
    let mut view = None;
    let handle = cx.open_window(size(px(1000.), px(700.)), |window, cx| {
        let bar = cx.new(|cx| Bar::new(&Data::Nil, window, cx));
        view = Some(bar.clone());
        bar
    })?;
    let view = view.context("Missing menu bar")?;
    for opened in [false, true] {
        cx.update(|cx| {
            view.update(cx, |bar, cx| {
                bar.headings = ["File", "Edit", "View", "Mailbox", "Message", "Help"]
                    .map(Into::into)
                    .to_vec();
                bar.open = opened.then(|| {
                    let root = menu("File", Some(menu("More", None)));
                    let last = root.items.len() - 1;
                    let mut open = OpenMenu::new(0, root, None);
                    open.select(0, last, true);
                    open
                });
                cx.notify();
            });
        });
        let mut times: Vec<Duration> = Vec::with_capacity(SAMPLES);
        for frame in 0..WARM + SAMPLES {
            let start = Instant::now();
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
            if frame >= WARM {
                times.push(start.elapsed());
            }
        }
        times.sort_unstable();
        let us = |time: Duration| time.as_secs_f64() * 1e6;
        println!(
            "{:<6} median {:.1} us, p95 {:.1} us",
            if opened { "open" } else { "closed" },
            us(times[SAMPLES / 2]),
            us(times[SAMPLES * 95 / 100])
        );
    }
    Ok(())
}
