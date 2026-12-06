//! Command-line interface and command runners for `vd-cli`.

pub mod cli;
pub mod commands;

pub use cli::{CaptureArgs, Cli, Commands, InspectArgs, default_capture_path, format_notification};
pub use commands::{run_capture, run_command, run_from_env, run_inspect};
