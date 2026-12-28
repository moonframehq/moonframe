//! A command the user runs in a chat on another computer (see `bang`).

use {
    super::{attach, scripts::Place},
    crate::{
        State,
        bang::{End, MAX_OUTPUT, TIMEOUT_SECS, printed},
    },
    sheprd_client::shell_quote,
};

/// The line its exit status is on, after what it printed.
const STATUS: &str = "moonframe-status";

/// What runs `command` in the folder of chat `id` on its computer; it waits
/// on the network, so call it on a thread of its own.
pub(crate) fn command(
    state: &State,
    id: &str,
    command: &str,
) -> Option<impl FnOnce() -> (String, End) + Send + 'static> {
    let goal = attach::goal(state, id)?;
    let script = script(&goal.place, command, TIMEOUT_SECS);
    Some(move || {
        let said = goal.hosts.machine(&goal.host).and_then(|machine| {
            machine.try_anew();
            machine.run(&script, (MAX_OUTPUT + 1024) as u64)
        });
        match said {
            Ok(said) => read(&said),
            Err(fault) => (String::new(), End::Failed(fault.told(&goal.name))),
        }
    })
}

fn script(place: &Place, command: &str, limit: u64) -> String {
    let lines = place.lines();
    let command = shell_quote(command);
    // `timeout` is not on every computer, so a watchdog of its own. It runs
    // in a process group of its own, so that all it starts ends with it:
    // `setsid` where there is one, else the shell's job control. What it
    // prints goes through `tail`, which keeps the end of it and no more.
    // `cat` is what reads the named pipe: the `tail` of Rust's coreutils opens
    // its input again, and would wait for ever once the command is done.
    format!(
        "{lines}cd \"$dir\" || exit 1
tmp=$(mktemp -d) || exit 1
mkfifo \"$tmp/pipe\" || exit 1
cat <\"$tmp/pipe\" | tail -c {MAX_OUTPUT} >\"$tmp/out\" &
keep=$!
own=
if command -v setsid >/dev/null 2>&1; then own=setsid; else set -m; fi
$own /bin/sh -c {command} >\"$tmp/pipe\" 2>&1 </dev/null &
run=$!
(sleep {limit}; kill -9 -$run) >/dev/null 2>&1 </dev/null &
dog=$!
wait $run
status=$?
kill $dog 2>/dev/null
(sleep 1; kill -9 -$run) >/dev/null 2>&1 </dev/null &
late=$!
wait $keep
kill $late 2>/dev/null
cat \"$tmp/out\"
rm -rf \"$tmp\"
printf '\\n{STATUS} %s\\n' \"$status\"
"
    )
}

fn read(said: &[u8]) -> (String, End) {
    let text = String::from_utf8_lossy(said);
    let Some((output, status)) = text.rsplit_once(&format!("\n{STATUS} ")) else {
        return (printed(said), End::Failed("it gave no status".to_owned()));
    };
    let end = match status.trim().parse::<i32>() {
        // Killed by the watchdog.
        Ok(137) => End::TimedOut,
        Ok(code) => End::Exit(code),
        Err(_) => End::Failed("it gave no status".to_owned()),
    };
    (printed(output.as_bytes()), end)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// What the script for `command` says, run here by `shell`.
    fn run(shell: &str, command: &str, limit: u64) -> (String, End) {
        let script = script(
            &Place::of("/s/moonframe/chats/00000000000000000000000000000000/window-1").unwrap(),
            command,
            limit,
        );
        // Run here, in a folder there is.
        let script = script.replacen("cd \"$dir\"", "cd .", 1);
        let said = std::process::Command::new(shell)
            .arg("-c")
            .arg(script)
            .current_dir(std::env::temp_dir())
            .output()
            .unwrap();
        read(&said.stdout)
    }

    #[test]
    fn the_script_says_what_the_command_printed_and_how_it_ended() {
        assert_eq!(
            run("/bin/sh", "printf 'it''s here'; exit 2", 30),
            ("its here".to_owned(), End::Exit(2))
        );
    }

    #[test]
    fn a_command_past_its_time_ends_with_all_it_started() {
        let began = std::time::Instant::now();
        let (output, end) = run("/bin/sh", "echo up; sh -c 'sleep 30; true'; true", 1);
        assert_eq!((output.as_str(), end), ("up\n", End::TimedOut));
        // The grandchild held the output open until it too was killed.
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
    }

    #[test]
    fn only_the_end_of_much_output_is_kept() {
        let (output, end) = run("/bin/sh", "yes x | head -c 1000000; echo last", 30);
        assert_eq!((output.len(), end), (MAX_OUTPUT, End::Exit(0)));
        assert!(output.ends_with("x\nlast\n"));
    }
}
