//! # egui-sdl-core
//!
//! The SDL-version-independent part of an [`egui`] integration for SDL. A binding
//! for one SDL version drives painting with the helpers here.
//!
//! - [`Rotation`] presents the UI at a quarter turn to the window.
//! - [`canvas`] holds the geometry and pixel work of painting egui through
//!   SDL's 2D renderer.

pub use egui;

pub mod canvas;
pub mod rotation;

pub use rotation::Rotation;
