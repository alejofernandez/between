//! Transport-independent session authorization and repository layout access.
#[cfg(unix)]
pub mod diff;
pub mod repository;
pub mod session;
