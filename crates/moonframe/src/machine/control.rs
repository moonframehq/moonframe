//! What a `ui.machine` with `control` sends its guest: each machine has a
//! queue and one thread that runs its commands in order, folding typing in
//! a row into one command and pointer moves into the last, so a slow
//! command never holds up the window. The thread owns its queue until it
//! ends, idle with nothing left, so a machine never has two. Letting go of
//! control drops what is queued and not yet run.

use {
    super::command::{self, Act, Failed, Target},
    std::{
        collections::{HashMap, VecDeque},
        sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
        thread,
        time::{Duration, Instant},
    },
};

/// How long a machine's thread waits for another command before it ends.
const IDLE: Duration = Duration::from_secs(30);

/// How long a command is tried again while Sheprd is busy, and how often.
/// Past it the command is dropped, and all queued behind it: the user has
/// moved on, and a Return must not follow a line that lost its end.
const BUSY_FOR: Duration = Duration::from_secs(if cfg!(test) {
    2
} else {
    5
});
const BUSY_WAIT: Duration = Duration::from_millis(100);

/// Runs one command in the guest.
type Perform = fn(&Target, &Act) -> Result<(), Failed>;

/// A machine's commands not yet run.
struct Queue {
    acts: VecDeque<Act>,
    /// Counts the times its commands were dropped: a thread runs what it
    /// took only while this is what it was then.
    cancels: u64,
    /// Wakes its thread for a new command.
    wake: Arc<Condvar>,
}

/// Each machine whose thread runs, by the thread's queue.
static QUEUES: LazyLock<Mutex<HashMap<Target, Queue>>> = LazyLock::new(Mutex::default);

fn queues() -> MutexGuard<'static, HashMap<Target, Queue>> {
    QUEUES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Queues `act` for `target`, after what was sent it before.
pub(super) fn send(target: &Target, act: Act) {
    enqueue(target, act, IDLE, perform);
}

/// Queues the second click of a double click on `target`: it takes the
/// place of the first while that waits in the queue, else it follows the
/// first as a click of its own, so the guest gets two clicks, never three.
pub(super) fn send_second_click(target: &Target, x: u32, y: u32, right: bool) {
    second_click(target, x, y, right, IDLE, perform);
}

fn second_click(target: &Target, x: u32, y: u32, right: bool, idle: Duration, perform: Perform) {
    let first = Act::Click {
        x,
        y,
        right,
        double: false,
    };
    {
        let mut queues = queues();
        if let Some(last) = queues
            .get_mut(target)
            .and_then(|queue| queue.acts.back_mut())
            .filter(|last| **last == first)
        {
            *last = Act::Click {
                x,
                y,
                right,
                double: true,
            };
            return;
        }
    }
    enqueue(target, first, idle, perform);
}

/// Drops what `target` has queued and not yet started: control was let go.
pub(super) fn cancel(target: &Target) {
    if let Some(queue) = queues().get_mut(target) {
        queue.acts.clear();
        queue.cancels += 1;
    }
}

fn enqueue(target: &Target, act: Act, idle: Duration, perform: Perform) {
    let mut queues = queues();
    if let Some(queue) = queues.get_mut(target) {
        queue.acts.push_back(act);
        queue.wake.notify_one();
        return;
    }
    let wake = Arc::new(Condvar::new());
    queues.insert(target.clone(), Queue {
        acts: VecDeque::from([act]),
        cancels: 0,
        wake: wake.clone(),
    });
    let worker = target.clone();
    let started = thread::Builder::new()
        .name(format!("machine-input-{}", target.name))
        .spawn(move || run(&worker, &wake, idle, perform));
    if let Err(error) = started {
        queues.remove(target);
        tracing::warn!("ui.machine: cannot start input thread: {error}");
    }
}

