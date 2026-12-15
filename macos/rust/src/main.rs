//! DeepSeek Price Clock for macOS.
//!
//! A native menu bar app: a tinted whale that opens the same price card the
//! GNOME extension and Windows tray clock show, drawn with AppKit/CoreGraphics.
//! The pricing rules and card model live in the library crate, so they are
//! tested on any platform; this file and `macos.rs`/`draw.rs` are compiled only
//! on macOS.

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!(
        "The macOS menu bar clock only runs on macOS. Its pricing rules and card \
         model are pure Rust, so `cargo test --lib` works here."
    );
}

#[cfg(target_os = "macos")]
mod draw;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}
