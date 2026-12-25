//! The domain: posts and targets, groups, accounts and validation. Every function here is called by
//! an operation in `ops`; the web screens, the API and the CLI never reach the store directly.

pub mod accounts;
pub mod alerts;
pub mod auth;
pub mod checkup;
pub mod comments;
pub mod edits;
pub mod groups;
pub mod oauth;
pub mod posts;
pub mod queue;
pub mod time;
pub mod two_factor;
pub mod upload_links;
pub mod validation;
