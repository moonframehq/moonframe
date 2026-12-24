//! The `feeds` native provider: the RSS, Atom and JSON feeds the user
//! follows, for `use "feed-reader"` or a reader of an app's own.
//!
//! `app.feeds` is `{ available, error?, refreshing, unread, feeds, entries }`:
//! - `feeds`: `{ id, title, host, site?, unread, error? }`, by title. A
//!   feed's own address is never there: every mod reads `app`, and a private
//!   feed's address is its password.
//! - `entries`: `{ id, feed, title, excerpt, author?, time, read, starred }`,
//!   newest first, `time` in unix seconds: a share of the newest of each feed
//!   (so a quiet one always shows), and the starred.
//!
//! Messages, only from the mods in `[settings] writers` and what they draw, and
//! the components in `[settings] components` (`window-*/feed-reader`), each answered `{ reply = <its id, else the action>, action, ok, error? }`:
//! - `{ add = "<address>", id? }`: a feed's address, or a page that links to
//!   its feed. Answered with `feed`, its id.
//! - `{ followed = "<address>", id? }`: answered with `address`, and `feed` when
//!   one is followed there.
//! - `{ remove = "<feed>" }`, `{ refresh = true }`.
//! - `{ open = "<entry>", id? }`: marks it read, answered with `article`:
//!   `{ id, feed, title, author?, time, link?, html, text }`. `text` is for a
//!   build without `ui.html`.
//! - `{ unread = "<entry>" }`, `{ star = "<entry>", on = true | false }`.
//! - `{ read_all = true }`, or a feed's id.
//!
//! `[settings] minutes` is how often each feed is asked (30, at least 5). One
//! that fails is asked less and less often, up to once a day.
//!
//! Feeds and entries are kept in SQLite in the app's state folder. Everything
//! fetched is untrusted: only public addresses are reached ([`fetch`]), sizes
//! are capped, and an article is HTML for `ui.html`, which runs no script and
//! loads nothing.

// keep-sorted start
mod fetch;
mod parse;
mod provider;
mod store;
mod text;
mod worker;
// keep-sorted end

pub use provider::native;
