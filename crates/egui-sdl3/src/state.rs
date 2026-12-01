//! State management for egui + SDL3 integration.
//!
//! This module provides [`State`], which translates SDL3 events and window
//! data into egui input and applies egui's platform output. Each SDL3 window
//! (viewport) should have its own [`State`] instance.
//!
//! Coordinates: SDL3 reports positions in window coordinates. [`State`] turns
//! them into drawable pixels with the window's pixel density, and lays egui out
//! at the window's display scale times egui's zoom.
//!
//! # Usage
//! 1. Create a [`State`] from an SDL3 [`Window`]
//! 2. Call [`State::on_event`] for every SDL3 event
//! 3. Retrieve input via [`State::take_egui_input`] before each frame
//! 4. Run your egui UI code
//! 5. Apply [`egui::PlatformOutput`] via [`State::handle_platform_output`]

use egui::{Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton};
pub use egui_sdl_core::EventResponse;
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod, Scancode};
use sdl3::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};
use sdl3::video::Window;

/// Handles the integration between egui and an SDL3 window.
///
/// Instantiate one of these per viewport/window.
pub struct State {
    inner: egui_sdl_core::State<SdlPlatform>,
    /// Window size in window coordinates, refreshed on window events.
    window_size: (u32, u32),
    /// Drawable pixels per window coordinate, refreshed on window events.
    pixel_density: f32,
}

/// SDL3's clipboard, text input, and the cursor shown over the window.
struct SdlPlatform {
    clipboard: sdl3::clipboard::ClipboardUtil,
    cursor: Option<Cursor>,
    /// Looked up per call, so the state never keeps the window alive.
    window_id: u32,
}

impl egui_sdl_core::Platform for SdlPlatform {
    fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard.clipboard_text().ok()
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), String> {
        self.clipboard
            .set_clipboard_text(text)
            .map_err(|e| e.to_string())
    }

    fn set_cursor_icon(&mut self, icon: Option<egui::CursorIcon>) -> Result<(), String> {
        let Some(icon) = icon else {
            self.cursor = None;
            return Ok(());
        };
        match Cursor::from_system(into_sdl3_cursor(icon)) {
            Ok(cursor) => {
                cursor.set();
                self.cursor = Some(cursor);
                Ok(())
            }
            Err(e) => {
                self.cursor = None;
                Err(e.to_string())
            }
        }
    }

    fn set_primary_selection_text(&mut self, text: &str) -> Result<(), String> {
        self.clipboard
            .set_primary_selection_text(text)
            .map_err(|e| e.to_string())
    }

    fn set_text_input_area(&mut self, area: Option<egui::Rect>) -> Result<(), String> {
        use sdl3::sys::keyboard::{SDL_SetTextInputArea, SDL_StartTextInput, SDL_StopTextInput};
        use sdl3::sys::video::{SDL_GetWindowFromID, SDL_GetWindowPixelDensity, SDL_WindowID};

        // SAFETY: SDL returns a live window or null; the state is not `Send`,
        // so this runs on the thread that owns the video subsystem.
        let window = unsafe { SDL_GetWindowFromID(SDL_WindowID(self.window_id)) };
        if window.is_null() {
            return Err(format!("no window with id {}", self.window_id));
        }
        let done = match area {
            None => unsafe { SDL_StopTextInput(window) },
            Some(area) => {
                let density = unsafe { SDL_GetWindowPixelDensity(window) };
                let area = in_window_coordinates(area, density);
                unsafe { SDL_SetTextInputArea(window, &area, 0) && SDL_StartTextInput(window) }
            }
        };
        if done {
            Ok(())
        } else {
            Err(sdl3::get_error().to_string())
        }
    }
}

/// Converts a rect in drawable pixels to window coordinates, covering it whole.
fn in_window_coordinates(area: egui::Rect, pixel_density: f32) -> sdl3::sys::rect::SDL_Rect {
    let scale = if pixel_density > 0.0 {
        pixel_density
    } else {
        1.0
    };
    let min = (area.min / scale).floor();
    let max = (area.max / scale).ceil();
    sdl3::sys::rect::SDL_Rect {
        x: min.x as i32,
        y: min.y as i32,
        w: (max.x - min.x) as i32,
        h: (max.y - min.y) as i32,
    }
}

