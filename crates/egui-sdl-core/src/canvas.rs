//! Painting egui through SDL's 2D renderer, minus the SDL calls.
//!
//! SDL draws textured triangles in straight alpha and blits axis-aligned
//! rects. [`mesh_pieces`] splits an egui mesh into [`Quad`]s that blit exactly
//! and triangles for the rest; [`Quad::blit`], [`clip_in_pixels`] and
//! [`texels`] land rects on whole pixels and texels; [`hue_feathers`] keeps
//! antialiased edges on colour; [`write_texels`] lays egui pixels out in the
//! renderer's channel order. A binding converts [`PixelRect`] and [`IntRect`]
//! to its SDL rect types field by field.

use crate::Rotation;

pub const BYTES_PER_PIXEL: usize = 4;

/// Indices per triangle, and per quad drawn as two of them.
const TRIANGLE_INDICES: usize = 3;
const QUAD_INDICES: usize = 2 * TRIANGLE_INDICES;
/// Distinct vertices of a quad.
const QUAD_CORNERS: usize = 4;

/// A rect in pixels, as SDL's float rects hold it: corner and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A rect of whole pixels or texels, as SDL's integer rects hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Byte offsets of R, G, B and A within a pixel of a format with these masks,
/// the order an upload writes them in. `None` unless the format is 32-bit with
/// alpha. `masks` is R, G, B, A.
pub fn channel_offsets(
    bits_per_pixel: u32,
    masks: [u32; BYTES_PER_PIXEL],
) -> Option<[usize; BYTES_PER_PIXEL]> {
    let [rmask, gmask, bmask, amask] = masks;
    if bits_per_pixel as usize != BYTES_PER_PIXEL * 8 || amask == 0 {
        return None;
    }
    // A mask names bits of the pixel word, whose low byte is first only on LE.
    let offset = |mask: u32| {
        let byte = (mask.trailing_zeros() / 8) as usize;
        if cfg!(target_endian = "little") {
            byte
        } else {
            BYTES_PER_PIXEL - 1 - byte
        }
    };
    Some([offset(rmask), offset(gmask), offset(bmask), offset(amask)])
}

/// Replaces `out` with `pixels` as straight-alpha texels, each channel at its
/// offset in `channels` (see [`channel_offsets`]).
pub fn write_texels(
    pixels: &[egui::Color32],
    channels: [usize; BYTES_PER_PIXEL],
    out: &mut Vec<u8>,
) {
    out.clear();
    out.reserve(pixels.len() * BYTES_PER_PIXEL);
    let [r_at, g_at, b_at, a_at] = channels;
    if channels == [0, 1, 2, 3] {
        for pixel in pixels.iter() {
            out.extend_from_slice(&pixel.to_srgba_unmultiplied());
        }
    } else {
        for pixel in pixels.iter() {
            let [r, g, b, a] = pixel.to_srgba_unmultiplied();
            let mut texel = [0u8; BYTES_PER_PIXEL];
            texel[r_at] = r;
            texel[g_at] = g;
            texel[b_at] = b;
            texel[a_at] = a;
            out.extend_from_slice(&texel);
        }
    }
}

/// Returns the largest square texture side within a renderer's limits, `None`
/// for no limit. SDL leaves both at 0 for drivers with no limit, its software one included.
pub fn max_texture_side(max_width: u32, max_height: u32) -> Option<usize> {
    let side = match (max_width, max_height) {
        (0, 0) => return None,
        (0, h) => h,
        (w, 0) => w,
        (w, h) => w.min(h),
    };
    Some(side as usize)
}

/// An axis-aligned, single-colour quad: a glyph, or a plain rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Quad {
    dst: PixelRect,
    /// Normalized, as egui gives it; scaled to texels at blit time.
    uv: egui::Rect,
    pub color: egui::Color32,
    textured: bool,
}

/// How a [`Quad`] reaches the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blit {
    /// Copy `src` texels of the mesh's texture onto `dst`, modulated by the
    /// quad's colour.
    Copy { src: IntRect, dst: PixelRect },
    /// Fill the rect with the quad's colour.
    Fill(PixelRect),
}