/// Runs `target`'s commands until none came for `idle`; then takes its
/// queue away, with nothing in it, under the lock [`enqueue`] starts
/// threads under.
fn run(target: &Target, wake: &Condvar, idle: Duration, perform: Perform) {
    let mut held = queues();
    loop {
        let Some(queue) = held.get_mut(target) else {
            return;
        };
        if queue.acts.is_empty() {
            let (guard, waited) = wake
                .wait_timeout(held, idle)
                .unwrap_or_else(PoisonError::into_inner);
            held = guard;
            if waited.timed_out() && held.get(target).is_some_and(|q| q.acts.is_empty()) {
                held.remove(target);
                return;
            }
            continue;
        }
        let taken = queue.cancels;
        let acts = fold(queue.acts.drain(..).collect());
        drop(held);
        for act in acts.into_iter().flat_map(Act::spelled) {
            if !performed(target, &act, taken, perform) {
                break;
            }
        }
        held = queues();
    }
}

/// Runs `act`, again while Sheprd is too busy to take it, so no click or
/// letter is lost to that; `false` when what comes after is not to run, as
/// control was let go or Sheprd was busy for too long.
fn performed(target: &Target, act: &Act, taken: u64, perform: Perform) -> bool {
    let started = Instant::now();
    loop {
        if cancelled(target, taken) {
            return false;
        }
        match perform(target, act) {
            Err(Failed::Busy(_)) if started.elapsed() < BUSY_FOR => thread::sleep(BUSY_WAIT),
            Err(Failed::Busy(reason)) => {
                tracing::warn!("ui.machine `{}`: input dropped: {reason}", target.name);
                give_up(target, taken);
                return false;
            },
            Err(Failed::NoStdin(reason) | Failed::Other(reason)) => {
                tracing::warn!("ui.machine `{}`: {reason}", target.name);
                return true;
            },
            Ok(()) => return true,
        }
    }
}

/// Drops what is queued behind a command given up on, unless control was
/// let go since `taken`: what is queued then came after, and is to run.
fn give_up(target: &Target, taken: u64) {
    if let Some(queue) = queues().get_mut(target)
        && queue.cancels == taken
    {
        queue.acts.clear();
        queue.cancels += 1;
    }
}

/// Whether `target`'s commands were dropped since `taken`.
fn cancelled(target: &Target, taken: u64) -> bool {
    queues()
        .get(target)
        .is_none_or(|queue| queue.cancels != taken)
}

/// `acts` with each folded into the one before where it can be.
fn fold(acts: Vec<Act>) -> Vec<Act> {
    let mut folded: Vec<Act> = Vec::with_capacity(acts.len());
    for act in acts {
        if !folded.last_mut().is_some_and(|last| last.absorb(&act)) {
            folded.push(act);
        }
    }
    folded
}