impl State {
    pub fn new(window: &Window, egui_ctx: egui::Context, viewport_id: egui::ViewportId) -> Self {
        let platform = SdlPlatform {
            clipboard: window.subsystem().clipboard(),
            cursor: None,
            window_id: window.id(),
        };
        let inner = egui_sdl_core::State::new(
            egui_ctx,
            viewport_id,
            window.size_in_pixels(),
            native_pixels_per_point(window),
            platform,
        );

        State {
            inner,
            window_size: window.size(),
            pixel_density: window.pixel_density(),
        }
    }

    /// Present the UI at a quarter turn to the window, for a panel that is not
    /// mounted the way it is read. Painters turn the frame to match.
    #[inline]
    pub fn set_rotation(&mut self, rotation: crate::Rotation) {
        self.inner.set_rotation(rotation);
    }

    #[inline]
    pub fn rotation(&self) -> crate::Rotation {
        self.inner.rotation()
    }

    /// Window size in window coordinates, cached and refreshed on window events.
    #[inline]
    pub fn get_window_size(&self) -> (u32, u32) {
        self.window_size
    }

    /// Drawable (physical pixel) size, cached and refreshed on window events:
    /// the size a GPU backend's viewport and framebuffer take.
    #[inline]
    pub fn get_drawable_size(&self) -> (u32, u32) {
        self.inner.drawable_size()
    }

    #[inline]
    pub fn get_pointer_pos_in_points(&self) -> Option<egui::Pos2> {
        self.inner.pointer_pos_in_points()
    }

    /// Cap the texture size egui lays its font atlas out for, from the
    /// painter's own limit.
    #[inline]
    pub fn set_max_texture_side(&mut self, max_texture_side: Option<usize>) {
        self.inner.set_max_texture_side(max_texture_side);
    }

    #[inline]
    pub fn set_theme(&mut self, theme: egui::Theme) {
        self.inner.set_theme(theme);
    }

    /// Applies egui's output: cursor, clipboard, primary selection, text input
    /// and its IME area, clicked links.
    #[inline]
    pub fn handle_platform_output(&mut self, platform_output: egui::PlatformOutput) {
        self.inner.handle_platform_output(platform_output);
    }

    /// Returns the input gathered since the last frame, with the time and the
    /// screen rect set.
    #[inline]
    pub fn take_egui_input(&mut self) -> egui::RawInput {
        self.inner.take_egui_input()
    }

    /// Converts window coordinates to drawable pixels.
    #[inline]
    fn pixels(&self, x: f32, y: f32) -> egui::Pos2 {
        egui::pos2(x, y) * self.pixel_density
    }

