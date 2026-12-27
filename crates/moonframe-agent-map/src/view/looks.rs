//! How bright and large each session is drawn, which follows how it stands a
//! moment later: what would switch from one frame to the next fades instead.
//! It moves with the time that passed, never by the frame, and says when it
//! has come to rest, so a still map draws nothing.

use {
    crate::{
        board::{Board, OPEN},
        time,
    },
    std::collections::HashMap,
};

/// About how many seconds it takes to come up, and to go: work shorter than a
/// frame or two while it plays fast is still seen, and leaves softly.
const RISE: f32 = 0.09;
const FALL: f32 = 0.32;
/// A name waits longer: one that would be gone at once is never read.
const NAME: f32 = 0.22;
/// The longest step, so that a frame that came late does not jump.
const LONGEST: f32 = 1.0 / 30.0;
/// This close is there.
const THERE: f32 = 0.004;
/// How bright a session is that stopped just now, and one long ago.
const FRESH: f32 = 0.62;
const OLD: f32 = 0.26;
/// How many seconds of the board it takes from one to the other, mostly.
const FADES: f32 = 3.0 * 3600.0;

/// Each from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    /// How far it has come up since it started.
    pub(super) seen: f32,
    /// How much it is at work.
    pub(super) glow: f32,
    /// How bright it is when it is not.
    pub(super) light: f32,
    pub(super) name: f32,
}

#[derive(Clone, Default)]
pub(super) struct Looks {
    all: Vec<Look>,
    /// The playhead's moment they last followed.
    at: i64,
    /// Those to be named, as the last frame found room.
    named: Vec<bool>,
    moving: bool,
    /// The next step is no movement: another board came first.
    fresh: bool,
}

impl Looks {
    pub(super) fn of(&self, agent: usize) -> Look {
        self.all.get(agent).copied().unwrap_or_default()
    }

    /// Whether another frame would draw them otherwise.
    pub(super) fn moving(&self) -> bool {
        self.moving
    }

    /// Takes those of `before` that `board` still has, by their ids.
    pub(super) fn carry(&mut self, before: &Board, board: &Board) {
        let index: HashMap<&str, usize> = before
            .agents
            .iter()
            .enumerate()
            .map(|(at, agent)| (agent.id.as_str(), at))
            .collect();
        self.fresh = before.agents.is_empty();
        let old = |id: &str| index.get(id).copied();
        self.all = board
            .agents
            .iter()
            .map(|agent| old(&agent.id).map_or_else(Look::default, |at| self.of(at)))
            .collect();
        self.named = board
            .agents
            .iter()
            .map(|agent| old(&agent.id).is_some_and(|at| self.named.get(at) == Some(&true)))
            .collect();
        // Seconds from another start.
        self.at += (before.from - board.from) / 1000;
    }

    /// Follows `board` as it stands at `at`, `seconds` after the last time.
    /// While it `plays`, what worked at any time since then counts. With
    /// `still` nothing moves: all is at once as it will be.
    pub(super) fn follow(
        &mut self,
        board: &Board,
        at: i64,
        plays: bool,
        seconds: f32,
        still: bool,
    ) {
        let still = still || std::mem::take(&mut self.fresh);
        let since = if plays {
            self.at.min(at)
        } else {
            at
        };
        self.at = at;
        self.all.resize(board.agents.len(), Look::default());
        self.named.resize(board.agents.len(), false);
        let seconds = seconds.clamp(0.0, LONGEST);
        let mut moving = false;
        let mut to = |now: &mut f32, goal: f32, rise: f32| {
            let slow = if goal > *now {
                rise
            } else {
                FALL
            };
            let next = *now + (goal - *now) * (1.0 - (-seconds / slow).exp());
            if still || (goal - next).abs() < THERE {
                *now = goal;
            } else {
                *now = next;
                moving = true;
            }
        };
        for ((agent, look), named) in board.agents.iter().zip(&mut self.all).zip(&self.named) {
            let stand = time::stand(agent, at);
            let lately = || {
                let begun = agent.runs.partition_point(|(start, _)| *start <= at);
                let last = begun.checked_sub(1).map(|last| agent.runs[last].1);
                last.is_some_and(|end| end == OPEN || end > since)
            };
            let working = stand.working || (plays && lately());
            to(&mut look.seen, f32::from(u8::from(stand.seen)), RISE);
            to(&mut look.glow, f32::from(u8::from(working)), RISE);
            if stand.seen {
                let past = if working {
                    0.0
                } else {
                    stand.since as f32
                };
                to(
                    &mut look.light,
                    OLD + (FRESH - OLD) * (-past / FADES).exp(),
                    RISE,
                );
            }
            to(&mut look.name, f32::from(u8::from(*named && working)), NAME);
        }
        self.moving = moving;
    }

    /// Those the frame just worked out has room to name. More frames follow
    /// when they are others than before.
    pub(super) fn name(&mut self, named: Vec<bool>) {
        if self.named != named {
            self.named = named;
            self.moving = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use {super::*, crate::board::Agent};

    const FRAME: f32 = 1.0 / 120.0;

    fn board(runs: &[(i64, i64)]) -> Board {
        Board {
            end: 100_000,
            agents: vec![Agent {
                id: "one".to_owned(),
                runs: runs.to_vec(),
                ..Agent::default()
            }],
            ..Board::default()
        }
    }

    #[test]
    fn it_comes_up_and_goes_by_small_steps_and_then_rests() {
        let board = board(&[(1000, 2000)]);
        let mut looks = Looks::default();
        looks.follow(&board, 0, false, FRAME, false);
        assert_eq!((looks.of(0).seen, looks.moving()), (0.0, false));
        let mut last = looks.of(0);
        for at in [1500; 200].into_iter().chain([2500; 400]) {
            looks.follow(&board, at, true, FRAME, false);
            let look = looks.of(0);
            for (now, before) in [(look.seen, last.seen), (look.glow, last.glow)] {
                assert!((now - before).abs() < 0.1, "{before} to {now}");
            }
            last = look;
        }
        assert_eq!((last.seen, last.glow, looks.moving()), (1.0, 0.0, false));
    }

    #[test]
    fn work_between_two_frames_is_seen_when_it_plays() {
        let board = board(&[(1000, 1100)]);
        let glow = |plays| {
            let mut looks = Looks::default();
            looks.follow(&board, 900, plays, FRAME, true);
            looks.follow(&board, 1500, plays, FRAME, false);
            looks.of(0).glow
        };
        assert!(glow(true) > 0.0);
        assert_eq!(glow(false), 0.0);
    }

    #[test]
    fn a_late_frame_moves_no_further_and_a_first_board_not_at_all() {
        let one = board(&[(1000, OPEN)]);
        let mut looks = Looks::default();
        looks.follow(&one, 1500, false, 5.0, false);
        assert!(looks.of(0).glow < 0.5);
        let mut looks = Looks::default();
        looks.carry(&Board::default(), &one);
        looks.follow(&one, 1500, false, FRAME, false);
        assert_eq!((looks.of(0).glow, looks.moving()), (1.0, false));
        // Another board of the same session goes on from there.
        looks.carry(&one, &board(&[(1000, 1400)]));
        looks.follow(&board(&[(1000, 1400)]), 1500, false, FRAME, false);
        assert!(looks.of(0).glow > 0.9 && looks.moving());
    }
}
