use egui::ViewportId;
use egui_wgpu::wgpu::TextureFormat;
use egui_wgpu::{RenderState, WgpuConfiguration, WgpuError};
use std::num::NonZeroU32;

/// Everything you need to paint egui with [`wgpu`](https://docs.rs/wgpu) on [`sdl3`].
pub struct Painter {
    inner: egui_sdl_core::wgpu::Painter,
}

impl Painter {
    /// Manages [`wgpu`](https://docs.rs/wgpu) state, including surface state, required to render egui.
    ///
    /// Device selection is deferred until the first [`Self::set_window`].
    pub async fn new(
        context: egui::Context,
        configuration: WgpuConfiguration,
        msaa_samples: u32,
        depth_format: Option<TextureFormat>,
        support_transparent_backbuffer: bool,
        dithering: bool,
    ) -> Self {
        let inner = egui_sdl_core::wgpu::Painter::new(
            context,
            configuration,
            msaa_samples,
            depth_format,
            support_transparent_backbuffer,
            dithering,
        )
        .await;
        Self { inner }
    }

    /// Get the [`RenderState`].
    ///
    /// Will return [`None`] if the render state has not been initialized yet.
    pub fn render_state(&self) -> Option<RenderState> {
        self.inner.render_state()
    }

    /// Points the painter at `window` without taking ownership of it.
    /// # Safety
    /// `window` must stay alive for as long as it is set.
    pub async unsafe fn set_window(
        &mut self,
        viewport_id: ViewportId,
        window: &sdl3::video::Window,
    ) -> Result<(), WgpuError> {
        unsafe {
            self.inner
                .set_window(viewport_id, window, window.size_in_pixels())
                .await
        }
    }

    /// Returns the maximum texture dimension, known once [`Self::set_window`] has run.
    pub fn max_texture_side(&self) -> Option<usize> {
        self.inner.max_texture_side()
    }

    pub fn on_window_resized(
        &mut self,
        viewport_id: ViewportId,
        width_in_pixels: NonZeroU32,
        height_in_pixels: NonZeroU32,
    ) {
        self.inner
            .on_window_resized(viewport_id, width_in_pixels, height_in_pixels);
    }

    /// Returns the approximate number of seconds spent on vsync-waiting (if any).
    ///
    /// If `capture_data` isn't empty, a screenshot is captured and handed to each callback.
    pub fn paint_and_update_textures(
        &mut self,
        viewport_id: ViewportId,
        pixels_per_point: f32,
        clear_color: [f32; 4],
        clipped_primitives: &[egui::ClippedPrimitive],
        // Drained: egui 0.36 asserts on drop that every delta was handled.
        textures_delta: &mut egui::TexturesDelta,
        capture_data: Vec<egui::ScreenshotCallback>,
    ) -> f32 {
        self.inner.paint_and_update_textures(
            viewport_id,
            pixels_per_point,
            clear_color,
            clipped_primitives,
            textures_delta,
            capture_data,
        )
    }
}
