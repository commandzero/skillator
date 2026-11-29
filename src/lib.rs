pub mod acquisition;
pub mod app;
pub mod cli;
pub mod config;
pub mod domain;
// Atomic renames and no-follow symlink timestamps need platform APIs absent from std.
// Keep the unsafe exception private and confined to this module.
#[allow(unsafe_code)]
mod fs_safety;
pub mod git;
pub mod hooks;
pub mod library;
mod materialization;
pub mod reconcile;
mod remote;
mod skillsets;
pub mod target;
pub mod tui;

pub use cli::run;

mod library_update;
// POSIX signals and nonblocking pipe flags have no std equivalents.
// Keep signal installation, process-group cleanup, and descriptor access private.
#[allow(unsafe_code)]
mod update_process;