impl Quad {
    /// Returns how to draw this quad, given the size of the mesh's texture in
    /// texels, or `None` when the mesh has none.
    pub fn blit(&self, texture_size: Option<(f32, f32)>) -> Blit {
        match (self.textured, texture_size) {
            (true, Some((tw, th))) => {
                let src = texels(self.uv, tw, th);
                let dst = unscaled_onto_pixels(&self.dst, &src);
                Blit::Copy { src, dst }
            }
            _ => Blit::Fill(edges_onto_pixels(&self.dst)),
        }
    }
}

/// A run of a mesh, in draw order.
#[derive(Clone, Copy, Debug)]
pub enum MeshPiece<'a> {
    Quad(Quad),
    /// Indices of one triangle, or the fewer left at the mesh's end.
    Triangle(&'a [u32]),
}

/// Splits `mesh` into quads that blit and triangles that do not, in draw order.
/// A quad may start on any triangle: shapes with an odd triangle count share
/// the mesh.
pub fn mesh_pieces(mesh: &egui::Mesh, pixels_per_point: f32) -> MeshPieces<'_> {
    MeshPieces {
        mesh,
        pixels_per_point,
        at: 0,
    }
}

/// The iterator [`mesh_pieces`] returns.
pub struct MeshPieces<'a> {
    mesh: &'a egui::Mesh,
    pixels_per_point: f32,
    at: usize,
}

impl<'a> Iterator for MeshPieces<'a> {
    type Item = MeshPiece<'a>;

    fn next(&mut self) -> Option<MeshPiece<'a>> {
        let indices = &self.mesh.indices;
        if self.at >= indices.len() {
            return None;
        }
        let pair = indices.get(self.at..self.at + QUAD_INDICES);
        if let Some(quad) =
            pair.and_then(|c| as_axis_aligned_quad(&self.mesh.vertices, c, self.pixels_per_point))
        {
            self.at += QUAD_INDICES;
            return Some(MeshPiece::Quad(quad));
        }
        let end = (self.at + TRIANGLE_INDICES).min(indices.len());
        let triangle = &indices[self.at..end];
        self.at = end;
        Some(MeshPiece::Triangle(triangle))
    }
}

/// Gives each fully transparent corner of a triangle the hue of the first
/// corner that is not, keeping its own alpha.
pub fn hue_feathers<V: Copy>(
    vertices: &mut [V],
    indices: &[u32],
    is_transparent: impl Fn(&V) -> bool,
    take_hue: impl Fn(&mut V, &V),
) {
    for triangle in indices.as_chunks::<TRIANGLE_INDICES>().0 {
        let hue = triangle
            .iter()
            .map(|&i| vertices[i as usize])
            .find(|v| !is_transparent(v));
        let Some(hue) = hue else { continue };
        for &i in triangle {
            let vertex = &mut vertices[i as usize];
            if is_transparent(vertex) {
                take_hue(vertex, &hue);
            }
        }
    }
}

/// A copy of the source's own size, landed on whole pixels. `src` is whole
/// texels, so a fractional `dst` makes SDL resample a 1:1 copy and drop a row
/// or a column of it — a glyph loses the crossbar of an H, the arm of an F, the
/// middle of an S. Anything genuinely scaled lands as [`edges_onto_pixels`] puts it.
fn unscaled_onto_pixels(dst: &PixelRect, src: &IntRect) -> PixelRect {
    /// How far a copy may sit from the source's size and still be one.
    const UNSCALED: f32 = 0.5;
    let (w, h) = (src.w as f32, src.h as f32);
    if (dst.w - w).abs() > UNSCALED || (dst.h - h).abs() > UNSCALED {
        return edges_onto_pixels(dst);
    }
    PixelRect {
        x: dst.x.round(),
        y: dst.y.round(),
        w,
        h,
    }
}

