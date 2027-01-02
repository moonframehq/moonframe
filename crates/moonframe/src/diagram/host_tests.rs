//! Exports asked of the view as a mod asks, by its props, and what it hears.

use {
    crate::hosted::{Registry, Shown, Views},
    futures::{StreamExt as _, channel::mpsc},
    gpui_kit::{Context, IntoElement, Render, TestAppContext, Window, component, div, prelude::*},
    moonframe_core::Data,
};

const BOARD: &str = "shell/diagram-board#b";

struct Page {
    views: Views,
    props: Data,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self
            .views
            .show(BOARD, "b-plan", "diagram", &self.props, || None);
        let page = cx.entity();
        div()
            .size_full()
            .children(match shown {
                Shown::View(view) => Some(view),
                _ => None,
            })
            .on_children_prepainted(move |_, window, cx| {
                let page = page.clone();
                window.defer(cx, move |window, cx| {
                    page.update(cx, |page, cx| {
                        let asked = page.views.take_requests();
                        if page.views.apply(asked, window, cx) {
                            cx.notify();
                        }
                    });
                });
            })
    }
}

fn text(text: &str) -> Data {
    Data::String(text.to_owned())
}

fn props(source: &str, format: &str, to: Option<&str>, seq: i64) -> Data {
    let mut export = vec![("format", text(format)), ("seq", Data::Integer(seq))];
    export.extend(to.map(|to| ("to", text(to))));
    Data::map([("mermaid", text(source)), ("export", Data::map(export))])
}

#[gpui_kit::test]
async fn a_board_hears_of_the_file_picked_for_it_and_of_the_text(cx: &mut TestAppContext) {
    // The file is written on a thread of the test's own executor.
    cx.executor().allow_parking();
    cx.update(component::init);
    let dir = tempfile::tempdir().unwrap();
    let picked = dir.path().join("Plan.svg");
    let (sender, mut told) = mpsc::unbounded();
    let mut registry = Registry::default();
    super::register(&mut registry);
    let flow = "flowchart LR\n a[Cart] --> b[Till]";
    let (page, cx) = cx.add_window_view(|_, _| Page {
        views: Views::new(registry, 0, sender),
        props: props(flow, "mermaid", None, 1),
    });
    let mut asked = async |source: &str, format: &str, to: Option<&str>, seq: i64| {
        page.update(cx, |page, cx| {
            page.props = props(source, format, to, seq);
            cx.notify();
        });
        cx.run_until_parked();
        loop {
            let (owner, msg) = told.next().await.unwrap();
            assert_eq!(owner, BOARD);
            // The view tells its zoom too.
            let Some(answer) = msg.get("exported") else {
                continue;
            };
            assert_eq!(answer.get("seq"), Some(&Data::Integer(seq)));
            let said = |key: &str| Some(answer.get(key)?.as_str()?.to_owned());
            return (said("path"), said("text"), said("error"));
        }
    };

    let (path, mermaid, error) = asked(flow, "mermaid", None, 1).await;
    assert_eq!((path, error), (None, None));
    let mermaid = mermaid.unwrap();
    assert!(
        mermaid.contains("Cart") && mermaid.contains("-->"),
        "{mermaid}"
    );

    // Still asked for, it is told again as the diagram changes, once what it
    // was told is taken back.
    let other = "flowchart LR\n a[Basket] --> b[Till]";
    let (_, text, error) = asked(other, "mermaid", None, 1).await;
    assert!(text.is_none() && error.unwrap().contains("changed"));
    let (_, text, _) = asked(other, "mermaid", None, 1).await;
    assert!(text.unwrap().contains("Basket"));

    let to = picked.to_str();
    let (path, _, error) = asked(flow, "svg", to, 2).await;
    assert!(path.is_none() && error.unwrap().contains("just picked"));
    assert!(!picked.exists());

    moonframe_providers::grant_save(BOARD, &picked);
    let (path, _, error) = asked(flow, "svg", to, 3).await;
    assert_eq!((path.as_deref(), error), (to, None));
    assert!(std::fs::read_to_string(&picked).unwrap().contains(">Till<"));

    // Text that is no diagram: the file there was stays.
    moonframe_providers::grant_save(BOARD, &picked);
    let (path, _, error) = asked("nonsense", "svg", to, 4).await;
    assert!(path.is_none() && error.is_some());
    assert!(std::fs::read_to_string(&picked).unwrap().contains(">Till<"));
}
