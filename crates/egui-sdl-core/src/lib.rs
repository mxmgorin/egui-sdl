//! # egui-sdl-core
//!
//! The SDL-version-independent part of an [`egui`] integration for SDL. A binding
//! for one SDL version translates its events into calls on [`State`] and drives
//! painting with the helpers here.
//!
//! - [`State`] turns plain input (positions in pixels, egui keys and buttons)
//!   into [`egui::RawInput`], and applies [`egui::PlatformOutput`] through the
//!   binding's [`Platform`].
//! - [`EguiRunOutput`] runs one egui frame against any [`Integration`] and holds
//!   what it produced until a painter takes it.
//! - [`Rotation`] presents the UI at a quarter turn to the window; [`State`]
//!   maps input back through it.
//! - [`canvas`] holds the geometry and pixel work of painting egui through
//!   SDL's 2D renderer.
//! - `wgpu` (feature `wgpu`) is a wgpu painter for any window with raw handles.
//!
//! Coordinate contract: the binding passes positions in drawable pixels, the
//! drawable size, and the native pixels-per-point (drawable pixels per window
//! unit, before egui's zoom); [`State`] converts to egui points.

pub use egui;

pub mod canvas;
pub mod rotation;
mod run_output;
mod state;
#[cfg(feature = "wgpu")]
pub mod wgpu;

pub use rotation::Rotation;
pub use run_output::{EguiRunOutput, Integration};
pub use state::{modifiers, EventResponse, Platform, State, Touch};
