//! An HTTP client made of layers. A [`Layer`] is given each request on its way
//! out, passes it on (or answers it itself), and sees the answer on its way
//! back: the first in the list sees a request first and its answer last.
//!
//! ```
//! use moonframe_http::{Client, Error, Next, Pace, Request, Response};
//!
//! // Stands in for `moonframe_http::network(..)`.
//! let client = Client::new(|request: Request| {
//!     assert_eq!(request.headers["x-asks"], "moonframe");
//!     Ok(Response::new(200, "hello"))
//! });
//! client.push("pace", Pace::default());
//! // A function is a layer too.
//! client.push("name", |mut request: Request, next: Next| {
//!     request.headers.insert("x-asks", "moonframe".parse().map_err(|_| Error::Refused("no".into()))?);
//!     next.run(request)
//! });
//! let answer = client.send(Request::get("https://example.com/")).unwrap();
//! assert_eq!(answer.body, b"hello");
//! client.remove("pace");
//! ```
//!
//! Layers come and go while the app runs ([`Client::push`],
//! [`Client::insert_first`], [`Client::remove`]); a request on its way keeps
//! those it started with.
//!
//! **The token goes in last.** A client's [`Auth`] is not in that list: it is
//! given as the client is made, and runs after every layer, right before the
//! network. What a layer sees of who is asking is an [`Account`], a number that
//! says nothing, so none can log, store or pass on a token. A layer does see
//! what the service answers, which is private too: only an app's own Rust adds
//! one, never a mod.
//!
//! - [`Auth`] adds the token a [`Vault`] keeps for the request's `Account`, only
//!   to requests for the address that token is for.
//! - [`Pace`] sends nothing more to a service that said to wait, until then.
//! - `moonframe-http-cache` has a layer that keeps answers on disk and asks
//!   whether they changed.
//!
//! Sending waits for the answer: never on the main thread.

// keep-sorted start
mod auth;
mod client;
mod message;
mod network;
mod pace;
// keep-sorted end
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

pub use {
    auth::{Account, Auth, Credential, Signed, Vault},
    client::{Client, Layer, Next, Transport},
    message::{Error, Request, Response},
    network::{Limits, network},
    pace::Pace,
    ureq::http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, header},
};
