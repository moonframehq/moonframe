//! Where each bubble sits: gathered in its group's circle, near the session
//! that started it, none over another; and the circles side by side. Where
//! things were is where they start from, so a new session moves little. It
//! runs off the UI thread.

use {
    crate::{
        board::{Board, Group},
        time,
    },
    std::collections::HashMap,
};

/// Between two bubbles, a bubble and its parent, and two circles.
const GAP: f32 = 3.0;
const TIE: f32 = 10.0;
const APART: f32 = 46.0;
/// Around a circle's bubbles.
const RING: f32 = 12.0;
const LEAST_CIRCLE: f32 = 34.0;
/// Steps for a new layout, and for one that starts where things were.
const FRESH: usize = 220;
const AGAIN: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Circle {
    pub key: String,
    pub spot: Spot,
    /// The board's sessions in it.
    pub members: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub circles: Vec<Circle>,
    /// By the board's index; none for what the days asked leave out.
    pub spots: Vec<Option<Spot>>,
}

/// Where things were, by id: a session's place in its circle, a circle's.
#[derive(Clone, Debug, Default)]
pub struct Before {
    pub agents: HashMap<String, (f32, f32)>,
    pub circles: HashMap<String, (f32, f32)>,
}

impl Layout {
    pub fn before(&self, board: &Board) -> Before {
        let mut before = Before::default();
        for circle in &self.circles {
            before
                .circles
                .insert(circle.key.clone(), (circle.spot.x, circle.spot.y));
            for &member in &circle.members {
                if let Some(spot) = self.spots[member] {
                    before.agents.insert(
                        board.agents[member].id.clone(),
                        (spot.x - circle.spot.x, spot.y - circle.spot.y),
                    );
                }
            }
        }
        before
    }

    /// This layout of `old` for the sessions of `new`, until that has its own:
    /// each where it is `drawn`, by id. One new there has no place yet.
    pub fn moved(&self, old: &Board, new: &Board, drawn: &HashMap<String, (f32, f32)>) -> Self {
        let index: HashMap<&str, usize> = new
            .agents
            .iter()
            .enumerate()
            .map(|(at, agent)| (agent.id.as_str(), at))
            .collect();
        let mut spots = vec![None; new.agents.len()];
        for (agent, spot) in old.agents.iter().zip(&self.spots) {
            if let (Some(&at), Some(spot), Some(&(x, y))) =
                (index.get(agent.id.as_str()), spot, drawn.get(&agent.id))
            {
                spots[at] = Some(Spot { x, y, r: spot.r });
            }
        }
        let circles = self.circles.iter().map(|circle| {
            let mut circle = circle.clone();
            circle.members = circle
                .members
                .iter()
                .filter_map(|&member| index.get(old.agents[member].id.as_str()).copied())
                .collect();
            circle
        });
        Self {
            circles: circles.collect(),
            spots,
        }
    }

    /// The box all circles fit in: left, top, right, bottom.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        self.circles.iter().map(|circle| circle.spot).fold(
            None,
            |all: Option<[f32; 4]>, Spot { x, y, r }| {
                let one = [x - r, y - r, x + r, y + r];
                Some(all.map_or(one, |all| {
                    [
                        all[0].min(one[0]),
                        all[1].min(one[1]),
                        all[2].max(one[2]),
                        all[3].max(one[3]),
                    ]
                }))
            },
        )
    }
}

/// A bubble's radius: its area grows with the time it worked.
fn radius(minutes: f32, leads: bool) -> f32 {
    if leads {
        (7.0 + minutes.sqrt() * 0.75).min(20.0)
    } else {
        (3.0 + minutes.sqrt() * 0.75).min(14.0)
    }
}

