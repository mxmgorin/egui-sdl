//! Canvas backend for egui-sdl3.
//!
//! This module provides [`Painter`], which paints egui through an SDL3
//! [`Canvas`]: a window's, or a surface's when the app draws offscreen. The
//! geometry (quad blits, pixel snapping, feather hues) comes from
//! [`egui_sdl_core::canvas`]; this module makes the SDL calls.

use egui::epaint::{ImageDelta, Primitive};
use egui::{ClippedPrimitive, ImageData, TexturesDelta};
use egui_sdl_core::canvas::{self as core, Blit, MeshPiece, BYTES_PER_PIXEL};
use sdl3::pixels::PixelFormat;
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Canvas, RenderTarget, ScaleMode, Texture, TextureCreator};
use sdl3::surface::{Surface, SurfaceContext};
use sdl3::sys::pixels::SDL_FColor;
use sdl3::sys::rect::{SDL_FPoint, SDL_FRect};
use sdl3::sys::render::{SDL_Texture, SDL_Vertex};
use sdl3::video::{Window, WindowContext};
use std::collections::HashMap;
use std::os::raw::c_int;

/// The format egui's own pixels are already in: an upload into it is a copy.
#[cfg(target_endian = "little")]
pub const DEFAULT_FORMAT: PixelFormat = PixelFormat::ABGR8888;
/// The format egui's own pixels are already in: an upload into it is a copy.
#[cfg(target_endian = "big")]
pub const DEFAULT_FORMAT: PixelFormat = PixelFormat::RGBA8888;

/// Returns the format to paint in for `canvas`: [`DEFAULT_FORMAT`] where the
/// renderer takes it, otherwise the first 32-bit format with alpha it lists.
pub fn preferred_format<T: RenderTarget>(canvas: &Canvas<T>) -> PixelFormat {
    let formats = texture_formats(canvas);
    if formats.contains(&DEFAULT_FORMAT) {
        return DEFAULT_FORMAT;
    }
    formats
        .into_iter()
        .find(|&format| channel_offsets(format).is_some())
        .unwrap_or(DEFAULT_FORMAT)
}

/// Returns the texture formats `canvas`'s renderer lists, best first.
fn texture_formats<T: RenderTarget>(canvas: &Canvas<T>) -> Vec<PixelFormat> {
    use sdl3::sys::pixels::{SDL_PixelFormat, SDL_PIXELFORMAT_UNKNOWN};
    use sdl3::sys::properties::SDL_GetPointerProperty;
    use sdl3::sys::render::{SDL_GetRendererProperties, SDL_PROP_RENDERER_TEXTURE_FORMATS_POINTER};

    let mut formats = Vec::new();
    // SAFETY: SDL documents the property as an array ending in UNKNOWN, owned by
    // the renderer, which `canvas` keeps alive for this call.
    unsafe {
        let props = SDL_GetRendererProperties(canvas.raw());
        let mut at = SDL_GetPointerProperty(
            props,
            SDL_PROP_RENDERER_TEXTURE_FORMATS_POINTER,
            std::ptr::null_mut(),
        ) as *const SDL_PixelFormat;
        if at.is_null() {
            return formats;
        }
        while *at != SDL_PIXELFORMAT_UNKNOWN {
            formats.push(PixelFormat::from_ll(*at));
            at = at.add(1);
        }
    }
    formats
}

/// Returns the largest texture side `canvas`'s renderer takes, `None` for no limit.
fn max_texture_side<T: RenderTarget>(canvas: &Canvas<T>) -> Option<usize> {
    use sdl3::sys::properties::SDL_GetNumberProperty;
    use sdl3::sys::render::{SDL_GetRendererProperties, SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER};

    // SAFETY: the renderer is alive while `canvas` is borrowed.
    let side = unsafe {
        let props = SDL_GetRendererProperties(canvas.raw());
        SDL_GetNumberProperty(props, SDL_PROP_RENDERER_MAX_TEXTURE_SIZE_NUMBER, 0)
    };
    let side = u32::try_from(side).unwrap_or(0);
    core::max_texture_side(side, side)
}

