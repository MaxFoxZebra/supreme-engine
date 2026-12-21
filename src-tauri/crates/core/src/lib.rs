//! CV Studio's core.
//!
//! Every request the app's interface makes comes through [`router::Router`].
//! Routes the core owns are answered in Rust; the rest go to the Python
//! worker ([`worker::Worker`]), which keeps what has no Rust equivalent:
//! rendering with RenderCV, comment-preserving CV edits, PDF import. The two
//! talk over a pipe, so the app needs no network port.

pub mod api;
pub mod csp;
pub mod paths;
pub mod prefs;
mod py;
pub mod router;
pub mod tracker;
pub mod worker;
pub mod yaml;

pub use router::{Request, Response, Router};
pub use worker::{Ready, Worker, WorkerSpec};