/// The same number for the same `text`, in 0 to 1.
fn chance(text: &str, salt: u32) -> f32 {
    let hash = text.bytes().fold(0x811c_9dc5 ^ salt, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    // The last bits of this hash differ most.
    ((hash ^ (hash >> 15)) & 0xffff) as f32 / 65_536.0
}

/// Places what worked since `from`. `aspect` is how much wider than tall the
/// room is.
pub fn lay_out(board: &Board, group: Group, from: i64, aspect: f32, before: &Before) -> Layout {
    let mut spots = vec![None; board.agents.len()];
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, agent) in board.agents.iter().enumerate() {
        if time::recent(agent, from) {
            groups.entry(agent.key(group)).or_default().push(at);
        }
    }
    let mut circles: Vec<Circle> = groups
        .into_iter()
        .map(|(key, members)| {
            let r = gather(board, &members, from, before, &mut spots) + RING;
            Circle {
                key: key.to_owned(),
                spot: Spot { x: 0.0, y: 0.0, r },
                members,
            }
        })
        .collect();
    circles.sort_by(|a, b| b.spot.r.total_cmp(&a.spot.r).then(a.key.cmp(&b.key)));
    spread(&mut circles, aspect.clamp(0.5, 2.6), before);
    for circle in &circles {
        for &member in &circle.members {
            if let Some(spot) = &mut spots[member] {
                spot.x += circle.spot.x;
                spot.y += circle.spot.y;
            }
        }
    }
    Layout { circles, spots }
}

/// Places `members` around 0, 0 and answers the radius they take.
fn gather(
    board: &Board,
    members: &[usize],
    from: i64,
    before: &Before,
    spots: &mut [Option<Spot>],
) -> f32 {
    let mut local: HashMap<usize, usize> = HashMap::with_capacity(members.len());
    for (at, member) in members.iter().enumerate() {
        local.insert(*member, at);
    }
    let reach = 10.0 + (members.len() as f32).sqrt() * 9.0;
    let mut fresh = 0;
    let mut discs: Vec<Spot> = members
        .iter()
        .map(|&member| {
            let agent = &board.agents[member];
            let minutes = time::worked(agent, from, board.end) as f32 / 60.0;
            let r = radius(minutes, !board.children[member].is_empty());
            let (x, y) = before.agents.get(&agent.id).copied().unwrap_or_else(|| {
                fresh += 1;
                // A new one starts by its parent, where that already is.
                let parent = board.parents[member]
                    .and_then(|parent| before.agents.get(&board.agents[parent].id));
                let turn = chance(&agent.id, 1) * std::f32::consts::TAU;
                let (x, y, far) = parent.map_or_else(
                    || (0.0, 0.0, reach * chance(&agent.id, 2).sqrt()),
                    |(x, y)| (*x, *y, 24.0),
                );
                (x + turn.cos() * far, y + turn.sin() * far)
            });
            Spot { x, y, r }
        })
        .collect();
    let ties: Vec<(usize, usize)> = members
        .iter()
        .enumerate()
        .filter_map(|(at, &member)| Some((at, *local.get(&board.parents[member]?)?)))
        .collect();
    let steps = if fresh * 4 > members.len() {
        FRESH
    } else {
        AGAIN
    };
    let mut grid = Grid::default();
    for step in 0..steps {
        let left = 1.0 - step as f32 / steps as f32;
        for &(child, parent) in &ties {
            let (c, p) = (discs[child], discs[parent]);
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            let far = dx.hypot(dy).max(0.01);
            let pull = (far - c.r - p.r - TIE) / far * 0.12 * left;
            let back = pull * (c.r / p.r).min(1.0) * 0.25;
            discs[child].x += dx * pull;
            discs[child].y += dy * pull;
            discs[parent].x -= dx * back;
            discs[parent].y -= dy * back;
        }
        let keep = 1.0 - 0.02 * left;
        for disc in &mut discs {
            disc.x *= keep;
            disc.y *= keep;
        }
        grid.part(&mut discs);
    }
    // What is left over each other, with nothing pulling any more.
    for _ in 0..40 {
        if !grid.part(&mut discs) {
            break;
        }
    }
    let count = discs.len().max(1) as f32;
    let (cx, cy) = discs
        .iter()
        .fold((0.0, 0.0), |(x, y), disc| (x + disc.x, y + disc.y));
    let (cx, cy) = (cx / count, cy / count);
    let mut r = LEAST_CIRCLE;
    for (disc, &member) in discs.iter_mut().zip(members) {
        disc.x -= cx;
        disc.y -= cy;
        r = r.max(disc.x.hypot(disc.y) + disc.r);
        spots[member] = Some(*disc);
    }
    r
}

/// Finds which discs are near each other without comparing them all.
#[derive(Default)]
struct Grid {
    /// The first disc in each cell, and the next after each disc; one more
    /// than its index, 0 for none.
    heads: Vec<u32>,
    next: Vec<u32>,
}

