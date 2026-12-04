//! `EguiWindow` picking a renderer by itself: GL first, SDL's renderer if the
//! device has no usable GL. Run with `RENDERER=canvas` to force the fallback,
//! `RENDERER=blit` for the offscreen one. `ROTATION=1` to `3` turns the UI by
//! that many quarter turns clockwise.

use crate::common::UiExample;
use egui_sdl3::{EguiWindow, Renderer, Rotation};
use sdl3::event::Event;
use std::time::Duration;
mod common;

fn main() {
    let sdl = sdl3::init().unwrap();
    let video = sdl.video().unwrap();
    let mut event_pump = sdl.event_pump().unwrap();

    let order: &[Renderer] = match std::env::var("RENDERER").as_deref() {
        Ok("canvas") => &[Renderer::Canvas],
        Ok("blit") => &[Renderer::CanvasBlit],
        Ok("wgpu") => &[Renderer::Wgpu],
        _ => &Renderer::FALLBACK_CHAIN,
    };
    let mut egui = EguiWindow::new(
        &video,
        "Egui SDL3 Window",
        (800, 600),
        |builder| {
            builder.resizable().high_pixel_density();
        },
        order,
    )
    .expect("no renderer available");
    println!("running on {:?}", egui.renderer());
    if let Some(turns) = std::env::var("ROTATION").ok().and_then(|t| t.parse().ok()) {
        egui.set_rotation(Rotation::from_quarter_turns(turns));
    }

    let mut ui = UiExample::default();
    let frame_dur = Duration::from_secs_f64(1.0 / common::TARGET_FPS);
    while !ui.quit {
        for event in event_pump.poll_iter() {
            if matches!(event, Event::Quit { .. }) {
                ui.quit = true;
            }
            let _ = egui.on_event(&event);
        }
        egui.run(|ctx| ui.update(ctx));
        egui.paint(ui.color);
        std::thread::sleep(frame_dur);
    }

    egui.destroy();
}