/// `rect` on whole pixels, each edge truncated on its own, a pixel at the least:
/// rects that meet still meet, where SDL truncates position and size apart.
fn edges_onto_pixels(rect: &PixelRect) -> PixelRect {
    /// How far short of a pixel boundary an edge may fall and still be on it.
    const ON_EDGE: f32 = 1.0 / 16.0;
    // As SDL truncates a vertex, so a blit lines up with the feathering around it.
    let pixel_edge = |edge: f32| (edge + ON_EDGE).floor();
    let (left, top) = (pixel_edge(rect.x), pixel_edge(rect.y));
    let right = pixel_edge(rect.x + rect.w).max(left + 1.0);
    let bottom = pixel_edge(rect.y + rect.h).max(top + 1.0);
    PixelRect {
        x: left,
        y: top,
        w: right - left,
        h: bottom - top,
    }
}

/// The texels `uv` covers in a `tw` by `th` texture, each edge rounded to the
/// nearest one: pieces of a texture that meet in uv meet in texels.
pub fn texels(uv: egui::Rect, tw: f32, th: f32) -> IntRect {
    let min = egui::pos2(uv.min.x * tw, uv.min.y * th).round();
    let max = egui::pos2(uv.max.x * tw, uv.max.y * th).round();
    IntRect {
        x: min.x as i32,
        y: min.y as i32,
        w: (max.x - min.x) as i32,
        h: (max.y - min.y) as i32,
    }
}

/// `clip` scaled to whole pixels, each edge rounded to the nearest one: a
/// fractional zoom leaves an edge just short of the pixel it covers.
pub fn clip_in_pixels(clip: egui::Rect, pixels_per_point: f32) -> IntRect {
    let min = (clip.min * pixels_per_point).round();
    let max = (clip.max * pixels_per_point).round();
    IntRect {
        x: min.x as i32,
        y: min.y as i32,
        w: (max.x - min.x).max(0.0) as i32,
        h: (max.y - min.y).max(0.0) as i32,
    }
}

/// The two triangles of an unrotated, single-colour quad, if that is what these
/// indices are; otherwise `None`, for the triangle path.
fn as_axis_aligned_quad(
    vertices: &[egui::epaint::Vertex],
    corners: &[u32],
    pixels_per_point: f32,
) -> Option<Quad> {
    if corners.len() != QUAD_INDICES {
        return None;
    }
    // Fixed-size: this runs per glyph, which is no place to allocate.
    let mut uniq = [vertices.get(corners[0] as usize)?; QUAD_CORNERS];
    let mut found = 0;
    for &i in corners {
        let v = vertices.get(i as usize)?;
        if uniq[..found].iter().any(|u| u.pos == v.pos && u.uv == v.uv) {
            continue;
        }
        if found == QUAD_CORNERS {
            return None;
        }
        uniq[found] = v;
        found += 1;
    }
    if found != QUAD_CORNERS {
        return None;
    }
    let color = uniq[0].color;
    if uniq.iter().any(|v| v.color != color) {
        return None;
    }

    let rect = egui::Rect::from_points(&uniq.map(|v| v.pos));
    let uv = egui::Rect::from_points(&uniq.map(|v| v.uv));
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    // A degenerate uv means the mesh samples egui's single white texel: a fill.
    let textured = uv.width() > 0.0 && uv.height() > 0.0;

    for v in &uniq {
        let at_min_x = v.pos.x == rect.min.x;
        let at_min_y = v.pos.y == rect.min.y;
        if !(at_min_x || v.pos.x == rect.max.x) || !(at_min_y || v.pos.y == rect.max.y) {
            return None; // a vertex off the corners: not a rectangle
        }
        // Reject rotated and mirrored mappings; SDL_RenderCopy cannot express them.
        if textured && (at_min_x != (v.uv.x == uv.min.x) || at_min_y != (v.uv.y == uv.min.y)) {
            return None;
        }
    }

    Some(Quad {
        dst: PixelRect {
            x: rect.min.x * pixels_per_point,
            y: rect.min.y * pixels_per_point,
            w: rect.width() * pixels_per_point,
            h: rect.height() * pixels_per_point,
        },
        uv,
        color,
        textured,
    })
}

