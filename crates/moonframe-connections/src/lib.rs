//! Connections: an account or a source of data an app is connected to, who
//! in the app may read it, and how the user is asked.
//!
//! It knows no window toolkit, no store and no network, so any app can use
//! it:
//!
//! - A [`Service`] is where connections come from: the calendars on this
//!   Mac, or a server that keeps its own accounts. It keeps their data, their
//!   sign-ins and its users' answers.
//! - [`Connections`] is the app's list of services. What shows them (a
//!   settings window, a card in a chat) reads and changes them through it,
//!   and hears of changes.
//! - A service that needs the user's yes calls [`Connections::ask`], and
//!   waits. The app says how it asks: a dialog ([`Connections::ask_through`])
//!   and, for its agents, a card where they talk ([`Connections::cards`]).
//!
//! ```
//! use moonframe_connections::{Act, Connection, Connections, Service, State};
//!
//! struct Mail;
//!
//! impl Service for Mail {
//!     fn connections(&self) -> Result<Vec<Connection>, String> {
//!         Ok(vec![Connection {
//!             account: Some("alex@example.com".into()),
//!             state: State::Connected,
//!             ..Connection::new("work", "mail", "Work mail")
//!         }])
//!     }
//!
//!     fn act(&self, _id: &str, _act: Act) -> Result<(), String> {
//!         Ok(())
//!     }
//! }
//!
//! let connections = Connections::default();
//! let added = connections.add("mail", Mail);
//! assert_eq!(connections.list()[0].connections.as_ref().unwrap()[0].title, "Work mail");
//! drop(added); // The service leaves the list.
//! assert!(connections.list().is_empty());
//! ```

// keep-sorted start
// keep-sorted start
mod ask;
mod connection;
mod service;
mod tools;
// keep-sorted end
// keep-sorted end

pub use {
    ask::{Cards, Open, Question},
    connection::{Act, Connection, Fact, Reader, State, Who},
    service::{Added, Connections, Listed, Service, Watching, shared},
    tools::{Permission, ToolAction, ToolRules, ToolSettings},
};