    /// Call this when there is a new event.
    ///
    /// The result can be extracted with [`Self::take_egui_input`].
    pub fn on_event(&mut self, window: &Window, event: &Event) -> EventResponse {
        match event {
            Event::Window { win_event, .. } => self.on_window_event(*win_event, window),
            Event::MouseButtonDown {
                mouse_btn, x, y, ..
            } => self.on_mouse_button_event(*mouse_btn, true, *x, *y),
            Event::MouseButtonUp {
                mouse_btn, x, y, ..
            } => self.on_mouse_button_event(*mouse_btn, false, *x, *y),
            Event::MouseMotion { x, y, .. } => {
                let pos = self.pixels(*x, *y);
                self.inner.on_pointer_moved(pos)
            }
            Event::MouseWheel {
                x, y, direction, ..
            } => {
                let delta = match direction {
                    MouseWheelDirection::Flipped => -egui::vec2(*x, *y),
                    _ => egui::vec2(*x, *y),
                };
                // SDL3 does not tell a wheel from a trackpad.
                self.inner
                    .on_mouse_wheel(delta, MouseWheelUnit::Line, MouseWheelSource::Unknown)
            }
            Event::KeyUp {
                keycode: Some(kc),
                scancode: Some(sc),
                keymod,
                repeat,
                ..
            } => self.on_keyboard_event(*kc, *sc, *keymod, false, *repeat),
            Event::KeyDown {
                keycode: Some(kc),
                scancode: Some(sc),
                keymod,
                repeat,
                ..
            } => self.on_keyboard_event(*kc, *sc, *keymod, true, *repeat),
            Event::TextInput { text, .. } => self.inner.on_text(text),
            Event::DropFile { filename, .. } => self
                .inner
                .on_dropped_file(std::path::PathBuf::from(filename)),
            Event::FingerDown {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(
                egui::TouchPhase::Start,
                *touch_id,
                *finger_id,
                (*x, *y),
                *pressure,
            ),
            Event::FingerMotion {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(
                egui::TouchPhase::Move,
                *touch_id,
                *finger_id,
                (*x, *y),
                *pressure,
            ),
            Event::FingerUp {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(
                egui::TouchPhase::End,
                *touch_id,
                *finger_id,
                (*x, *y),
                *pressure,
            ),
            Event::FingerCanceled {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(
                egui::TouchPhase::Cancel,
                *touch_id,
                *finger_id,
                (*x, *y),
                *pressure,
            ),
            _ => EventResponse::default(),
        }
    }

    /// Feeds a finger at `normalized`, its position as a fraction of the window.
    fn on_touch(
        &mut self,
        phase: egui::TouchPhase,
        touch_id: u64,
        finger_id: u64,
        normalized: (f32, f32),
        pressure: f32,
    ) -> EventResponse {
        let (draw_w, draw_h) = self.inner.drawable_size();
        self.inner.on_touch(egui_sdl_core::Touch {
            device_id: egui::TouchDeviceId(touch_id),
            id: egui::TouchId::from(finger_id),
            phase,
            pos: egui::pos2(normalized.0 * draw_w as f32, normalized.1 * draw_h as f32),
            force: Some(pressure),
        })
    }

    fn on_window_event(&mut self, event: WindowEvent, window: &Window) -> EventResponse {
        match event {
            // `None` stands for the window events sdl3 does not name, a change
            // of display scale among them.
            WindowEvent::Resized(_, _)
            | WindowEvent::PixelSizeChanged(_, _)
            | WindowEvent::Minimized
            | WindowEvent::Maximized
            | WindowEvent::Restored
            | WindowEvent::DisplayChanged(_)
            | WindowEvent::EnterFullscreen
            | WindowEvent::LeaveFullscreen
            | WindowEvent::None => {
                self.sync_window_size(window);
                EventResponse {
                    repaint: true,
                    consumed: false,
                }
            }
            WindowEvent::Shown
            | WindowEvent::Hidden
            | WindowEvent::Exposed
            | WindowEvent::Occluded
            | WindowEvent::Moved(_, _)
            | WindowEvent::MouseEnter
            | WindowEvent::CloseRequested => EventResponse {
                repaint: true,
                consumed: false,
            },
            WindowEvent::MouseLeave => self.inner.on_pointer_gone(),
            WindowEvent::FocusGained => self.inner.on_focus(true),
            WindowEvent::FocusLost => self.inner.on_focus(false),
            WindowEvent::HitTest(_, _) | WindowEvent::ICCProfChanged => EventResponse::default(),
        }
    }

    fn on_mouse_button_event(
        &mut self,
        button: MouseButton,
        pressed: bool,
        x: f32,
        y: f32,
    ) -> EventResponse {
        let Some(button) = into_egui_button(button) else {
            return EventResponse::default();
        };

        let pos = self.pixels(x, y);
        self.inner.on_pointer_button(button, pressed, pos)
    }

    fn on_keyboard_event(
        &mut self,
        keycode: Keycode,
        scancode: Scancode,
        keymod: Mod,
        pressed: bool,
        repeat: bool,
    ) -> EventResponse {
        let Some(key) = into_egui_key(keycode) else {
            return EventResponse::default();
        };

        self.inner.on_key(
            key,
            into_egui_physical_key(scancode),
            pressed,
            repeat,
            into_egui_modifiers(keymod),
        )
    }

    /// Refreshes the cached sizes, pixel density and display scale from the
    /// live window. Call once per frame where the platform resizes the window
    /// without an event, as Android does on rotation.
    pub fn sync_window_size(&mut self, window: &Window) {
        self.window_size = window.size();
        self.pixel_density = window.pixel_density();
        self.inner
            .on_resized(window.size_in_pixels(), native_pixels_per_point(window));
    }
}

impl egui_sdl_core::Integration for State {
    fn take_egui_input(&mut self) -> egui::RawInput {
        State::take_egui_input(self)
    }

    fn handle_platform_output(&mut self, platform_output: egui::PlatformOutput) {
        State::handle_platform_output(self, platform_output)
    }
}

/// Returns drawable pixels per egui point before egui's zoom: the window's
/// display scale.
#[inline]
pub fn native_pixels_per_point(window: &Window) -> f32 {
    let scale = window.display_scale();
    if scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Returns drawable pixels per egui point: the display scale times egui's zoom.
#[inline]
pub fn pixels_per_point(egui_ctx: &egui::Context, window: &Window) -> f32 {
    egui_ctx.zoom_factor() * native_pixels_per_point(window)
}

#[inline]
pub fn into_egui_modifiers(m: Mod) -> Modifiers {
    egui_sdl_core::modifiers(
        m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
        m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
        m.intersects(Mod::LALTMOD | Mod::RALTMOD),
        m.intersects(Mod::LGUIMOD | Mod::RGUIMOD),
    )
}

#[inline]
fn into_sdl3_cursor(cursor_icon: egui::CursorIcon) -> SystemCursor {
    match cursor_icon {
        egui::CursorIcon::Crosshair => SystemCursor::Crosshair,
        egui::CursorIcon::Default => SystemCursor::Arrow,
        egui::CursorIcon::Grab => SystemCursor::Hand,
        egui::CursorIcon::Grabbing => SystemCursor::SizeAll,
        egui::CursorIcon::Move => SystemCursor::SizeAll,
        egui::CursorIcon::PointingHand => SystemCursor::Hand,
        egui::CursorIcon::ResizeHorizontal => SystemCursor::SizeWE,
        egui::CursorIcon::ResizeNeSw => SystemCursor::SizeNESW,
        egui::CursorIcon::ResizeNwSe => SystemCursor::SizeNWSE,
        egui::CursorIcon::ResizeVertical => SystemCursor::SizeNS,
        egui::CursorIcon::Text => SystemCursor::IBeam,
        egui::CursorIcon::NotAllowed | egui::CursorIcon::NoDrop => SystemCursor::No,
        egui::CursorIcon::Wait => SystemCursor::Wait,
        egui::CursorIcon::Progress => SystemCursor::WaitArrow,
        // No SDL system cursor for the rest.
        _ => SystemCursor::Arrow,
    }
}

#[inline]
pub fn into_egui_button(btn: MouseButton) -> Option<PointerButton> {
    match btn {
        MouseButton::Left => Some(egui::PointerButton::Primary),
        MouseButton::Middle => Some(egui::PointerButton::Middle),
        MouseButton::Right => Some(egui::PointerButton::Secondary),
        MouseButton::Unknown => None,
        MouseButton::X1 => Some(egui::PointerButton::Extra1),
        MouseButton::X2 => Some(egui::PointerButton::Extra2),
    }
}

pub fn into_egui_key(key: Keycode) -> Option<Key> {
    Some(match key {
        Keycode::Left => Key::ArrowLeft,
        Keycode::Up => Key::ArrowUp,
        Keycode::Right => Key::ArrowRight,
        Keycode::Down => Key::ArrowDown,

        Keycode::Escape => Key::Escape,
        Keycode::Tab => Key::Tab,
        Keycode::Backspace => Key::Backspace,
        Keycode::Space => Key::Space,
        Keycode::Return | Keycode::KpEnter => Key::Enter,

        Keycode::Insert => Key::Insert,
        Keycode::Home => Key::Home,
        Keycode::Delete => Key::Delete,
        Keycode::End => Key::End,
        Keycode::PageDown => Key::PageDown,
        Keycode::PageUp => Key::PageUp,

        Keycode::Kp0 | Keycode::_0 => Key::Num0,
        Keycode::Kp1 | Keycode::_1 => Key::Num1,
        Keycode::Kp2 | Keycode::_2 => Key::Num2,
        Keycode::Kp3 | Keycode::_3 => Key::Num3,
        Keycode::Kp4 | Keycode::_4 => Key::Num4,
        Keycode::Kp5 | Keycode::_5 => Key::Num5,
        Keycode::Kp6 | Keycode::_6 => Key::Num6,
        Keycode::Kp7 | Keycode::_7 => Key::Num7,
        Keycode::Kp8 | Keycode::_8 => Key::Num8,
        Keycode::Kp9 | Keycode::_9 => Key::Num9,

        Keycode::A => Key::A,
        Keycode::B => Key::B,
        Keycode::C => Key::C,
        Keycode::D => Key::D,
        Keycode::E => Key::E,
        Keycode::F => Key::F,
        Keycode::G => Key::G,
        Keycode::H => Key::H,
        Keycode::I => Key::I,
        Keycode::J => Key::J,
        Keycode::K => Key::K,
        Keycode::L => Key::L,
        Keycode::M => Key::M,
        Keycode::N => Key::N,
        Keycode::O => Key::O,
        Keycode::P => Key::P,
        Keycode::Q => Key::Q,
        Keycode::R => Key::R,
        Keycode::S => Key::S,
        Keycode::T => Key::T,
        Keycode::U => Key::U,
        Keycode::V => Key::V,
        Keycode::W => Key::W,
        Keycode::X => Key::X,
        Keycode::Y => Key::Y,
        Keycode::Z => Key::Z,

        Keycode::F1 => Key::F1,
        Keycode::F2 => Key::F2,
        Keycode::F3 => Key::F3,
        Keycode::F4 => Key::F4,
        Keycode::F5 => Key::F5,
        Keycode::F6 => Key::F6,
        Keycode::F7 => Key::F7,
        Keycode::F8 => Key::F8,
        Keycode::F9 => Key::F9,
        Keycode::F10 => Key::F10,
        Keycode::F11 => Key::F11,
        Keycode::F12 => Key::F12,

        Keycode::Minus | Keycode::KpMinus => Key::Minus,
        Keycode::Equals | Keycode::KpEquals => Key::Equals,
        Keycode::Plus | Keycode::KpPlus => Key::Plus,
        Keycode::Semicolon => Key::Semicolon,
        Keycode::Comma => Key::Comma,
        Keycode::Period | Keycode::KpPeriod => Key::Period,
        Keycode::Slash => Key::Slash,
        Keycode::Backslash => Key::Backslash,

        Keycode::Copy => Key::Copy,
        Keycode::Cut => Key::Cut,
        Keycode::Paste => Key::Paste,

        _ => {
            return None;
        }
    })
}

pub fn into_egui_physical_key(scancode: Scancode) -> Option<Key> {
    match scancode {
        Scancode::A => Some(Key::A),
        Scancode::B => Some(Key::B),
        Scancode::C => Some(Key::C),
        Scancode::D => Some(Key::D),
        Scancode::E => Some(Key::E),
        Scancode::F => Some(Key::F),
        Scancode::G => Some(Key::G),
        Scancode::H => Some(Key::H),
        Scancode::I => Some(Key::I),
        Scancode::J => Some(Key::J),
        Scancode::K => Some(Key::K),
        Scancode::L => Some(Key::L),
        Scancode::M => Some(Key::M),
        Scancode::N => Some(Key::N),
        Scancode::O => Some(Key::O),
        Scancode::P => Some(Key::P),
        Scancode::Q => Some(Key::Q),
        Scancode::R => Some(Key::R),
        Scancode::S => Some(Key::S),
        Scancode::T => Some(Key::T),
        Scancode::U => Some(Key::U),
        Scancode::V => Some(Key::V),
        Scancode::W => Some(Key::W),
        Scancode::X => Some(Key::X),
        Scancode::Y => Some(Key::Y),
        Scancode::Z => Some(Key::Z),

        Scancode::_0 => Some(Key::Num0),
        Scancode::_1 => Some(Key::Num1),
        Scancode::_2 => Some(Key::Num2),
        Scancode::_3 => Some(Key::Num3),
        Scancode::_4 => Some(Key::Num4),
        Scancode::_5 => Some(Key::Num5),
        Scancode::_6 => Some(Key::Num6),
        Scancode::_7 => Some(Key::Num7),
        Scancode::_8 => Some(Key::Num8),
        Scancode::_9 => Some(Key::Num9),

        Scancode::F1 => Some(Key::F1),
        Scancode::F2 => Some(Key::F2),
        Scancode::F3 => Some(Key::F3),
        Scancode::F4 => Some(Key::F4),
        Scancode::F5 => Some(Key::F5),
        Scancode::F6 => Some(Key::F6),
        Scancode::F7 => Some(Key::F7),
        Scancode::F8 => Some(Key::F8),
        Scancode::F9 => Some(Key::F9),
        Scancode::F10 => Some(Key::F10),
        Scancode::F11 => Some(Key::F11),
        Scancode::F12 => Some(Key::F12),

        Scancode::Up => Some(Key::ArrowUp),
        Scancode::Down => Some(Key::ArrowDown),
        Scancode::Left => Some(Key::ArrowLeft),
        Scancode::Right => Some(Key::ArrowRight),

        Scancode::Return => Some(Key::Enter),
        Scancode::Escape => Some(Key::Escape),
        Scancode::Backspace => Some(Key::Backspace),
        Scancode::Tab => Some(Key::Tab),
        Scancode::Space => Some(Key::Space),

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_input_area_covers_its_pixels_in_window_coordinates() {
        let area = egui::Rect::from_min_max(egui::pos2(101.0, 40.0), egui::pos2(104.0, 71.0));
        let rect = in_window_coordinates(area, 2.0);
        assert_eq!((rect.x, rect.y, rect.w, rect.h), (50, 20, 2, 16));
    }
}
