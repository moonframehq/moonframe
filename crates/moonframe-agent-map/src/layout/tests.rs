use {super::*, crate::board::Agent};

/// `groups` projects of `each` sessions, every eighth starting the next seven.
pub(crate) fn many(groups: usize, each: usize) -> Board {
    let mut board = Board {
        end: 7 * 86_400,
        ..Board::default()
    };
    for group in 0..groups {
        for at in 0..each {
            let n = board.agents.len();
            let start = (n as i64 * 7919) % (board.end - 9000);
            let lead = (at % 8 != 0).then(|| n - at % 8);
            board.parents.push(lead);
            board.children.push(Vec::new());
            if let Some(lead) = lead {
                board.children[lead].push(n);
            }
            board.agents.push(Agent {
                id: format!("{group}-{at}"),
                title: format!("Session {n}"),
                project: format!("Project {group}"),
                app: ["Claude Code", "Codex"][n % 2].to_owned(),
                runs: (0..8)
                    .map(|run| {
                        let start = start + run * 1100;
                        (start, start + 60 + (n as i64 * 31) % 900)
                    })
                    .collect(),
                ..Agent::default()
            });
        }
    }
    board
}

/// How far the worst two are into each other.
fn overlap(discs: &[Spot]) -> f32 {
    let mut worst = 0.0_f32;
    for (at, a) in discs.iter().enumerate() {
        for b in &discs[at + 1..] {
            worst = worst.max(a.r + b.r - (a.x - b.x).hypot(a.y - b.y));
        }
    }
    worst
}

#[test]
fn bubbles_stay_apart_and_in_their_circle() {
    let board = many(6, 120);
    let layout = lay_out(&board, Group::Project, 0, 1.5, &Before::default());
    let spots: Vec<Spot> = layout
        .spots
        .iter()
        .map(|spot| spot.expect("placed"))
        .collect();
    assert!(overlap(&spots) < 0.5, "{}", overlap(&spots));
    let circles: Vec<Spot> = layout.circles.iter().map(|circle| circle.spot).collect();
    assert!(overlap(&circles) < 0.5, "{}", overlap(&circles));
    for circle in &layout.circles {
        for &member in &circle.members {
            let (spot, around) = (spots[member], circle.spot);
            let far = (spot.x - around.x).hypot(spot.y - around.y) + spot.r;
            assert!(far <= around.r + 0.5);
        }
    }
}

#[test]
fn the_same_board_is_laid_out_the_same() {
    let board = many(3, 40);
    let once = lay_out(&board, Group::Project, 0, 1.5, &Before::default());
    let again = lay_out(&board, Group::Project, 0, 1.5, &Before::default());
    assert_eq!(once, again);
}

#[test]
fn a_new_session_moves_the_others_little() {
    let mut board = many(3, 40);
    let was = lay_out(&board, Group::Project, 0, 1.5, &Before::default());
    let before = was.before(&board);
    board.agents.push(Agent {
        id: "new".to_owned(),
        project: "Project 1".to_owned(),
        runs: vec![(board.end - 60, crate::board::OPEN)],
        ..Agent::default()
    });
    board.parents.push(Some(40));
    board.children[40].push(120);
    board.children.push(Vec::new());
    let now = lay_out(&board, Group::Project, 0, 1.5, &before);
    let moved = was.spots.iter().zip(&now.spots).filter_map(|(was, now)| {
        let (was, now) = ((*was)?, (*now)?);
        Some((was.x - now.x).hypot(was.y - now.y))
    });
    let mut moved: Vec<f32> = moved.collect();
    moved.sort_by(f32::total_cmp);
    assert!(moved[moved.len() / 2] < 25.0, "{moved:?}");
}

#[test]
fn the_days_asked_leave_out_what_ended_before() {
    let mut board = many(1, 10);
    board.agents[3].runs = vec![(0, 60)];
    let layout = lay_out(&board, Group::App, 3600, 1.0, &Before::default());
    assert!(layout.spots[3].is_none());
    assert_eq!(layout.circles.len(), 2);
}

#[test]
fn nothing_is_a_layout_too() {
    let layout = lay_out(
        &Board::default(),
        Group::Project,
        0,
        1.0,
        &Before::default(),
    );
    assert!(layout.circles.is_empty() && layout.bounds().is_none());
}

/// cargo test --release -p moonframe-agent-map layout_cost -- --ignored --nocapture
#[test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn layout_cost() {
    for (groups, each) in [(8, 106), (8, 625), (16, 1250)] {
        let board = many(groups, each);
        let start = std::time::Instant::now();
        let layout = lay_out(&board, Group::Project, 0, 1.5, &Before::default());
        let fresh = start.elapsed();
        let before = layout.before(&board);
        let start = std::time::Instant::now();
        lay_out(&board, Group::Project, 0, 1.5, &before);
        println!(
            "{:>6} sessions: new {fresh:>9.2?}, again {:>9.2?}",
            groups * each,
            start.elapsed()
        );
    }
}

#[test]
fn another_board_keeps_each_where_it_was_drawn() {
    let old = many(2, 4);
    let layout = lay_out(&old, Group::Project, 0, 1.5, &Before::default());
    let drawn: HashMap<String, (f32, f32)> = (old.agents.iter().enumerate())
        .map(|(at, agent)| (agent.id.clone(), (at as f32, 0.0)))
        .collect();
    // The first two are gone, and there is a new one before the others.
    let mut new = many(2, 4);
    new.agents.drain(..2);
    new.agents.insert(0, Agent {
        id: "new".to_owned(),
        ..Agent::default()
    });
    let moved = layout.moved(&old, &new, &drawn);
    assert!(moved.spots[0].is_none());
    for (agent, spot) in new.agents.iter().zip(&moved.spots).skip(1) {
        assert_eq!(spot.map(|spot| (spot.x, spot.y)), Some(drawn[&agent.id]));
    }
    for circle in &moved.circles {
        for &member in &circle.members {
            assert_eq!(new.agents[member].project, circle.key);
        }
    }
}