fn perform(target: &Target, act: &Act) -> Result<(), Failed> {
    command::perform(&command::binary()?, target, act)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        std::sync::atomic::{AtomicUsize, Ordering},
    };

    /// What the test performers ran, by machine, and how many ran at once.
    static RAN: LazyLock<Mutex<Vec<(String, Act)>>> = LazyLock::new(Mutex::default);
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    static MOST_RUNNING: AtomicUsize = AtomicUsize::new(0);

    fn machine(name: &str) -> Target {
        Target {
            name: name.to_owned(),
            host: None,
        }
    }

    fn ran(name: &str) -> Vec<Act> {
        RAN.lock()
            .unwrap()
            .iter()
            .filter(|(machine, _)| machine == name)
            .map(|(_, act)| act.clone())
            .collect()
    }

    /// Waits for `name` to have run `count` commands, then a little more.
    fn settle(name: &str, count: usize) -> Vec<Act> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while ran(name).len() < count && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(50));
        ran(name)
    }

    fn record(target: &Target, act: &Act) -> Result<(), Failed> {
        RAN.lock().unwrap().push((target.name.clone(), act.clone()));
        Ok(())
    }

    /// Records, noting how many run at once; only one test uses it.
    fn counted(target: &Target, act: &Act) -> Result<(), Failed> {
        let now = RUNNING.fetch_add(1, Ordering::SeqCst) + 1;
        MOST_RUNNING.fetch_max(now, Ordering::SeqCst);
        thread::sleep(Duration::from_micros(200));
        let done = record(target, act);
        RUNNING.fetch_sub(1, Ordering::SeqCst);
        done
    }

    fn slow(target: &Target, act: &Act) -> Result<(), Failed> {
        let done = record(target, act);
        thread::sleep(Duration::from_millis(200));
        done
    }

    /// Too busy for the first two tries of each command it is given.
    fn busy_twice(target: &Target, act: &Act) -> Result<(), Failed> {
        static TRIES: AtomicUsize = AtomicUsize::new(0);
        if TRIES.fetch_add(1, Ordering::SeqCst) % 3 < 2 {
            return Err(Failed::Busy("later".to_owned()));
        }
        record(target, act)
    }

    /// Notes the try, and is always too busy.
    fn busy(target: &Target, act: &Act) -> Result<(), Failed> {
        let _ = record(target, act);
        Err(Failed::Busy("later".to_owned()))
    }

    #[test]
    fn a_busy_sheprd_loses_and_doubles_nothing() {
        let target = machine("control-busy-test");
        let acts = [
            Act::Key("a".into()),
            Act::Type("b".into()),
            Act::Key("c".into()),
        ];
        for act in &acts {
            enqueue(&target, act.clone(), IDLE, busy_twice);
        }
        assert_eq!(settle(&target.name, acts.len()), acts);
    }

    #[test]
    fn a_command_given_up_on_takes_the_queue_with_it() {
        let target = machine("control-busy-long-test");
        enqueue(&target, Act::Type("rm x".into()), IDLE, busy);
        enqueue(&target, Act::Key("return".into()), IDLE, busy);
        settle(&target.name, 1);
        thread::sleep(BUSY_FOR + BUSY_WAIT * 5);
        let tried = ran(&target.name);
        assert!(!tried.contains(&Act::Key("return".into())));
        // Nothing is tried any more.
        thread::sleep(BUSY_WAIT * 3);
        assert_eq!(ran(&target.name), tried);
        // What comes after is run.
        let after = Act::Key("after".into());
        enqueue(&target, after.clone(), IDLE, busy);
        assert!(settle(&target.name, tried.len() + 1).contains(&after));
    }

    #[test]
    fn giving_up_spares_what_came_after_control_was_taken_again() {
        let target = machine("control-give-up-test");
        let new = Act::Key("new".into());
        let queued = || queues().get(&target).map(|queue| queue.acts.len());
        // No thread runs it: the queue is as one busy with a command has it.
        queues().insert(target.clone(), Queue {
            acts: VecDeque::from([Act::Key("old".into())]),
            cancels: 0,
            wake: Arc::default(),
        });
        // Let go, then taken again and used, while a command of before runs.
        cancel(&target);
        enqueue(&target, new, IDLE, record);
        give_up(&target, 0);
        assert_eq!(queued(), Some(1));
        // The same command given up on with control held all along.
        give_up(&target, 1);
        assert_eq!(queued(), Some(0));
        queues().remove(&target);
    }

    #[test]
    fn letting_go_ends_the_tries_of_a_busy_command() {
        let target = machine("control-busy-cancel-test");
        enqueue(&target, Act::Key("a".into()), IDLE, busy);
        settle(&target.name, 1);
        cancel(&target);
        thread::sleep(BUSY_WAIT * 2);
        let tries = ran(&target.name).len();
        thread::sleep(BUSY_WAIT * 3);
        assert_eq!(ran(&target.name).len(), tries);
    }

    #[test]
    fn one_thread_runs_a_machines_commands_in_order_across_idle_ends() {
        let target = machine("control-order-test");
        let keys: Vec<Act> = (0..200).map(|n| Act::Key(format!("k{n}"))).collect();
        for (n, key) in keys.iter().enumerate() {
            // An idle of a millisecond ends the thread between many sends.
            enqueue(&target, key.clone(), Duration::from_millis(1), counted);
            if n % 3 == 0 {
                thread::sleep(Duration::from_millis(1));
            }
        }
        assert_eq!(settle(&target.name, keys.len()), keys);
        assert_eq!(MOST_RUNNING.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn letting_go_drops_what_is_queued_and_not_yet_run() {
        let target = machine("control-cancel-test");
        for n in 0..4 {
            enqueue(&target, Act::Key(format!("k{n}")), IDLE, slow);
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while ran(&target.name).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        cancel(&target);
        assert_eq!(settle(&target.name, 1), vec![Act::Key("k0".into())]);
        // What comes after is run.
        enqueue(&target, Act::Key("after".into()), IDLE, slow);
        assert_eq!(settle(&target.name, 2), vec![
            Act::Key("k0".into()),
            Act::Key("after".into()),
        ]);
    }

    #[test]
    fn a_double_click_sends_two_clicks_never_three() {
        let click = |double| Act::Click {
            x: 3,
            y: 4,
            right: false,
            double,
        };
        // The first still queued behind a slow command: one double click.
        let target = machine("control-double-queued-test");
        enqueue(&target, Act::Key("k".into()), IDLE, slow);
        // Queued once the thread runs the key, which takes a while.
        let deadline = Instant::now() + Duration::from_secs(10);
        while ran(&target.name).is_empty() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        enqueue(&target, click(false), IDLE, slow);
        second_click(&target, 3, 4, false, IDLE, slow);
        assert_eq!(settle(&target.name, 2), vec![
            Act::Key("k".into()),
            click(true)
        ]);
        // The first already run: a second click of its own.
        let target = machine("control-double-ran-test");
        enqueue(&target, click(false), IDLE, record);
        settle(&target.name, 1);
        second_click(&target, 3, 4, false, IDLE, record);
        assert_eq!(settle(&target.name, 2), vec![click(false), click(false)]);
    }

    #[test]
    fn queued_typing_folds_and_order_holds() {
        let acts = vec![
            Act::Type("a".into()),
            Act::Type("b".into()),
            Act::Key("return".into()),
            Act::Move { x: 1, y: 1 },
            Act::Move { x: 2, y: 2 },
            Act::Type("c".into()),
        ];
        assert_eq!(fold(acts), vec![
            Act::Type("ab".into()),
            Act::Key("return".into()),
            Act::Move { x: 2, y: 2 },
            Act::Type("c".into()),
        ]);
    }

    /// `just wheelbench`: the commands a fast wheel runs in the guest, and
    /// how long it goes on scrolling once the wheel stopped.
    #[test]
    #[ignore = "a benchmark"]
    #[allow(clippy::print_stdout)]
    fn wheelbench() {
        /// About what one `sheprd machine scroll` takes.
        const COMMAND: Duration = Duration::from_millis(50);
        fn command(target: &Target, act: &Act) -> Result<(), Failed> {
            thread::sleep(COMMAND);
            record(target, act)
        }
        let target = machine("control-wheel-bench");
        for _ in 0..60 {
            let (x, y, dx, dy) = (1, 1, 0, 1);
            enqueue(&target, Act::Scroll { x, y, dx, dy }, IDLE, command);
            thread::sleep(Duration::from_millis(16));
        }
        let stopped = Instant::now();
        let mut last = (0, stopped);
        while last.1.elapsed() < COMMAND * 4 {
            let count = ran(&target.name).len();
            if count != last.0 {
                last = (count, Instant::now());
            }
            thread::sleep(Duration::from_millis(1));
        }
        println!(
            "60 turns in 1 s: {} commands, the last {:.0?} after the wheel stopped",
            last.0,
            last.1.saturating_duration_since(stopped),
        );
    }
}
