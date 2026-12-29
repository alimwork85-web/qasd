//! Whole-disk file search for Windows: a fuzzy name index over every entry
//! on every fixed drive, kept live from change notifications. `Engine`
//! runs it in-process; the `qasd` binary wraps one in a daemon with a JSON-lines named pipe.
//!
//! A Windows port of fsearch (github.com/noahdunnagan/fsearch, MIT).

pub mod alloc;
pub mod apps;
pub mod calc;
pub mod clean;
pub mod config;
pub mod dupes;
mod engine;
mod fsevents;
pub mod index;
pub mod live;
pub mod mft;
pub mod natural;
pub mod picks;
pub mod pipe;
pub mod programs;
pub mod query;
pub mod settings;
pub mod space;
pub mod sys;
pub mod treemap;
pub mod usn;
pub mod walk;

pub use engine::{Engine, Found, Options, Status, default_dir, gated, has_full_disk_access, no_materialize};
pub use query::Query;