/// Copies the frame out of the square offscreen buffer turned, into `dst` rows
/// of `dst_pitch` bytes. `src` holds the screen egui painted, in the top-left
/// corner of a buffer of `pitch`; a quarter turn makes it as wide as `window` is tall.
pub fn rotate_frame(
    rotation: Rotation,
    src: &[u8],
    pitch: usize,
    window: (u32, u32),
    dst: &mut [u8],
    dst_pitch: usize,
) {
    let (width, height) = (window.0 as usize, window.1 as usize);
    let row = width * BYTES_PER_PIXEL;
    let rows = dst
        .chunks_exact_mut(dst_pitch)
        .take(height)
        .map(|line| &mut line[..row]);
    // Walked by destination row, so the writes run straight through; a quarter
    // turn scatters the reads down a column instead, the cheaper side to scatter.
    match rotation {
        Rotation::None => {
            for (y, line) in rows.enumerate() {
                line.copy_from_slice(&src[y * pitch..][..row]);
            }
        }
        Rotation::Cw180 => {
            for (y, line) in rows.enumerate() {
                let from = src[(height - 1 - y) * pitch..][..row]
                    .as_chunks::<BYTES_PER_PIXEL>()
                    .0;
                for (pixel, source) in line
                    .as_chunks_mut::<BYTES_PER_PIXEL>()
                    .0
                    .iter_mut()
                    .zip(from.iter().rev())
                {
                    *pixel = *source;
                }
            }
        }
        Rotation::Cw90 => gather(src, pitch, rows, |x, y| (y, width - 1 - x)),
        Rotation::Cw270 => gather(src, pitch, rows, |x, y| (height - 1 - y, x)),
    }
}