/// Byte offsets of R, G, B and A within a pixel of `format`, the order an upload
/// writes them in. `None` unless the format is 32-bit with alpha.
fn channel_offsets(format: PixelFormat) -> Option<[usize; BYTES_PER_PIXEL]> {
    let masks = format.into_masks().ok()?;
    core::channel_offsets(
        u32::from(masks.bpp),
        [masks.rmask, masks.gmask, masks.bmask, masks.amask],
    )
}

/// A painter of egui through an SDL3 [`Canvas`] the caller owns and passes per
/// call, so egui can draw over the app's own content. Call [`Painter::destroy`]
/// before dropping it.
pub struct Painter<C = WindowContext> {
    textures: HashMap<egui::TextureId, Texture>,
    texture_creator: TextureCreator<C>,
    /// Reused across meshes and frames.
    vertex_scratch: Vec<SDL_Vertex>,
    /// The clip applied within the current run, so meshes that share it skip
    /// the SDL call. The caller may draw between runs, so each run resets it.
    last_clip: Option<Rect>,
    /// The area this run may write, from [`Painter::paint_primitives_within`].
    damage: Option<Rect>,
    /// Triangles waiting to be drawn, so a run of them is still one SDL call.
    index_scratch: Vec<u32>,
    /// Reused for the straight-alpha copy an upload needs.
    pixel_scratch: Vec<u8>,
    /// This renderer's texture size limit, for egui to lay its atlas out within.
    max_texture_side: Option<usize>,
    /// The format egui's textures are held in.
    format: PixelFormat,
    /// `format`'s channel order, resolved once for the uploads.
    channels: [usize; BYTES_PER_PIXEL],
}

impl Painter<WindowContext> {
    /// Textures are created from `canvas`'s renderer, so pass the same canvas to
    /// the paint calls. Paints in [`preferred_format`] for that renderer.
    pub fn new(canvas: &Canvas<Window>) -> Self {
        Self::with_format(canvas, preferred_format(canvas))
    }

    /// [`Self::new`] in a format of the caller's choosing.
    pub fn with_format(canvas: &Canvas<Window>, format: PixelFormat) -> Self {
        Self::with_creator(canvas.texture_creator(), max_texture_side(canvas), format)
    }
}

impl<'s> Painter<SurfaceContext<'s>> {
    /// Paint into a surface instead of a window, for drivers that only present
    /// texture copies (see [`crate::Renderer::CanvasBlit`]).
    pub fn for_surface(canvas: &Canvas<Surface<'s>>) -> Self {
        Self::for_surface_with_format(canvas, preferred_format(canvas))
    }

    /// [`Self::for_surface`] in a format of the caller's choosing.
    pub fn for_surface_with_format(canvas: &Canvas<Surface<'s>>, format: PixelFormat) -> Self {
        Self::with_creator(canvas.texture_creator(), max_texture_side(canvas), format)
    }
}

impl<C> Painter<C> {
    fn with_creator(
        texture_creator: TextureCreator<C>,
        max_texture_side: Option<usize>,
        format: PixelFormat,
    ) -> Self {
        // Painting in a format no egui texture fits would show as a blank UI.
        let (format, channels) = match channel_offsets(format) {
            Some(channels) => (format, channels),
            None => {
                log::warn!(
                    "{format:?} cannot hold an egui texture; painting in {DEFAULT_FORMAT:?}"
                );
                let channels = channel_offsets(DEFAULT_FORMAT)
                    .expect("the default format is 32-bit with alpha by construction");
                (DEFAULT_FORMAT, channels)
            }
        };
        Self {
            textures: HashMap::new(),
            texture_creator,
            vertex_scratch: Vec::new(),
            index_scratch: Vec::new(),
            pixel_scratch: Vec::new(),
            last_clip: None,
            damage: None,
            max_texture_side,
            format,
            channels,
        }
    }

    /// The format egui's textures are held in, for a surface or presentation
    /// texture built around this painter.
    pub fn format(&self) -> PixelFormat {
        self.format
    }

