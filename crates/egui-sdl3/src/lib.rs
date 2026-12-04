//! # egui-sdl3
//!
//! Integration between [`egui`](https://github.com/emilk/egui) and
//! [`sdl3`](https://github.com/vhspace/sdl3-rs).
//!
//! ## Features
//! - Translate SDL3 events into [`egui`] events.
//! - Handle [`egui::PlatformOutput`] (clipboard, primary selection, cursor
//!   updates, text input and IME placement, links).
//! - Render with SDL3's 2D renderer via [`sdl3::render::Canvas`] (`canvas-backend` feature).
//! - Render with OpenGL via [`glow`] (`glow-backend` feature).
//! - Render with WebGPU via [`wgpu`](https://github.com/gfx-rs/wgpu) (`wgpu-backend` feature).
//! - Or let [`EguiWindow`] pick: it walks a list of renderers and keeps the
//!   first the device supports.
//!
//! ## Usage
//! ```no_run
//! # use egui_sdl3::egui_glow::glow;
//! // Create an SDL3 window with a current GL context:
//! let sdl = sdl3::init().unwrap();
//! let video = sdl.video().unwrap();
//! let window = video.window("Egui SDL3", 800, 600).opengl().build().unwrap();
//! let gl_context = window.gl_create_context().unwrap();
//! window.gl_make_current(&gl_context).unwrap();
//! let gl = std::sync::Arc::new(unsafe {
//!     glow::Context::from_loader_function(|name| {
//!         video
//!             .gl_get_proc_address(name)
//!             .map_or(std::ptr::null(), |f| f as *const std::ffi::c_void)
//!     })
//! });
//! let mut egui = egui_sdl3::EguiGlow::new(&window, gl, None, false);
//! let mut event_pump = sdl.event_pump().unwrap();
//! loop {
//!     // Feed SDL3 events into egui:
//!     for event in event_pump.poll_iter() {
//!         egui.on_event(&window, &event);
//!     }
//!     // Call `run` + `paint` each frame:
//!     egui.run(|ctx: &egui::Context| {});
//!     egui.clear([0.1, 0.1, 0.1, 1.0]);
//!     egui.paint();
//!     window.gl_swap_window();
//! }
//! ```

pub use egui;
#[cfg(feature = "glow-backend")]
pub use egui_glow;
pub use sdl3;

#[cfg(feature = "canvas-backend")]
pub mod canvas;
#[cfg(feature = "glow-backend")]
pub mod glow;
pub mod state;
#[cfg(feature = "wgpu-backend")]
pub mod wgpu;
#[cfg(any(
    feature = "glow-backend",
    feature = "canvas-backend",
    feature = "wgpu-backend"
))]
pub mod window;

#[cfg(feature = "canvas-backend")]
pub use canvas::EguiCanvas;
pub use egui_sdl_core::rotation;
pub use egui_sdl_core::{EguiRunOutput, Rotation};
#[cfg(feature = "glow-backend")]
pub use glow::*;
pub use state::*;
#[cfg(feature = "wgpu-backend")]
pub use wgpu::EguiWgpu;
#[cfg(any(
    feature = "glow-backend",
    feature = "canvas-backend",
    feature = "wgpu-backend"
))]
pub use window::{EguiWindow, Renderer};
