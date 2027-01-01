//! Runs the tests that need a real Windows PC, after its owner has approved them. See README.md.
//! It is a library only so that examples/local.rs can run a test without the approval, for the development of this
//! program itself.

pub mod build;
pub mod job;
#[cfg(windows)]
pub mod session;
#[cfg(windows)]
pub mod windows;
