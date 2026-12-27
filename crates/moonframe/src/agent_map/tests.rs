use {
    gpui_kit::{AppContext as _, TestAppContext},
    moonframe_agent_map::{
        Agent, Board,
        view::{AgentMapView, MapEvent},
    },
    std::{cell::Cell, rc::Rc, sync::Arc},
};

fn board(count: usize) -> Arc<Board> {
    let agents = (0..count).map(|n| Agent {
        id: n.to_string(),
        runs: vec![(0, 50)],
        ..Agent::default()
    });
    Arc::new(Board {
        end: 100,
        agents: agents.collect(),
        parents: vec![None; count],
        children: vec![Vec::new(); count],
        ..Board::default()
    })
}

#[gpui_kit::test]
fn a_board_that_waits_gives_way_to_a_newer_one(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let view = cx.new(AgentMapView::new);
    let shown = Rc::new(Cell::new(0));
    let _events = cx.update(|cx| {
        let shown = Rc::clone(&shown);
        cx.subscribe(&view, move |_, event, _| {
            if let MapEvent::Now(now) = event {
                shown.set(now.board.agents.len());
            }
        })
    });
    let give = |cx: &mut TestAppContext, count| {
        view.update(cx, |view, cx| view.set_board(board(count), cx));
        cx.run_until_parked();
    };
    let play = |cx: &mut TestAppContext, on| {
        view.update(cx, |view, cx| {
            view.play(on, cx);
            view.set_selected(Some(on.to_string()), cx);
        });
        cx.run_until_parked();
    };
    give(cx, 100);
    play(cx, true);
    give(cx, 101);
    assert_eq!(shown.get(), 100, "it waits");
    play(cx, false);
    assert_eq!(shown.get(), 101, "until it stops");
    play(cx, true);
    give(cx, 102);
    give(cx, 150);
    play(cx, false);
    assert_eq!(shown.get(), 150, "the newest stays");
}
