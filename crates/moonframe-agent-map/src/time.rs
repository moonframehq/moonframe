//! How sessions stood at a moment of the board.

use crate::board::{Agent, Board, OPEN};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stand {
    /// It had started.
    pub seen: bool,
    pub working: bool,
    /// For how many seconds it had been at work, or idle.
    pub since: i64,
}

pub fn stand(agent: &Agent, at: i64) -> Stand {
    let after = agent.runs.partition_point(|(start, _)| *start <= at);
    let Some((start, end)) = after.checked_sub(1).map(|last| agent.runs[last]) else {
        return Stand::default();
    };
    let working = end == OPEN || end > at;
    Stand {
        seen: true,
        working,
        since: at
            - if working {
                start
            } else {
                end
            },
    }
}

/// How many seconds `agent` worked between `from` and `to`.
pub fn worked(agent: &Agent, from: i64, to: i64) -> i64 {
    let runs = agent.runs.iter().take_while(|(start, _)| *start < to);
    runs.map(|&(start, end)| {
        let end = if end == OPEN {
            to
        } else {
            end.min(to)
        };
        (end - start.max(from)).max(0)
    })
    .sum()
}

/// Whether it did anything from `from` on.
pub fn recent(agent: &Agent, from: i64) -> bool {
    agent
        .runs
        .last()
        .is_some_and(|(_, end)| *end == OPEN || *end >= from)
}

/// A moment, in milliseconds since 1970, as the user's clock says it.
pub fn clock(at: i64) -> String {
    use chrono::{Local, TimeZone as _};
    let when = Local.timestamp_millis_opt(at).single();
    when.map_or_else(String::new, |when| when.format("%a %-I:%M %p").to_string())
}

/// For each of `bars` equal parts of `from` to the board's end, how many
/// sessions of each color worked at once, on average. `color` names a
/// session's, under `colors`, or none to leave it out.
pub fn bars(
    board: &Board,
    from: i64,
    bars: usize,
    colors: usize,
    color: impl Fn(usize) -> Option<usize>,
) -> Vec<Vec<f32>> {
    let mut out = vec![vec![0.0; colors]; bars];
    let step = (board.end - from) as f64 / bars.max(1) as f64;
    if step <= 0.0 {
        return out;
    }
    for (at, agent) in board.agents.iter().enumerate() {
        let Some(color) = color(at).filter(|color| *color < colors) else {
            continue;
        };
        for &(start, end) in &agent.runs {
            let start = (start.max(from) - from) as f64;
            let end = if end == OPEN {
                board.end
            } else {
                end
            };
            let end = (end.min(board.end) - from) as f64;
            let mut bar = (start / step) as usize;
            while bar < bars && (bar as f64) * step < end {
                let left = start.max(bar as f64 * step);
                let right = end.min((bar + 1) as f64 * step);
                out[bar][color] += ((right - left).max(0.0) / step) as f32;
                bar += 1;
            }
        }
    }
    out
}

/// How long playing takes at its usual speed, however many days it shows.
pub(crate) const PLAY: f64 = 60.0;

/// How far of `span` the playhead goes in `seconds`, at `speed` times the
/// usual.
pub fn played(span: i64, seconds: f64, speed: f64) -> i64 {
    (span as f64 * seconds * speed / PLAY) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(runs: &[(i64, i64)]) -> Agent {
        Agent {
            runs: runs.to_vec(),
            ..Agent::default()
        }
    }

    #[test]
    fn a_session_is_unseen_then_works_then_idles() {
        let agent = agent(&[(10, 20), (50, OPEN)]);
        assert!(!stand(&agent, 9).seen);
        let at = |at| {
            let stand = stand(&agent, at);
            (stand.working, stand.since)
        };
        assert_eq!(at(10), (true, 0));
        assert_eq!(at(25), (false, 5));
        assert_eq!(at(70), (true, 20));
        assert_eq!(worked(&agent, 15, 60), 15);
        assert!(recent(&agent, 1000));
    }

    #[test]
    fn bars_share_a_run_between_them() {
        let board = Board {
            end: 100,
            agents: vec![agent(&[(5, 15), (90, OPEN)]), agent(&[(0, 100)])],
            ..Board::default()
        };
        let bars = bars(&board, 0, 10, 2, Some);
        assert_eq!(bars[0], [0.5, 1.0]);
        assert_eq!(bars[1], [0.5, 1.0]);
        assert_eq!(bars[2], [0.0, 1.0]);
        assert_eq!(bars[9], [1.0, 1.0]);
    }

    #[test]
    fn a_minute_plays_all_of_it_and_speed_divides_that() {
        assert_eq!(played(172_800_000, 60.0, 1.0), 172_800_000);
        assert_eq!(played(172_800_000, 6.0, 10.0), 172_800_000);
        assert_eq!(played(60_000, 1.0, 2.0), 2000);
    }
}