    /// The largest texture this renderer accepts, `None` if it reports no limit.
    /// Feed it to [`crate::State::set_max_texture_side`].
    pub fn max_texture_side(&self) -> Option<usize> {
        self.max_texture_side
    }

    /// Releases the textures; call before dropping the painter.
    pub fn destroy(&mut self) {
        let textures = std::mem::replace(&mut self.textures, HashMap::with_capacity(0));
        for (_id, tex) in textures {
            // SAFETY: the textures' renderer outlives the painter's creator.
            unsafe {
                tex.destroy();
            }
        }
    }

    /// Applies the texture changes, paints the frame, then frees textures.
    /// Clear the canvas first. The deltas are drained.
    pub fn paint_and_update_textures<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        pixels_per_point: f32,
        textures_delta: &mut TexturesDelta,
        paint_jobs: Vec<ClippedPrimitive>,
    ) -> Result<(), String> {
        // egui batches several deltas per texture; apply them in order.
        for (id, deltas) in textures_delta.set.drain() {
            for delta in deltas {
                self.set_texture(id, &delta);
            }
        }

        self.paint_primitives(canvas, pixels_per_point, paint_jobs);

        for id in textures_delta.free.drain() {
            self.free_texture(&id);
        }

        Ok(())
    }

    /// Main entry-point for painting a frame.
    pub fn paint_primitives<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        pixels_per_point: f32,
        paint_jobs: Vec<ClippedPrimitive>,
    ) {
        self.paint_primitives_within(canvas, pixels_per_point, paint_jobs, None)
    }

    /// [`Self::paint_primitives`] confined to `damage`, in pixels: a mesh outside
    /// it is dropped, and one crossing its edge is clipped to it.
    pub fn paint_primitives_within<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        pixels_per_point: f32,
        paint_jobs: Vec<ClippedPrimitive>,
        damage: Option<Rect>,
    ) {
        self.last_clip = None;
        self.damage = damage;
        // Untextured geometry and fills blend by the renderer's mode, which SDL
        // leaves at `None`.
        let caller_blend = canvas.blend_mode();
        canvas.set_blend_mode(BlendMode::Blend);
        for job in paint_jobs.into_iter() {
            match job.primitive {
                Primitive::Mesh(mesh) => {
                    self.paint_mesh(canvas, pixels_per_point, job.clip_rect, mesh)
                }
                Primitive::Callback(_callback) => {
                    log::warn!("PaintCallbacks are not supported")
                }
            }
        }
        // A run that drew nothing never set a clip; leave the caller's alone.
        if self.last_clip.is_some() {
            canvas.set_clip_rect(None);
        }
        canvas.set_blend_mode(caller_blend);
    }

    pub fn set_texture(&mut self, id: egui::TextureId, delta: &ImageDelta) {
        let ImageData::Color(img) = &delta.image;
        // Straight alpha, to match the vertex colours (see `into_sdl_vertex`).
        core::write_texels(&img.pixels, self.channels, &mut self.pixel_scratch);
        let w = img.width() as u32;
        let h = img.height() as u32;
        let pitch = (w as usize) * BYTES_PER_PIXEL;

        if delta.pos.is_none() {
            if let Some(tex) = self.textures.get(&id) {
                let q = tex.query();
                if q.width != w || q.height != h {
                    self.free_texture(&id);
                }
            }
        }

        let format = self.format;
        let tex = self
            .textures
            .entry(id)
            .or_insert_with(|| create_texture(&self.texture_creator, w, h, format));
        let rect = delta.pos.map(|[x, y]| Rect::new(x as i32, y as i32, w, h));
        if let Err(e) = tex.update(rect, &self.pixel_scratch, pitch) {
            log::error!("could not upload an egui texture: {e}");
        }
    }

    #[inline]
    pub fn free_texture(&mut self, id: &egui::TextureId) {
        if let Some(tex) = self.textures.remove(id) {
            // SAFETY: the texture's renderer is alive while the painter is.
            unsafe {
                tex.destroy();
            }
        }
    }

    #[inline]
    fn paint_mesh<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        pixels_per_point: f32,
        clip_rect: egui::Rect,
        mesh: egui::Mesh,
    ) {
        // egui may draw untextured shapes (nullptr in SDL_RenderGeometry).
        let (texture_ptr, texture_size) = match self.textures.get(&mesh.texture_id) {
            Some(tex) => {
                let q = tex.query();
                (tex.raw(), Some((q.width as f32, q.height as f32)))
            }
            None => (std::ptr::null_mut(), None),
        };

        let clip_rect = sdl_rect(core::clip_in_pixels(clip_rect, pixels_per_point));
        let clip_rect = match self.damage {
            Some(damage) => match clip_rect.intersection(damage) {
                Some(clipped) => clipped,
                None => return,
            },
            None => clip_rect,
        };
        if self.last_clip != Some(clip_rect) {
            canvas.set_clip_rect(clip_rect);
            self.last_clip = Some(clip_rect);
        }

        // Repacked once per mesh, into a buffer kept across meshes and frames:
        // every flush draws a subset of the indices over the same vertices.
        self.vertex_scratch.clear();
        self.vertex_scratch.reserve(mesh.vertices.len());
        self.vertex_scratch.extend(
            mesh.vertices
                .iter()
                .map(|v| into_sdl_vertex(v, pixels_per_point)),
        );
        // Straight-alpha interpolation would fade a hueless feather to black.
        core::hue_feathers(
            &mut self.vertex_scratch,
            &mesh.indices,
            |v| v.color.a == 0.0,
            |v, hue| (v.color.r, v.color.g, v.color.b) = (hue.color.r, hue.color.g, hue.color.b),
        );

        // Flushing the triangles before each blit keeps egui's draw order.
        self.index_scratch.clear();
        for piece in core::mesh_pieces(&mesh, pixels_per_point) {
            match piece {
                MeshPiece::Quad(quad) => {
                    self.flush_triangles(canvas, texture_ptr);
                    blit(canvas, texture_ptr, &quad, texture_size);
                }
                MeshPiece::Triangle(triangle) => self.index_scratch.extend_from_slice(triangle),
            }
        }
        self.flush_triangles(canvas, texture_ptr);
    }

    /// Draws the indices gathered in `index_scratch` as triangles over the
    /// mesh's vertices in `vertex_scratch`.
    fn flush_triangles<T: RenderTarget<Context = C>>(
        &mut self,
        canvas: &mut Canvas<T>,
        texture_ptr: *mut SDL_Texture,
    ) {
        if self.index_scratch.is_empty() {
            return;
        }
        // A blit may have left a colour mod; vertex colours carry their own tint.
        if !texture_ptr.is_null() {
            // SAFETY: the texture is one of the painter's live textures.
            unsafe {
                sdl3::sys::render::SDL_SetTextureColorMod(texture_ptr, 255, 255, 255);
                sdl3::sys::render::SDL_SetTextureAlphaMod(texture_ptr, 255);
            }
        }
        let verts_len = self.vertex_scratch.len() as c_int;
        let indcs_len = self.index_scratch.len() as c_int;

        // SDL reads only the vertices the indices name, so passing the whole
        // mesh per flush costs the indices, not the vertices.
        // SAFETY: both buffers hold the lengths passed, and every index points
        // into the vertices: egui's mesh indices name its own vertices.
        let drawn = unsafe {
            sdl3::sys::render::SDL_RenderGeometry(
                canvas.raw(),
                texture_ptr,
                self.vertex_scratch.as_ptr(),
                verts_len,
                self.index_scratch.as_ptr() as *const c_int,
                indcs_len,
            )
        };
        self.index_scratch.clear();

        if !drawn {
            log::error!("SDL_RenderGeometry failed: {}", sdl3::get_error());
        }
    }
}

