use crate::common::UiExample;
use sdl3::event::{Event, WindowEvent};
use sdl3::pixels::Color;
use sdl3::render::Canvas;
use sdl3::video::Window;
use std::time::Duration;
mod common;

fn main() {
    let sdl = sdl3::init().unwrap();
    let mut event_pump = sdl.event_pump().unwrap();
    let mut app = App::new(&sdl);
    let frame_dur = Duration::from_secs_f64(1.0 / common::TARGET_FPS);

    while !app.ui.quit {
        for event in event_pump.poll_iter() {
            app.handle_event(&event);
        }

        app.update();
        std::thread::sleep(frame_dur);
    }

    app.shutdown();
}

struct App {
    canvas: Canvas<Window>,
    egui: egui_sdl3::EguiCanvas,
    ui: UiExample,
}

impl App {
    pub fn new(sdl: &sdl3::Sdl) -> Self {
        let video = sdl.video().unwrap();
        let window = video
            .window("Egui SDL3 Canvas", 800, 600)
            .resizable()
            .high_pixel_density()
            .build()
            .unwrap();
        let canvas = window.into_canvas();
        let egui = egui_sdl3::EguiCanvas::new(&canvas);

        Self {
            canvas,
            egui,
            ui: UiExample::default(),
        }
    }

    pub fn shutdown(&mut self) {
        self.egui.destroy();
    }

    pub fn handle_event(&mut self, event: &Event) {
        let resp = self.egui.on_event(&self.canvas, event);

        match event {
            Event::Quit { .. } => self.ui.quit = true,
            Event::Window {
                win_event: WindowEvent::CloseRequested,
                ..
            } if !resp.consumed => self.ui.quit = true,
            _ => {}
        }
    }

    pub fn update(&mut self) {
        self.egui.run(|ctx| self.ui.update(ctx));
        self.canvas.set_draw_color(to_sdl_color(self.ui.color));
        self.canvas.clear();
        self.egui.paint(&mut self.canvas);
        self.canvas.present();
    }
}

fn to_sdl_color(c: [f32; 4]) -> Color {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;

    Color::RGBA(ch(c[0]), ch(c[1]), ch(c[2]), ch(c[3]))
}
