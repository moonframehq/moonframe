//! The threads of chats on other computers: each starts its chat's program
//! there if need be, holds its connection (see `link`), and has it back after
//! a drop, for as long as the chat is there.

use {
    crate::{
        Phase, Shared, State,
        connection::Line,
        link, lock,
        remote::{
            Bell, ending,
            hosts::Hosts,
            mux::Lines,
            scripts::{self, Place, Start},
            shell::{Fault, Machine},
            tools, window,
        },
    },
    herdr_chat_protocol::EndpointId,
    moonframe_providers::Handle,
    std::{sync::Arc, thread, time::Duration},
};

/// How long after a drop a chat is tried again, doubled each time, and at
/// most.
const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(60);
/// The most a script that starts or looks for a chat says.
const SAID: u64 = 8 << 10;

/// What a chat's thread needs, read from the state together.
pub(super) struct Goal {
    bell: Arc<Bell>,
    endpoint: EndpointId,
    pub(super) host: String,
    pub(super) hosts: Hosts,
    lines: Arc<Lines>,
    pub(super) name: String,
    pub(super) place: Place,
    /// How often [`Goal::bell`] rang by then.
    rung: u64,
}

/// How an attempt went.
enum Went {
    // keep-sorted start
    /// The connection dropped, after it carried the chat.
    Dropped,
    Ended(&'static str),
    Failed(Fault),
    // keep-sorted end
}

pub(super) fn goal(state: &State, id: &str) -> Option<Goal> {
    if state.detached {
        return None;
    }
    let chat = state.chat(id).filter(|chat| !chat.closing)?;
    let host = chat.host.as_ref()?;
    Some(Goal {
        bell: Arc::clone(&state.remote.bell),
        endpoint: chat.endpoint.clone()?,
        host: host.id.clone(),
        hosts: state.remote.hosts.clone(),
        lines: Arc::clone(&state.remote.lines),
        name: host.name.clone(),
        place: Place::of(&chat.cwd)?,
        rung: state.remote.bell.count(),
    })
}

/// Attaches to the chat `id`, whose program runs on its computer, on a thread
/// of its own.
pub(crate) fn attach(shared: Shared, host: Handle, id: String) {
    let spawned = thread::Builder::new()
        .name(format!("chat-{id}"))
        .spawn(move || stay(&shared, &host, &id));
    if let Err(error) = spawned {
        tracing::warn!("chat: cannot attach: {error}");
    }
}

/// Starts the program of chat `id` there, or finds it running, and attaches.
pub(super) fn launch(shared: &Shared, host: &Handle, id: &str, load: Option<&str>, asks: bool) {
    let (goal, agent, settings, tools, worker, thread_id) = {
        let mut state = lock(shared);
        let Some(goal) = goal(&state, id) else {
            // Nothing says where it is there, so it would start for ever.
            let why = "where it works on its computer is not known";
            if !state.detached
                && let Some(chat) = state.chat_mut(id)
            {
                chat.phase = Phase::Failed(why.to_owned());
                chat.drop_waiting();
                state.settle(host, id, why);
                state.touch(id);
                drop(state);
                host.wake();
            }
            return;
        };
        let Some(chat) = state.chat(id) else {
            return;
        };
        // A session that goes on keeps its own settings.
        let settings = chat
            .settings
            .as_ref()
            .filter(|_| load.is_none())
            .map(|s| s.encoded.clone());
        let tools = chat.host.as_ref().is_some_and(|on| on.tools.is_on());
        let worker = chat.host.as_ref().and_then(|on| on.worker.clone());
        (
            goal,
            chat.agent.clone(),
            settings,
            tools,
            worker,
            chat.thread_id,
        )
    };
    // Not under the lock: it waits on the app's window.
    let plugins = if tools {
        moonframe_providers::mcp::elsewhere::tools()
    } else {
        Vec::new()
    };
    let started = goal.hosts.machine(&goal.host).and_then(|machine| {
        if worker.is_some() {
            crate::remote::Worker::supports(&agent).map_err(|why| Fault::Failed(why.into()))?;
        }
        machine.try_anew();
        let script = scripts::start(&Start {
            place: &goal.place,
            endpoint: &goal.endpoint,
            agent: &agent,
            load,
            thread_id,
            settings: settings.as_deref(),
            asks,
            tools,
            worker: worker.as_ref(),
            own_servers: moonframe_providers::mcp::has_own_servers(),
            plugins,
        });
        let said = machine.run(&script, SAID)?;
        let cwd = at(&goal.place, &said).ok_or_else(|| {
            Fault::Failed("the chat started, but not where it was asked to".to_owned())
        })?;
        Ok((cwd, tools::gave(&said), scripts::has_sheprds(&said)))
    });
    let mut state = lock(shared);
    if state.detached {
        return;
    }
    let Some(chat) = state.chat_mut(id) else {
        // Closed meanwhile, and maybe looked for there before it ran.
        state.leave_place(goal.host, goal.place.cwd());
        drop(state);
        ending::go_on(shared);
        return;
    };
    match started {
        Ok((cwd, given, sheprds)) => {
            (chat.cwd, chat.sheprds) = (cwd, sheprds);
            if let Some(on) = &mut chat.host {
                on.tools.started(tools, given);
            }
            chat.phase = Phase::Reconnecting;
            state.unsaved = true;
            state.touch(id);
            drop(state);
            host.wake();
            stay(shared, host, id);
        },
        Err(fault) => {
            let why = fault.told(&goal.name);
            chat.phase = Phase::Failed(why.clone());
            chat.drop_waiting();
            state.settle(host, id, &why);
            state.unsaved = true;
            state.touch(id);
            drop(state);
            host.wake();
        },
    }
}

/// The folder a script said the chat is `at`.
fn at(place: &Place, said: &[u8]) -> Option<String> {
    let said = std::str::from_utf8(said).ok()?;
    let mut lines = said.lines();
    place.found(lines.find_map(|line| line.strip_prefix("at "))?)
}

/// Holds the connection of chat `id` until the chat is gone, here or there.
fn stay(shared: &Shared, host: &Handle, id: &str) {
    let mut pause = FIRST;
    loop {
        let goal = {
            let mut state = lock(shared);
            if let Some(on) = state.chat_mut(id).and_then(|chat| chat.host.as_mut()) {
                on.heard = false;
            }
            goal(&state, id)
        };
        let Some(goal) = goal else {
            return;
        };
        let went = attempt(shared, host, id, &goal);
        let ended = match &went {
            Went::Ended(why) => Some(*why),
            _ => None,
        };
        if !link::dropped(shared, host, id, ended) {
            return;
        }
        let refused = match went {
            Went::Failed(fault) => {
                let mut state = lock(shared);
                let refused = fault.needs_user();
                let told = Some(fault.told(&goal.name));
                if let Some(on) = state.chat_mut(id).and_then(|chat| chat.host.as_mut())
                    && (on.away != told || on.refused != refused)
                {
                    on.away = told;
                    on.refused = refused;
                    state.touch(id);
                }
                refused
            },
            _ => {
                pause = FIRST;
                false
            },
        };
        host.wake();
        // Rung since this attempt began, it is tried again at once.
        if !wait(shared, id, &goal, refused, pause) {
            pause = (pause * 2).min(LONGEST);
        } else {
            pause = FIRST;
        }
    }
}

/// Waits to try chat `id` again: `pause` long, or, `refused`, until the user
/// opens it. Whether it was cut short.
fn wait(shared: &Shared, id: &str, goal: &Goal, refused: bool, pause: Duration) -> bool {
    if !refused {
        return goal.bell.wait(goal.rung, Some(pause));
    }
    let mut rung = goal.rung;
    loop {
        goal.bell.wait(rung, None);
        rung = goal.bell.count();
        let state = lock(shared);
        let still = !state.detached
            && (state.chat(id).filter(|chat| !chat.closing))
                .and_then(|chat| chat.host.as_ref())
                .is_some_and(|on| on.refused);
        if !still {
            return true;
        }
    }
}

/// One connection to the chat, until it drops.
fn attempt(shared: &Shared, host: &Handle, id: &str, goal: &Goal) -> Went {
    let machine = match goal.hosts.machine(&goal.host) {
        Ok(machine) => machine,
        Err(fault) => return Went::Failed(fault),
    };
    let opened = goal.lines.open(&machine, &goal.endpoint);
    let stream = match opened {
        Ok(stream) => stream,
        Err(fault) => return Went::Failed(fault),
    };
    let line = match Line::there(stream.clone()) {
        Ok(line) => line,
        Err(error) => return Went::Failed(Fault::Failed(error.to_string())),
    };
    if link::session(shared, host, id, (stream, line)) {
        return Went::Ended("the chat program ended");
    }
    let heard = {
        let state = lock(shared);
        let on = state.chat(id).and_then(|chat| chat.host.as_ref());
        on.is_none_or(|on| on.heard)
    };
    if heard {
        return Went::Dropped;
    }
    // Reached, but no chat answered: it may have ended while nobody looked,
    // as when that computer started anew.
    match machine.run(&scripts::look(&goal.place, &goal.endpoint), SAID) {
        Ok(said) => match at(&goal.place, &said) {
            Some(cwd) => {
                let mut state = lock(shared);
                if let Some(chat) = state.chat_mut(id)
                    && chat.cwd != cwd
                {
                    chat.cwd = cwd;
                    state.unsaved = true;
                }
                Went::Failed(Fault::Away)
            },
            None => Went::Ended("the chat program no longer runs there"),
        },
        Err(fault) => Went::Failed(fault),
    }
}

/// Reads the window of chat `id` anew, on a thread, and shows it.
pub(super) fn pull(shared: &Shared, host: &Handle, id: String) {
    let (worker, wakes, chat) = (Arc::clone(shared), host.clone(), id.clone());
    let spawned = thread::Builder::new()
        .name("chat-window".to_owned())
        .spawn(move || {
            let found = {
                let state = lock(&worker);
                goal(&state, &chat).map(|goal| {
                    let on = state.chat(&chat).and_then(|chat| chat.host.as_ref());
                    (goal, on.and_then(|on| on.pulled.sum()))
                })
            };
            let result = found.map(|(goal, had)| pulled(&goal, &chat, had));
            let result = match result {
                Some(Ok(found)) => Ok(found),
                None => Ok(None),
                Some(Err(fault)) => Err(fault),
            };
            window::pulled(&mut lock(&worker), &chat, result);
            wakes.wake();
        });
    if let Err(error) = spawned {
        let fault = Fault::Failed(error.to_string());
        window::pulled(&mut lock(shared), &id, Err(fault));
    }
}

/// What the window's files add up to and its mod, where they changed.
fn pulled(goal: &Goal, id: &str, had: Option<u64>) -> Result<Option<(u64, Option<String>)>, Fault> {
    let Some(folder) = window::folder(&goal.place.cwd()) else {
        return Ok(None);
    };
    let machine: Machine = goal.hosts.machine(&goal.host)?;
    let sum = window::pull(&machine, &goal.place, had, &folder)?;
    Ok(sum.map(|sum| (sum, window::show(id, &folder))))
}
