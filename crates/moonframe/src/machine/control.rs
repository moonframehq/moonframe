//! What a `ui.machine` with `control` sends its guest: each machine has a
//! queue and a thread that runs its commands in order, folding typing in
//! a row into one command and pointer moves into the last, so a slow
//! command never holds up the window. The thread ends once idle.

use {
    super::command::{self, Act, Target},
    std::{
        collections::HashMap,
        sync::{
            LazyLock, Mutex, MutexGuard, PoisonError,
            mpsc::{self, Receiver, RecvTimeoutError, Sender},
        },
        thread,
        time::Duration,
    },
};

/// How long a machine's thread waits for another command before it ends.
const IDLE: Duration = Duration::from_secs(30);

static QUEUES: LazyLock<Mutex<HashMap<Target, Sender<Act>>>> = LazyLock::new(Mutex::default);

fn queues() -> MutexGuard<'static, HashMap<Target, Sender<Act>>> {
    QUEUES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Queues `act` for `target`, after what was sent it before.
pub(super) fn send(target: &Target, act: Act) {
    let mut queues = queues();
    let act = match queues.get(target) {
        Some(queue) => match queue.send(act) {
            Ok(()) => return,
            Err(mpsc::SendError(act)) => act,
        },
        None => act,
    };
    let (queue, commands) = mpsc::channel();
    let _ = queue.send(act);
    let worker = target.clone();
    let started = thread::Builder::new()
        .name(format!("machine-input-{}", target.name))
        .spawn(move || run(&worker, &commands));
    match started {
        Ok(_) => {
            queues.insert(target.clone(), queue);
        },
        Err(error) => tracing::warn!("ui.machine: cannot start input thread: {error}"),
    }
}

fn run(target: &Target, commands: &Receiver<Act>) {
    loop {
        let first = match commands.recv_timeout(IDLE) {
            Ok(act) => act,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                // Gone from the map first, so the next command starts a
                // new thread; what came meanwhile is still done.
                queues().remove(target);
                let rest: Vec<Act> = commands.try_iter().collect();
                perform(target, fold(rest));
                return;
            },
        };
        let mut waiting = vec![first];
        waiting.extend(commands.try_iter());
        perform(target, fold(waiting));
    }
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

fn perform(target: &Target, acts: Vec<Act>) {
    if acts.is_empty() {
        return;
    }
    let binary = match command::binary() {
        Ok(binary) => binary,
        Err(error) => {
            tracing::warn!("ui.machine: {error}");
            return;
        },
    };
    for act in acts.into_iter().flat_map(Act::spelled) {
        if let Err(error) = command::run(&binary, &command::act(target, &act)) {
            tracing::warn!("ui.machine `{}`: {error}", target.name);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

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
}
