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
    let script = script(&goal.place, command);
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

fn script(place: &Place, command: &str) -> String {
    let lines = place.lines();
    let command = shell_quote(command);
    // `timeout` is not on every computer, so a watchdog of its own.
    format!(
        "{lines}cd \"$dir\" || exit 1
out=$(mktemp) || exit 1
/bin/sh -c {command} >\"$out\" 2>&1 </dev/null &
run=$!
(sleep {TIMEOUT_SECS}; pkill -P $run; kill -9 $run) >/dev/null 2>&1 </dev/null &
dog=$!
wait $run
status=$?
kill $dog 2>/dev/null
tail -c {MAX_OUTPUT} \"$out\"
rm -f \"$out\"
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

    #[test]
    fn the_script_says_what_the_command_printed_and_how_it_ended() {
        let folder = std::env::temp_dir();
        let script = script(
            &Place::of("/s/moonframe/chats/00000000000000000000000000000000/window-1").unwrap(),
            "printf 'it''s here'; exit 2",
        );
        // Run here, in a folder there is.
        let script = script.replacen("cd \"$dir\"", "cd .", 1);
        let said = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .current_dir(folder)
            .output()
            .unwrap();
        assert_eq!(read(&said.stdout), ("its here".to_owned(), End::Exit(2)));
    }
}
