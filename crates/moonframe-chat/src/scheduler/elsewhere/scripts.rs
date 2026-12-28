//! What runs on the other computer: `/bin/sh` scripts that look what it is,
//! put the scheduler there and take it away again.
//!
//! `~/.local/share/moonframe/schedulers/<key>/` holds all of it: the program
//! and, in `state`, its database and socket. The key is this app's own for
//! that computer, so two of the user's computers never share, or remove, one
//! another's. It runs as a user service, and nothing needs an administrator.

use {super::program::Target, sheprd_client::shell_quote};

/// The base folder, the program and the service's name, and `stop`, which ends
/// the service where it runs, and the script where that fails: what still runs
/// is neither replaced nor deleted.
fn names(key: &str) -> String {
    format!(
        "umask 077
folder=.local/share/moonframe/schedulers/{key}
base=\"$HOME/$folder\"
bin=\"$base/moonframe-schedulerd\"
unit=moonframe-scheduler-{key}.service
units=\"${{XDG_CONFIG_HOME:-$HOME/.config}}/systemd/user\"
label=dev.moonframe.scheduler.{key}
plist=\"$HOME/Library/LaunchAgents/$label.plist\"
system=\"$(uname -s)\"
if [ \"$system\" = Linux ] && [ -z \"$XDG_RUNTIME_DIR\" ]; then
  export XDG_RUNTIME_DIR=\"/run/user/$(id -u)\"
fi
stop() {{
  if [ \"$system\" = Darwin ]; then
    launchctl bootout \"gui/$(id -u)/$label\" 2>/dev/null
    launchctl bootout \"user/$(id -u)/$label\" 2>/dev/null
    tries=0
    while launchctl print \"gui/$(id -u)/$label\" >/dev/null 2>&1 ||
      launchctl print \"user/$(id -u)/$label\" >/dev/null 2>&1; do
      if [ $tries -ge 50 ]; then echo 'the scheduler could not be stopped' >&2; exit 1; fi
      tries=$((tries + 1))
      sleep 0.2
    done
  elif [ -f \"$units/$unit\" ]; then
    systemctl --user stop \"$unit\"
    case \"$(systemctl --user show -p ActiveState --value \"$unit\")\" in
      inactive|failed) ;;
      *) echo 'the scheduler could not be stopped' >&2; exit 1 ;;
    esac
  fi
}}
"
    )
}

/// Says what the computer is, on a line for each thing.
pub(super) fn look() -> String {
    // The search for the chat program ends its shell where there is none.
    format!(
        "echo \"system $(uname -s)\"
echo \"machine $(uname -m)\"
if [ \"$(uname -s)\" = Darwin ]; then echo services
else
  [ -n \"$XDG_RUNTIME_DIR\" ] || export XDG_RUNTIME_DIR=\"/run/user/$(id -u)\"
  if systemctl --user show-environment >/dev/null 2>&1; then echo services; fi
fi
if ( {} ) >/dev/null 2>&1; then echo chats; fi
exit 0
",
        crate::remote::probe()
    )
}

/// Puts the program it reads there, `size` bytes that hash to `sum`, and has
/// it run from now on. Nothing there changes before the copy is whole and
/// runs. `fresh` starts with no schedules, as its credential is not known
/// here; the new one is the line `token`.
pub(super) fn install(key: &str, target: Target, size: usize, sum: &str, fresh: bool) -> String {
    let start = if target.is_mac() {
        START_MAC
    } else {
        START_LINUX
    };
    format!(
        "{names}mkdir -p \"$base\" || exit 1
new=\"$base/new.$$\"
trap 'rm -f \"$new\"' EXIT
trap 'exit 1' HUP INT TERM
cat >\"$new\" || exit 1
echo 'step verify'
[ \"$(wc -c <\"$new\" | tr -d ' ')\" = {size} ] || {{ echo 'the copy did not arrive whole' >&2; exit 1; }}
if command -v sha256sum >/dev/null 2>&1; then sum=\"$(sha256sum <\"$new\")\"
else sum=\"$(shasum -a 256 <\"$new\")\"; fi
[ \"${{sum%% *}}\" = {sum} ] || {{ echo 'the copy was damaged on the way' >&2; exit 1; }}
chmod 700 \"$new\" || exit 1
\"$new\" --version >/dev/null || {{ echo 'the scheduler does not run on this computer' >&2; exit 1; }}
echo 'step start'
stop
mv -f \"$new\" \"$bin\" || exit 1
{fresh}[ -d \"$base/state\" ] || {{
  token=\"$(\"$bin\" init \"$base/state\")\" || exit 1
  echo \"token $token\"
}}
rm -f \"$base/state/s\"
{start}tries=0
until [ -S \"$base/state/s\" ]; do
  if [ $tries -ge 75 ]; then echo 'the scheduler did not start' >&2; exit 1; fi
  tries=$((tries + 1))
  sleep 0.2
done
echo done
",
        names = names(key),
        sum = shell_quote(sum),
        fresh = if fresh { "rm -rf \"$base/state\"\n" } else { "" },
    )
}

/// `%h` is the home folder, so no path of the user's has to be quoted.
/// Lingering keeps the user's services after they log out, and starts them
/// with the computer; most systems let users turn it on for themselves.
const START_LINUX: &str = "mkdir -p \"$units\" || exit 1
cat >\"$units/$unit\" <<EOF || exit 1
[Unit]
Description=Moonframe scheduler

[Service]
ExecStart=%h/$folder/moonframe-schedulerd serve %h/$folder/state
Restart=always
RestartSec=5
UMask=0077

[Install]
WantedBy=default.target
EOF
systemctl --user daemon-reload || exit 1
systemctl --user --quiet enable \"$unit\" || exit 1
systemctl --user restart \"$unit\" || exit 1
loginctl --no-ask-password enable-linger >/dev/null 2>&1 </dev/null
if [ \"$(loginctl show-user \"$(id -un)\" -p Linger --value 2>/dev/null)\" = yes ]; then echo stays; fi
";

/// A launch agent of the user's: it starts as they log in. `bootout` ends the
/// old one a moment after it returns, and `bootstrap` fails until then.
const START_MAC: &str = "xml() { printf '%s' \"$1\" | sed -e 's/&/\\&amp;/g' -e 's/</\\&lt;/g' -e 's/>/\\&gt;/g'; }
mkdir -p \"$HOME/Library/LaunchAgents\" || exit 1
cat >\"$plist\" <<EOF || exit 1
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<plist version=\"1.0\">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key>
  <array><string>$(xml \"$bin\")</string><string>serve</string><string>$(xml \"$base/state\")</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>ThrottleInterval</key><integer>10</integer>
</dict>
</plist>
EOF
tries=0
until launchctl bootstrap \"gui/$(id -u)\" \"$plist\" 2>/dev/null ||
  launchctl bootstrap \"user/$(id -u)\" \"$plist\" 2>/dev/null; do
  if [ $tries -ge 25 ]; then echo 'macOS did not start the scheduler' >&2; exit 1; fi
  tries=$((tries + 1))
  sleep 0.2
done
echo stays
";

/// Ends the service and deletes its folder, schedules and all. Lingering
/// stays, as other services may count on it.
pub(super) fn remove(key: &str) -> String {
    format!(
        "{}stop
if [ \"$system\" = Darwin ]; then rm -f \"$plist\"
elif [ -f \"$units/$unit\" ]; then
  systemctl --user --quiet disable \"$unit\"
  rm -f \"$units/$unit\"
  systemctl --user daemon-reload
fi
rm -rf \"$base\" || exit 1
echo done
",
        names(key)
    )
}
