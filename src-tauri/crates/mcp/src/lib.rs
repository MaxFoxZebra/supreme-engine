//! CV Studio for AI clients, over the Model Context Protocol.
//!
//! A client (Claude, ChatGPT, Gemini and others) starts this program and
//! speaks to it over its stdin and stdout. It works on the same files as the
//! app, through the same core. The Python worker is started when something
//! needs it: drawing a page, or changing a CV and keeping its comments.

pub mod documents;
pub mod jobs;
pub mod pages;
pub mod protocol;
pub mod resources;
pub mod schema;
pub mod session;
pub mod skills;
pub mod studio;
pub mod tools;
pub mod views;
pub mod words;
