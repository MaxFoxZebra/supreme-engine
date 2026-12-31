//! CV Studio's core.
//!
//! Every request the app's interface makes comes through [`router::Router`],
//! and the tools of an AI client are built on the same modules. What has no
//! Rust equivalent (rendering with RenderCV, edits that keep a CV's comments,
//! PDF import) is asked of a Python worker ([`worker::Worker`]). The two talk
//! over a pipe, so the app needs no network port.

pub mod api;
pub mod applications;
pub mod backups;
pub mod claims;
pub mod clip;
pub mod csp;
pub mod desk;
pub mod diff;
pub mod documents;
pub mod drawing;
pub mod history;
pub mod languages;
pub mod letters;
pub mod library;
pub mod pages;
pub mod paths;
pub mod place;
pub mod prefs;
pub mod prep;
pub mod presence;
pub mod provenance;
pub mod py;
pub mod review;
pub mod router;
pub mod sample;
pub mod scans;
mod sheets;
pub mod tracker;
pub mod translations;
pub mod web;
pub mod worker;
pub mod workspace;
pub mod yaml;

pub use router::{Request, Response, Router};
pub use worker::{Ready, Worker, WorkerSpec};
