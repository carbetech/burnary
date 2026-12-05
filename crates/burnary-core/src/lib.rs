//! Core library of Burnary.

pub mod collect;
pub mod model;
pub mod store;

/// Version of Burnary, shared by every front end.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
