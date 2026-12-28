//! The memory the app uses now: its own, its chats' agents', and that of the
//! helpers it runs for plugins and connections.

use {
    std::collections::{HashMap, HashSet},
    sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, ThreadKind, UpdateKind},
};

/// Resident memory in bytes, each process's added up. Memory that processes
/// share counts for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Memory {
    pub(crate) agents: i64,
    pub(crate) app: i64,
    pub(crate) helpers: i64,
}

impl Memory {
    pub(crate) fn total(&self) -> i64 {
        self.agents
            .saturating_add(self.app)
            .saturating_add(self.helpers)
    }
}

struct Process {
    parent: Option<u32>,
    bytes: i64,
    /// It was started as a chat's program.
    chat: bool,
}

/// Looks at the processes, one look after another.
pub(crate) struct Looks {
    /// None where the running programs cannot be listed.
    system: Option<System>,
}

impl Looks {
    pub(crate) fn new() -> Self {
        Self {
            system: System::new().ok(),
        }
    }

    /// None where the running programs cannot be listed.
    pub(crate) fn look(&mut self, programs: &HashSet<u32>) -> Option<Memory> {
        let kind = ProcessRefreshKind::nothing()
            .with_memory()
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .without_tasks();
        let system = self.system.as_mut()?;
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let processes = system.processes().values();
        let processes = processes
            .filter(|process| process.thread_kind() != Some(ThreadKind::Userland))
            .map(|process| {
                let mut words = process.cmd().iter();
                (process.pid().as_u32(), Process {
                    parent: process.parent().map(sysinfo::Pid::as_u32),
                    bytes: i64::try_from(process.memory()).unwrap_or(i64::MAX),
                    chat: words.any(|word| word == "--headless"),
                })
            })
            .collect();
        share(&processes, std::process::id(), programs)
    }
}

/// Gives each process under the app or a chat to the nearest of them above it.
/// A chat goes on when the app quits, so it need not be under the app.
fn share(processes: &HashMap<u32, Process>, app: u32, programs: &HashSet<u32>) -> Option<Memory> {
    let mut memory = Memory {
        app: processes.get(&app)?.bytes,
        ..Memory::default()
    };
    for (pid, process) in processes {
        let mut at = (*pid, process);
        // A process can't be its own ancestor, but ids are read one by one.
        for _ in 0..64 {
            if at.1.chat && programs.contains(&at.0) {
                memory.agents = memory.agents.saturating_add(process.bytes);
                break;
            }
            if at.0 == app {
                if *pid != app {
                    memory.helpers = memory.helpers.saturating_add(process.bytes);
                }
                break;
            }
            let Some(parent) = at.1.parent else {
                break;
            };
            let Some(above) = processes.get(&parent) else {
                break;
            };
            at = (parent, above);
        }
    }
    Some(memory)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn process(parent: u32, bytes: i64, chat: bool) -> Process {
        Process {
            parent: Some(parent),
            bytes,
            chat,
        }
    }

    #[test]
    fn each_process_counts_once_for_the_nearest_above_it() {
        let processes = HashMap::from([
            (1, process(0, 1_000, false)),
            (10, process(1, 300, false)),
            (11, process(10, 20, false)),
            (12, process(11, 4, false)),
            // A chat the app started, and one left by an earlier launch.
            (20, process(10, 50, true)),
            (21, process(20, 7, false)),
            (30, process(1, 60, true)),
            // Another app's chat, and a program that took a saved id since.
            (40, process(1, 5_000, true)),
            (50, process(1, 9_000, false)),
        ]);
        let memory = share(&processes, 10, &HashSet::from([20, 30, 50])).unwrap();
        assert_eq!(memory, Memory {
            agents: 117,
            app: 300,
            helpers: 24
        });
        assert_eq!(memory.total(), 441);
    }

    #[test]
    fn processes_that_name_each_other_end() {
        let processes = HashMap::from([
            (10, process(1, 1, false)),
            (2, process(3, 5, false)),
            (3, process(2, 5, false)),
        ]);
        let memory = share(&processes, 10, &HashSet::new()).unwrap();
        assert_eq!(memory.total(), 1);
        assert_eq!(share(&processes, 99, &HashSet::new()), None);
    }

    #[test]
    fn this_program_is_found() {
        let memory = Looks::new().look(&HashSet::new()).unwrap();
        assert!(memory.app > 0);
    }
}