impl Grid {
    /// Moves discs that are over each other apart; whether some were.
    fn part(&mut self, discs: &mut [Spot]) -> bool {
        /// Two of the largest, and their gap, fit in one.
        const CELL: f32 = 44.0;
        /// Cells a side at most: discs far out share the last ones.
        const MOST: usize = 512;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for disc in discs.iter() {
            x0 = x0.min(disc.x);
            y0 = y0.min(disc.y);
            x1 = x1.max(disc.x);
            y1 = y1.max(disc.y);
        }
        let columns = (((x1 - x0) / CELL) as usize + 1).min(MOST);
        let rows = (((y1 - y0) / CELL) as usize + 1).min(MOST);
        let cell = |disc: &Spot| {
            let column = (((disc.x - x0) / CELL) as usize).min(columns - 1);
            let row = (((disc.y - y0) / CELL) as usize).min(rows - 1);
            (column, row)
        };
        self.heads.clear();
        self.heads.resize(columns * rows, 0);
        self.next.clear();
        self.next.resize(discs.len(), 0);
        for (at, disc) in discs.iter().enumerate() {
            let (column, row) = cell(disc);
            let head = &mut self.heads[row * columns + column];
            self.next[at] = std::mem::replace(head, at as u32 + 1);
        }
        let mut moved = false;
        for at in 0..discs.len() {
            let (column, row) = cell(&discs[at]);
            for row in row.saturating_sub(1)..=(row + 1).min(rows - 1) {
                for column in column.saturating_sub(1)..=(column + 1).min(columns - 1) {
                    let mut other = self.heads[row * columns + column] as usize;
                    while other > 0 {
                        // Each pair once.
                        if other - 1 > at {
                            moved |= apart(discs, at, other - 1);
                        }
                        other = self.next[other - 1] as usize;
                    }
                }
            }
        }
        moved
    }
}

fn apart(discs: &mut [Spot], a: usize, b: usize) -> bool {
    let (one, other) = (discs[a], discs[b]);
    let (mut dx, dy) = (other.x - one.x, other.y - one.y);
    let room = one.r + other.r + GAP;
    if dx * dx + dy * dy >= room * room {
        return false;
    }
    if dx == 0.0 && dy == 0.0 {
        dx = 0.01;
    }
    let far = dx.hypot(dy);
    let push = (room - far) / far;
    // The larger one gives way less.
    let share = other.r / (one.r + other.r);
    discs[a].x -= dx * push * share;
    discs[a].y -= dy * push * share;
    discs[b].x += dx * push * (1.0 - share);
    discs[b].y += dy * push * (1.0 - share);
    // Less than this is no overlap anyone sees.
    room - far > 0.05
}

/// Sets the circles side by side, the largest in the middle.
fn spread(circles: &mut [Circle], aspect: f32, before: &Before) {
    for (at, circle) in circles.iter_mut().enumerate() {
        let turn = at as f32 * 2.4;
        let far = if at == 0 {
            0.0
        } else {
            200.0 + at as f32 * 40.0
        };
        (circle.spot.x, circle.spot.y) = before
            .circles
            .get(&circle.key)
            .copied()
            .unwrap_or((turn.cos() * far * aspect, turn.sin() * far));
    }
    let steps = 500;
    for step in 0..steps + 200 {
        if step < steps {
            for circle in circles.iter_mut() {
                circle.spot.x *= 1.0 - 0.012 / aspect;
                circle.spot.y *= 1.0 - 0.012 * aspect;
            }
        }
        let mut moved = false;
        for a in 0..circles.len() {
            for b in a + 1..circles.len() {
                let (one, other) = (circles[a].spot, circles[b].spot);
                let (dx, dy) = (other.x - one.x + 0.01, other.y - one.y);
                let (far, room) = (dx.hypot(dy).max(0.01), one.r + other.r + APART);
                if far >= room {
                    continue;
                }
                moved |= room - far > 0.1;
                let push = (room - far) / far / 2.0;
                circles[a].spot.x -= dx * push;
                circles[a].spot.y -= dy * push;
                circles[b].spot.x += dx * push;
                circles[b].spot.y += dy * push;
            }
        }
        if step >= steps && !moved {
            break;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests;
