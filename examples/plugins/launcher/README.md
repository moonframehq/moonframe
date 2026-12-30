# Launcher

Enable **Launcher** in Simple’s Plugins window or approve `bundled/launcher`.
The guarded activity opens with an empty search box. Type an app name or
choose **Browse installed apps** to load the desktop list. **Refresh** clears
the search and scans again.

- Try initials like `vsc`, a word prefix, several words in any order or
  letters in sequence. Exact names and prefixes come first.
- Use ↑ and ↓ to select, Return to open, Page Up and Page Down to browse,
  and Esc to clear the search. Click an app or press ⌘1–8 on Mac or Ctrl+1–8
  elsewhere to open a visible result. While waiting for results, Return
  does nothing. Press again when the app you want is visible.
- Pin up to four apps to the top of an empty search. The next rows include
  recently opened apps. **Clear recents** keeps pins. Both lists live in
  memory for this window’s provider session. They reset on restart.
- Type `(48 + 12) × 1.5` or `= 80 * 25%`. Arithmetic supports parentheses,
  decimals, signs, `+ - * / ^`, `× ÷` and postfix percent. Return uses the
  result in the field. **Copy result** writes it to the clipboard on click.
- In builds with hotkeys, **Enable global shortcut** asks for Ctrl Shift
  Space while the activity is mounted. Pressing it brings Simple forward
  and focuses search. **Disable global shortcut** gives it back. Registration
  can fail if another app holds it or the desktop lacks support, including
  Wayland. The host delivers presses to the front Simple window. Keep
  Launcher open there. No shortcut is requested on startup or reload.

## Desktop access and privacy

The on-demand native `launcher_apps` provider uses GIO’s visible installed
apps on Linux, application bundles in standard Applications folders and
Finder on macOS, and installed Start menu shortcuts on Windows. Windows
includes only `.lnk` entries, which can include tools and uninstallers.
GIO, NSWorkspace and ShellExecuteW handle activation with their installed
defaults. Missing GIO leaves the calculator usable.

Only `launcher#shown` in the requesting window receives results. The native
worker keeps the desktop identifiers and paths. Search replies include up
to eight display names and single-use handles. Launch and pin require a
handle from the current page. A refresh invalidates outstanding handles
across windows. The provider refuses extra fields, including commands,
paths and arguments. It keeps at most 16 window sessions, each with up to
eight recent apps. No usage tracking outside Launcher, clipboard reading,
query history, shared app publication or agent commands are enabled.

Search and arithmetic input is limited to 256 UTF-8 bytes. Calculations run
locally in the activity without code evaluation. Results use floating-point
arithmetic and display up to 12 significant digits.

## Tests

Run `just test-plugins launcher` for the UI fixtures. The Rust tests named
`simple_launcher` in `moonframe-core` exercise the mounted activity’s input
bindings, controls and hotkey requests. The `launcher_apps` tests in
`moonframe` cover private delivery, desktop discovery fixtures, ranking
and fake launch callbacks. The ignored release benchmarks are
`launcher_input_cost` and `launcher_search_cost`. Tests never open an app
or register a real global shortcut.
