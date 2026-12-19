//! DeepSeek Price Clock for macOS.
//!
//! The pricing rules and the card model are plain Rust and tested on any
//! platform; the menu bar app lives in `main.rs` and is compiled only on macOS.

pub mod model;
pub mod pricing;
pub mod update;
