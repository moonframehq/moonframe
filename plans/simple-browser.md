# A browser you and the agent share, in Simple

Status (2026-12-28): step 1, [moonkit#5](https://github.com/moonframehq/moonkit/pull/5),
is merged, and step 2, the macOS page, is written. The looks were drawn first:
`design/simple-browser/mockups.luau`. The person picked C, "Stage and steps",
with Sheprd's annotations, drawn together as E, "C with notes".

A page beside the chat that both use: the agent opens, reads, clicks and types
in it with its own pointer, each step keeps a picture, and you point at what
you want changed and send notes. The idea is
[pi-roam-browser](https://github.com/badlogic/pi-roam-browser)'s. A browser MCP
(Playwright, in Settings > Connections) gives the agent a browser of its own;
this is one page for two.

## Decisions

| Question | Decision |
| --- | --- |
| Layout | C: the page leads, the chat is beside it, a row of steps under the page. |
| Feedback | As in Sheprd: element, text selection, region, or whole page; nothing reaches the agent until Send. |
| Platforms | macOS first; Windows and Linux behind the same Rust traits, ported from Sheprd. |

Proposed here, to correct if wrong:

- **Notes are written beside the page, never over it.** On Windows and Linux the
  page lies above the window's drawing, so a popover would hide it. The page
  can't read them there either.
- **The system's web engine**, not a bundled Chromium.
- **A profile of its own**, apart from the sign-ins `ui.browser` pages share.
- **No tool that runs any JavaScript** at first, no uploads or downloads, and no
  browser on another computer.

## What Sheprd has, and what it lacks

In `herdr-gpui`, `crates/sheprd-gpui/src/browser` (Apache-2.0):

| Part | File | Use here |
| --- | --- | --- |
| Picker: element, selection, region, numbered marks | `annotate.js` | In `moonkit-page`, renamed. |
| Reading what it posts, as untrusted input; the prompt | `annotate.rs` | In `moonkit-page`. |
| Notes panel | `annotate_view/` | Its behaviour; drawn in Luau here. |
| Screenshots | `snapshot/macos.rs`, `snapshot/linux.rs` | Copy. **None for Windows.** |
| Linux on X11 and XWayland | `linux.rs`, `docs/linux-browser-plan.md` | Copy: GTK setup, bounded event pump, XCB to Xlib handle, safe drop. |
| Windows build outside GPUI's borrow | `building.rs` | Moonframe already does this (`browser/native.rs`). |

Two things are new, as Sheprd only shows pages and never drives them:

- **Traits.** Sheprd picks a platform with `cfg` in each function. Here the
  differences sit behind the trait below.
- **Acting on a page**: reading it as elements, clicking, typing, waiting.

Moltis (`crates/browser`, MIT) has the other half: `snapshot.rs` reads a page as
numbered elements an agent can use, over CDP.

## What is shared, and where

Agreed 2026-12-27: the common ground goes in Moonkit, for Sheprd, Moonframe and
Moltis, and what draws is a generic Moonframe component, not Simple's own.

| Where | What |
| --- | --- |
| `moonkit-page` | The scripts that run in a page, the types that read their answers, the picker, the notes and their prompt, and the `Page` trait. No UI, no web view. |
| `crates/moonframe-shared-page` | `Page` for each platform's web view, with no window of its own, so its tests run on real pages in seconds. |
| `crates/moonframe/src/browser/` | Building pages, profiles (`profile.rs`), and a `ui.browser` page as a `Page` (`shared.rs`). |
| `app/components/shared-page.luau` | Layout C, the toolbar, the steps and the notes, for any app or mod. |
| `examples/plugins/browser` | The plugin: the component placed in Simple, and the agent's tools. |

Sheprd and Moltis delete their copies when they adopt the crate: Moonkit's
`PLAN.md` says how.

## The trait

```rust
/// One live page. Every call returns at once; `done` is called once, later, on
/// the thread that asked, also when the page goes away.
pub trait Page {
    fn abilities(&self) -> Abilities;
    fn evaluate(&self, script: &str, done: Done<String>);
    fn capture(&self, area: Option<Rect>, done: Done<Vec<u8>>); // PNG
}

/// What a page can do here, so an app offers nothing else.
pub struct Abilities {
    pub pictures: bool,
    pub scripts: Scripts, // Isolated, or Shared with the page's own
}
```

Reading and acting are the same scripts everywhere, so they are not in the trait:
`Reader::read()` and `Action::Click.on(id)` each give a `Call`, a script and how
to read its answer. Moltis is async and runs a `Call` itself, with no trait.

Building a page and its profile stays in Moonframe, behind a trait of its own
(`Engine`), as it needs the app's window. Real clicks are to be added to `Page`
with Windows, the first platform that can send them.

`Done<T>` is a boxed `FnOnce(Result<T, moonkit_page::Error>)`. Every call has a time limit,
and a page that goes away answers its calls with an error.

| | macOS | Windows | Linux X11, XWayland | Linux Wayland |
| --- | --- | --- | --- | --- |
| Engine | WKWebView | WebView2 | WebKitGTK | none in a window |
| Page in the window | yes, today | yes, today | port from Sheprd | opens in the system's browser |
| Screenshot | done, a hidden page's too | new: `CapturePreview` | port | no |
| Isolated scripts | done: `WKContentWorld` | through DevTools calls | script worlds | no |
| Trusted input | no: DOM events | through DevTools calls | no: DOM events | no |
| Own profile | data store by identifier (macOS 14; before, kept while open) | own data folder | own data folder | no |
| Drawing over the page | yes | hides the page | hides the page | n/a |

The Windows and Linux rows marked new or port are to be proved on a real machine,
not read off this table. On Wayland the agent can't use the page, and Simple says
so and offers XWayland, as Sheprd does.

## What the plugin needs from the host

0. **Actions and profiles.** Moonkit prevents a timed-out click from running
   later. On Windows, a page with a different profile waits until the first
   is off screen (`browser/apart.rs`). Concurrent profiles still need testing
   on Windows. On macOS, each mod can keep up to eight profiles. Removing a
   plugin signs out profiles belonging only to its mods.
1. **Working a page** (written): `app:page` goes to an address and back, reads, clicks, fills, presses, scrolls,
   takes a picture and pauses, in a `ui.browser` with a `profile`, under a new
   permission, `pages.control`. Without it, any plugin could read a page you are
   signed in to.
2. **Pictures in answers** (written): `app:answer` takes the path of a picture
   `app:page` took for that mod, never bytes or another file from Luau.
3. **A place for C.** The panel stops at 640 px. The page goes where the chat's
   own window goes (written): the region `stage`, for the chats a plugin names on
   `simple/stage`.
4. **Notes in the message box.** `app:suggest` takes 500 characters. Add an
   attachment the host writes from its own `Note`s: the prompt and the pictures.

## The agent's tools

`open`, `read`, `click`, `fill`, `press`, `scroll`, `wait`, `screenshot` and `back`:
each chat has one page, so there are no tabs. `read` lists the visible text and the elements that can be used, each with
a short id that lasts until the page changes. `click` and `fill` name an id, so a
stale one is refused instead of hitting something else.

**Pause agent** is enforced in the host, not in Luau: while paused every call is
refused, and an answer still on its way is dropped.

## Steps

Each is a pull request of its own.

1. **`moonkit-page`**, in Moonkit, tested in Chromium and WebKit.
2. **The macOS page.** `Page` for today's `browser/native.rs`; scripts in a world
   of their own, pictures, and `ui.browser { profile = "name" }`. A page without
   a `profile` is as before.
3. **The component and the plugin**, once the host can work a page (`app:page`,
   written). Layout C, the tools, the agent's pointer, Pause, the row of
   steps (written: `shared-page` and `examples/plugins/browser`).
4. **Notes.** The picker and the list in the message box. The picker posts through
   `window.ipc`, which wry gives only the page's own world: give ours a message
   handler of its own, which the page then can't post to either.
5. **Windows.** The missing screenshot, isolated scripts and input.
6. **Linux.** Sheprd's X11 and XWayland pages; Wayland's fallback.
7. **Screen sizes, console and network errors.**

1 to 4 make it useful on a Mac. 5 and 6 don't depend on each other.

## Speed

- No call waits on the main thread. Pictures are scaled and encoded off it.
- Steps keep small pictures, at most 50 in a chat, and are taken after an action,
  never on a timer.
- Linux needs GTK's events pumped: only while a page exists, at most 64 events a
  turn, measured against 8.33 ms. An idle window must still draw no frames.
- Step 2 states `just tabbench` before and after, as it touches `ui.browser`.

## Risks

- **Pages lie to the agent.** What it reads is data; the tools say so, as Sheprd's
  prompt does.
- **Signed-in sites.** The agent can act as you there. Hence the own profile, Pause
  and the permission.
- **DOM events aren't real clicks.** Some sites ignore them on macOS and Linux.
  `Abilities` says so, and the agent is told when a click changed nothing.
- **Passwords in pictures and reads.** `read` never gives a password field's value.