/// Draws `quad` from the mesh's texture, or fills it when there is none.
fn blit<T: RenderTarget>(
    canvas: &mut Canvas<T>,
    texture_ptr: *mut SDL_Texture,
    quad: &core::Quad,
    texture_size: Option<(f32, f32)>,
) {
    let [r, g, b, a] = quad.color.to_srgba_unmultiplied();
    // SAFETY: the renderer is alive while `canvas` is borrowed, and a copy only
    // happens with a texture, which is one of the painter's live textures.
    let drawn = match quad.blit(texture_size) {
        Blit::Copy { src, dst } => unsafe {
            // The atlas is white with coverage in alpha; modulating it matches
            // what the triangle path does per vertex.
            sdl3::sys::render::SDL_SetTextureColorMod(texture_ptr, r, g, b);
            sdl3::sys::render::SDL_SetTextureAlphaMod(texture_ptr, a);
            sdl3::sys::render::SDL_RenderTexture(
                canvas.raw(),
                texture_ptr,
                &sdl_frect_whole(src),
                &sdl_frect(dst),
            )
        },
        Blit::Fill(rect) => unsafe {
            sdl3::sys::render::SDL_SetRenderDrawColor(canvas.raw(), r, g, b, a);
            sdl3::sys::render::SDL_RenderFillRect(canvas.raw(), &sdl_frect(rect))
        },
    };
    if !drawn {
        log::error!("blitting a quad failed: {}", sdl3::get_error());
    }
}

