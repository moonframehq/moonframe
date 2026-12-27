//! The user's other computers, and a script run on one of them.
//!
//! They are those saved in Sheprd, reached over the SSH login its client keeps
//! (so a security key is asked for once), those the user's SSH configuration
//! names, and what `[settings] machines = [{ id, name, command }]` adds: a
//! command that runs a script it is given as one more argument, as
//! `["ssh", "box"]` does. Nothing is installed on them.
//!
//! All of it reads files or waits on the network: never call it on the
//! window's thread.

// keep-sorted start
mod known;
mod machine;
mod ssh_config;
// keep-sorted end

pub use {
    known::{Computers, machines, saved, saved_machine},
    machine::{Fault, MARK, Machine, NO_PROGRAM, after_mark},
    sheprd_client::{ScriptLimits, shell_quote},
};
