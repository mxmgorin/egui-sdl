//! # egui-sdl2
//!
//! Integration between [`egui`](https://github.com/emilk/egui) and
//! [`sdl2`](https://github.com/Rust-SDL2/rust-sdl2).
//!
//! ## Features
//! - Translate SDL2 events into [`egui`] events.
//! - Handle [`egui::PlatformOutput`] (clipboard, cursor updates, links).
//! - Render with the SDL2 software renderer via [`sdl2::render::Canvas`] (`canvas-backend` feature).
//! - Render with OpenGL via [`glow`] (`glow-backend` feature).
//! - Render with WebGPU via [`wgpu`](https://github.com/gfx-rs/wgpu) (`wgpu-backend` feature).
//! - Or let [`EguiWindow`] pick: it walks a list of renderers and keeps the
//!   first the device actually supports.
//!
//! ## Usage
//! ```no_run
//! // Create SDL2 window and canvas:
//! let sdl = sdl2::init().unwrap();
//! let video = sdl.video().unwrap();
//! let window = video.window("Egui SDL2 Canvas", 800, 600).build().unwrap();
//! let mut canvas = window.into_canvas().build().unwrap();
//! // Create egui renderer; the canvas stays yours:
//! let mut egui = egui_sdl2::EguiCanvas::new(&canvas);
//! let mut event_pump = sdl.event_pump().unwrap();
//! loop {
//!    // Feed SDL2 events into egui:
//!    for event in event_pump.poll_iter() {
//!        egui.on_event(&canvas, &event);
//!    }
//!    // Call `run` + `paint` each frame, over anything you drew yourself:
//!    egui.run(|ctx: &egui::Context| {});
//!    canvas.clear();
//!    egui.paint(&mut canvas);
//!    canvas.present();
//!    std::thread::sleep(std::time::Duration::from_secs_f64(1.0 / 60.0));
//!}
//! ```

pub use egui;
#[cfg(feature = "glow-backend")]
pub use egui_glow;
pub use sdl2;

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