fn sdl_frect(rect: core::PixelRect) -> SDL_FRect {
    SDL_FRect {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
    }
}

/// Converts whole texels to the float rect SDL3 copies from.
fn sdl_frect_whole(rect: core::IntRect) -> SDL_FRect {
    SDL_FRect {
        x: rect.x as f32,
        y: rect.y as f32,
        w: rect.w as f32,
        h: rect.h as f32,
    }
}

/// Converts a clip from [`core::clip_in_pixels`], whose size is never negative.
fn sdl_rect(rect: core::IntRect) -> Rect {
    Rect::new(rect.x, rect.y, rect.w as u32, rect.h as u32)
}

#[inline]
fn create_texture<C>(
    texture_creator: &TextureCreator<C>,
    w: u32,
    h: u32,
    format: PixelFormat,
) -> Texture {
    let mut tex = texture_creator
        .create_texture_streaming(format, w, h)
        .unwrap_or_else(|e| {
            // Reached only if egui asked past the renderer's limit, which
            // `Painter::max_texture_side` exists to prevent.
            panic!("failed to create a {w}x{h} sdl3 texture: {e}")
        });
    tex.set_blend_mode(BlendMode::Blend);
    // SDL3 filters linearly by default; the pixel snapping assumes texel copies.
    tex.set_scale_mode(ScaleMode::Nearest);

    tex
}

/// egui's colours are premultiplied, and SDL's `BLEND` multiplies by alpha
/// again; straight alpha makes the two agree.
#[inline]
fn into_sdl_vertex(vertex: &egui::epaint::Vertex, pixels_per_point: f32) -> SDL_Vertex {
    let [r, g, b, a] = vertex.color.to_srgba_unmultiplied();
    let channel = |c: u8| f32::from(c) / f32::from(u8::MAX);
    SDL_Vertex {
        position: SDL_FPoint {
            x: vertex.pos.x * pixels_per_point,
            y: vertex.pos.y * pixels_per_point,
        },
        color: SDL_FColor {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: channel(a),
        },
        tex_coord: SDL_FPoint {
            x: vertex.uv.x,
            y: vertex.uv.y,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_format_takes_egui_bytes_as_they_come() {
        assert_eq!(channel_offsets(DEFAULT_FORMAT), Some([0, 1, 2, 3]));
    }

    #[test]
    fn a_channel_order_is_the_format_s_own() {
        assert_eq!(channel_offsets(PixelFormat::ARGB8888), Some([2, 1, 0, 3]));
        assert_eq!(channel_offsets(PixelFormat::BGRA8888), Some([1, 2, 3, 0]));
    }

    #[test]
    fn nothing_short_of_32_bit_with_alpha_holds_a_texture() {
        for format in [
            PixelFormat::RGB565,
            PixelFormat::RGB24,
            PixelFormat::RGBX8888,
            PixelFormat::YV12,
        ] {
            assert_eq!(channel_offsets(format), None, "{format:?}");
        }
    }
}
