//! Sendcast: a self-hosted post scheduler in one small binary, driven by people and agents alike.
//!
//! Module map (design decision 1): `core` holds posts, targets, groups, accounts and validation;
//! `store` is SQLite; `scheduler` publishes; `connectors` talk to platforms; `ops` is the one
//! operation registry behind `api` (HTTP), `cli` and `web`; `vault` seals secrets; `media` stores files.

pub mod analytics;
pub mod api;
pub mod app;
pub mod cli;
pub mod config;
pub mod connectors;
pub mod core;
pub mod error;
pub mod imagefit;
pub mod links;
pub mod logging;
pub mod mcp;
pub mod media;
pub mod ops;
pub mod scheduler;
pub mod server;
pub mod store;
#[doc(hidden)]
pub mod testing;
pub mod vault;
pub mod web;

pub use error::{Error, Problem, Result};

/// Compiles and runs every code sample of the connector authoring guide.
#[cfg(doctest)]
#[doc = include_str!("../docs/connectors/authoring.md")]
pub struct ConnectorAuthoringGuide;

/// Seconds since the Unix epoch.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// A random identifier with a readable prefix, such as `post_3f9a…`.
pub fn new_id(prefix: &str) -> String {
    use rand::RngCore;
    let mut b = [0u8; 10];
    rand::thread_rng().fill_bytes(&mut b);
    format!("{prefix}_{}", hex::encode(b))
}
