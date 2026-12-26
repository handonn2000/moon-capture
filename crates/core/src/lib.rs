//! The rules of MoonCapture that need no operating system.
//!
//! Everything that can be decided without calling macOS or a speech model is decided here,
//! because this crate can be tested on any machine. See `docs/plan.md`, section 4.

pub mod assembler;
pub mod audio;
pub mod disk;
pub mod event;
pub mod files;
pub mod format;
pub mod frame_grid;
pub mod helper;
pub mod journal;
pub mod locale;
pub mod naming;
pub mod paths;
pub mod recording;
pub mod session;
pub mod settings;
pub mod spool;
pub mod supply;
pub mod time;
pub mod timeline;
pub mod transcript;
pub mod ui;
pub mod update;
pub mod video;
