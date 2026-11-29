//! # egui-sdl-core
//!
//! The SDL-version-independent part of an [`egui`] integration for SDL. A binding
//! for one SDL version drives painting with the helpers here.
//!
//! - [`Rotation`] presents the UI at a quarter turn to the window.
//! - [`canvas`] holds the geometry and pixel work of painting egui through
//!   SDL's 2D renderer.
//! - `wgpu` (feature `wgpu`) is a wgpu painter for any window with raw handles.

pub use egui;

pub mod canvas;
pub mod rotation;
#[cfg(feature = "wgpu")]
pub mod wgpu;

pub use rotation::Rotation;