/// Fills each row of `rows` pixel by pixel from `src`, reading the pixel `at`
/// names for a window position: the whole-pixel form of `Rotation::from_window`.
fn gather<'a>(
    src: &[u8],
    pitch: usize,
    rows: impl Iterator<Item = &'a mut [u8]>,
    at: impl Fn(usize, usize) -> (usize, usize),
) {
    for (y, line) in rows.enumerate() {
        for (x, pixel) in line
            .as_chunks_mut::<BYTES_PER_PIXEL>()
            .0
            .iter_mut()
            .enumerate()
        {
            let (sx, sy) = at(x, y);
            let from = sy * pitch + sx * BYTES_PER_PIXEL;
            pixel.copy_from_slice(&src[from..from + BYTES_PER_PIXEL]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A glyph at a fractional zoom: the quad is the source's size but lands
    /// between pixels, and the row SDL would drop is a crossbar.
    #[test]
    fn an_unscaled_copy_lands_on_whole_pixels() {
        let src = IntRect {
            x: 0,
            y: 0,
            w: 9,
            h: 14,
        };
        let dst = PixelRect {
            x: 134.62,
            y: 87.25,
            w: 9.0,
            h: 13.75,
        };
        let snapped = unscaled_onto_pixels(&dst, &src);
        assert_eq!(
            (snapped.x, snapped.y, snapped.w, snapped.h),
            (135.0, 87.0, 9.0, 14.0)
        );
    }

    /// An image asked for at a size of its own keeps its far edge where it asked.
    #[test]
    fn a_scaled_copy_keeps_its_far_edge() {
        let src = IntRect {
            x: 0,
            y: 0,
            w: 64,
            h: 64,
        };
        let dst = PixelRect {
            x: 10.6,
            y: 20.6,
            w: 127.6,
            h: 128.0,
        };
        let kept = unscaled_onto_pixels(&dst, &src);
        assert_eq!((kept.x, kept.y, kept.w, kept.h), (10.0, 20.0, 128.0, 128.0));
    }

    /// A run of three QR modules at a fractional zoom ends a hair short of the
    /// pixel the next run starts on; the seam between them stays shut.
    #[test]
    fn fills_that_meet_still_meet_on_whole_pixels() {
        let zoom = 1.1;
        let module = 4.0 / zoom;
        let run = egui::Rect::from_min_size(
            egui::pos2(521.0 / zoom, 10.0),
            egui::vec2(3.0 * module, module),
        );
        let next = egui::Rect::from_min_size(run.right_top(), egui::vec2(module, module));
        let in_pixels = |r: egui::Rect| {
            edges_onto_pixels(&PixelRect {
                x: r.min.x * zoom,
                y: r.min.y * zoom,
                w: r.width() * zoom,
                h: r.height() * zoom,
            })
        };
        let (a, b) = (in_pixels(run), in_pixels(next));
        assert!(
            run.width() * zoom < 12.0,
            "the run must fall short to test the seam"
        );
        assert_eq!((a.x, a.w), (521.0, 12.0));
        assert_eq!(b.x, a.x + a.w);
    }

    /// A feathered fill's inner rect sits half a pixel in from each edge; it lands
    /// where SDL puts the vertices of the feather around it.
    #[test]
    fn a_half_way_edge_goes_down() {
        let inner = PixelRect {
            x: 0.5,
            y: 0.5,
            w: 299.0,
            h: 479.0,
        };
        let drawn = edges_onto_pixels(&inner);
        assert_eq!(
            (drawn.x, drawn.y, drawn.x + drawn.w, drawn.y + drawn.h),
            (0.0, 0.0, 299.0, 479.0)
        );
    }

    /// A rect thinner than a pixel still draws one.
    #[test]
    fn a_hairline_fill_keeps_a_pixel() {
        let thin = PixelRect {
            x: 3.0,
            y: 10.6,
            w: 40.0,
            h: 0.6,
        };
        let drawn = edges_onto_pixels(&thin);
        assert_eq!((drawn.y, drawn.h), (10.0, 1.0));
    }

    /// Strips of one glyph, each a fraction of a texel tall: their sources tile
    /// the glyph with no texel twice and none skipped.
    #[test]
    fn pieces_of_a_texture_tile_its_texels() {
        let (tw, th) = (512.0, 256.0);
        let (top, rows, strips) = (40.0, 16.0, 11);
        let piece = |i: usize| {
            let v = |k: usize| (top + rows * k as f32 / strips as f32) / th;
            texels(
                egui::Rect::from_min_max(
                    egui::pos2(8.0 / tw, v(i)),
                    egui::pos2(17.0 / tw, v(i + 1)),
                ),
                tw,
                th,
            )
        };
        let mut next = top as i32;
        for i in 0..strips {
            let src = piece(i);
            assert_eq!(src.y, next, "strip {i}");
            next = src.y + src.h;
        }
        assert_eq!(next, (top + rows) as i32);
    }

    /// A clip at a fractional zoom keeps the row its far edge rounds to.
    #[test]
    fn a_clip_keeps_its_last_row_at_a_fractional_zoom() {
        let clip = egui::Rect::from_min_max(egui::pos2(7.0, 10.0), egui::pos2(23.0, 39.0));
        let pixels = clip_in_pixels(clip, 1.3);
        assert_eq!(
            (pixels.x, pixels.y, pixels.x + pixels.w, pixels.y + pixels.h),
            (9, 13, 30, 51)
        );
    }

    /// Two glyph quads, then a lone triangle: the quads blit, the rest does not.
    #[test]
    fn quads_are_told_from_triangles_in_draw_order() {
        let mut mesh = egui::Mesh::default();
        let glyph = |mesh: &mut egui::Mesh, x: f32| {
            mesh.add_rect_with_uv(
                egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(8.0, 12.0)),
                egui::Rect::from_min_max(egui::pos2(0.1, 0.1), egui::pos2(0.2, 0.3)),
                egui::Color32::WHITE,
            )
        };
        glyph(&mut mesh, 0.0);
        glyph(&mut mesh, 8.0);
        let base = mesh.vertices.len() as u32;
        for pos in [
            egui::pos2(0.0, 20.0),
            egui::pos2(5.0, 30.0),
            egui::pos2(9.0, 21.0),
        ] {
            mesh.colored_vertex(pos, egui::Color32::RED);
        }
        mesh.add_triangle(base, base + 1, base + 2);

        let pieces: Vec<_> = mesh_pieces(&mesh, 1.0).collect();
        assert_eq!(pieces.len(), 3);
        assert!(matches!(pieces[0], MeshPiece::Quad(_)));
        assert!(matches!(pieces[1], MeshPiece::Quad(_)));
        assert!(matches!(pieces[2], MeshPiece::Triangle(t) if t.len() == TRIANGLE_INDICES));
    }

    /// Six indices over more than four distinct vertices are two triangles.
    #[test]
    fn two_loose_triangles_are_not_a_quad() {
        let mut mesh = egui::Mesh::default();
        for i in 0..6 {
            mesh.colored_vertex(egui::pos2(i as f32, (i * i) as f32), egui::Color32::WHITE);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(3, 4, 5);
        let pieces: Vec<_> = mesh_pieces(&mesh, 1.0).collect();
        assert_eq!(pieces.len(), 2);
        assert!(pieces
            .iter()
            .all(|piece| matches!(piece, MeshPiece::Triangle(_))));
    }

    /// A 3x2 window, so a quarter turn is visibly a different shape.
    const WINDOW: (u32, u32) = (3, 2);

    /// The screen for this turn, painted into the corner of a square buffer, one
    /// value per pixel repeated across its channels.
    fn painted(rotation: Rotation) -> (Vec<u8>, usize) {
        let (w, h) = if rotation.swaps_axes() {
            (WINDOW.1, WINDOW.0)
        } else {
            WINDOW
        };
        let side = WINDOW.0.max(WINDOW.1) as usize;
        let pitch = side * BYTES_PER_PIXEL;
        let mut buffer = vec![0u8; pitch * side];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let at = y * pitch + x * BYTES_PER_PIXEL;
                buffer[at..at + BYTES_PER_PIXEL].fill((y * 10 + x) as u8);
            }
        }
        (buffer, pitch)
    }

    /// One value per window pixel, row by row.
    fn presented(rotation: Rotation) -> Vec<u8> {
        let (src, pitch) = painted(rotation);
        let row = WINDOW.0 as usize * BYTES_PER_PIXEL;
        let mut frame = vec![0u8; row * WINDOW.1 as usize];
        rotate_frame(rotation, &src, pitch, WINDOW, &mut frame, row);
        frame
            .as_chunks::<BYTES_PER_PIXEL>()
            .0
            .iter()
            .map(|pixel| {
                assert!(pixel.iter().all(|b| *b == pixel[0]), "a pixel was torn");
                pixel[0]
            })
            .collect()
    }

    /// A locked texture's rows may be wider than the frame's; the padding is
    /// left alone.
    #[test]
    fn a_padded_destination_keeps_its_padding() {
        let (src, pitch) = painted(Rotation::Cw90);
        let row = WINDOW.0 as usize * BYTES_PER_PIXEL;
        let padding = BYTES_PER_PIXEL;
        let dst_pitch = row + padding;
        let mut frame = vec![0xAA; dst_pitch * WINDOW.1 as usize];
        rotate_frame(Rotation::Cw90, &src, pitch, WINDOW, &mut frame, dst_pitch);
        for line in frame.chunks_exact(dst_pitch) {
            assert!(line[row..].iter().all(|&b| b == 0xAA));
        }
        assert_eq!(frame[0], 20);
        assert_eq!(frame[dst_pitch], 21);
    }

    #[test]
    fn an_unturned_frame_is_copied_across_as_it_is() {
        assert_eq!(presented(Rotation::None), [0, 1, 2, 10, 11, 12]);
    }

    #[test]
    fn a_quarter_turn_clockwise_stands_the_screen_up() {
        // The screen is 2 wide and 3 tall:  0  1  ·  10 11  ·  20 21
        // and comes down on the window as: 20 10 0  ·  21 11 1
        assert_eq!(presented(Rotation::Cw90), [20, 10, 0, 21, 11, 1]);
    }

    #[test]
    fn a_half_turn_reverses_both_axes() {
        assert_eq!(presented(Rotation::Cw180), [12, 11, 10, 2, 1, 0]);
    }

    #[test]
    fn a_quarter_turn_counterclockwise_is_the_other_way_round() {
        assert_eq!(presented(Rotation::Cw270), [1, 11, 21, 0, 10, 20]);
    }
}
