//! State management for egui + SDL2 integration.
//!
//! This module provides [`State`], which is responsible for translating
//! SDL2 events and window data into egui input/output.
//! Each SDL2 window (viewport) should have its own [`State`] instance.
//!
//!  # Usage
//! Typical usage is to:
//! 1. Create a [`State`] from an SDL2 [`Window`]
//! 2. Call [`State::on_event`] for every SDL2 event
//! 3. Retrieve input via [`State::take_egui_input`] before each frame
//! 4. Run your egui UI code
//! 5. Apply [`egui::PlatformOutput`] (cursor, clipboard, etc.)
//!
use egui::{Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton};
pub use egui_sdl_core::EventResponse;
use sdl2::event::WindowEvent;
use sdl2::keyboard::Keycode;
use sdl2::keyboard::Mod;
use sdl2::keyboard::Scancode;
use sdl2::mouse::{Cursor, MouseButton, MouseWheelDirection, SystemCursor};
use sdl2::video::Window;

/// Handles the integration between egui and a sdl2 Window.
///
/// Instantiate one of these per viewport/window.
pub struct State {
    inner: egui_sdl_core::State<SdlPlatform>,
    window_size: (u32, u32), // cache value and update on events
}

/// SDL2's clipboard, and the cursor shown over the window.
struct SdlPlatform {
    clipboard: sdl2::clipboard::ClipboardUtil,
    cursor: Option<Cursor>, // keep reference
}

impl egui_sdl_core::Platform for SdlPlatform {
    fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard.clipboard_text().ok()
    }

    fn set_clipboard_text(&mut self, text: &str) -> Result<(), String> {
        self.clipboard.set_clipboard_text(text)
    }

    fn set_cursor_icon(&mut self, icon: Option<egui::CursorIcon>) -> Result<(), String> {
        let Some(icon) = icon else {
            self.cursor = None;
            return Ok(());
        };
        match Cursor::from_system(into_sdl2_cursor(icon)) {
            Ok(cursor) => {
                cursor.set();
                self.cursor = Some(cursor);
                Ok(())
            }
            Err(e) => {
                self.cursor = None;
                Err(e)
            }
        }
    }

    fn set_primary_selection_text(&mut self, _text: &str) -> Result<(), String> {
        // Ignored: SDL's PRIMARY selection API would raise the minimum SDL version.
        Ok(())
    }

    fn set_text_input_area(&mut self, _area: Option<egui::Rect>) -> Result<(), String> {
        // Left alone: SDL2 starts text input itself where there is no screen keyboard.
        Ok(())
    }
}

impl State {
    pub fn new(window: &Window, egui_ctx: egui::Context, viewport_id: egui::ViewportId) -> Self {
        let platform = SdlPlatform {
            clipboard: window.subsystem().clipboard(),
            cursor: None,
        };
        let inner = egui_sdl_core::State::new(
            egui_ctx,
            viewport_id,
            window.drawable_size(),
            native_pixels_per_point(window),
            platform,
        );

        State {
            inner,
            window_size: window.size(),
        }
    }

    /// Present the UI at a quarter turn to the window, for a panel that is not
    /// mounted the way it is read.
    ///
    /// This is the half of the turn that egui sees: the layout rect becomes the
    /// turned screen, and pointer positions are mapped back into it. The other
    /// half is the backend's — see [`crate::EguiWindow::set_rotation`], which
    /// sets both.
    #[inline]
    pub fn set_rotation(&mut self, rotation: crate::Rotation) {
        self.inner.set_rotation(rotation);
    }

    #[inline]
    pub fn rotation(&self) -> crate::Rotation {
        self.inner.rotation()
    }

    #[inline]
    pub fn get_window_size(&self) -> (u32, u32) {
        self.window_size
    }

    /// Drawable (physical pixel) size, cached and refreshed on resize.
    ///
    /// This is the size a GPU backend should use for its viewport/framebuffer:
    /// on HiDPI it differs from [`Self::get_window_size`] (logical points).
    #[inline]
    pub fn get_drawable_size(&self) -> (u32, u32) {
        self.inner.drawable_size()
    }

    #[inline]
    pub fn get_pointer_pos_in_points(&self) -> Option<egui::Pos2> {
        self.inner.pointer_pos_in_points()
    }

    /// Cap the texture size egui lays its font atlas out for, from the painter's
    /// own limit. egui defaults to 2048, past what handheld drivers accept, and
    /// the atlas is allocated before the first frame.
    #[inline]
    pub fn set_max_texture_side(&mut self, max_texture_side: Option<usize>) {
        self.inner.set_max_texture_side(max_texture_side);
    }

    #[inline]
    pub fn set_theme(&mut self, theme: egui::Theme) {
        self.inner.set_theme(theme);
    }

    /// Applies egui's output: cursor, clipboard, clicked links.
    #[inline]
    pub fn handle_platform_output(&mut self, platform_output: egui::PlatformOutput) {
        self.inner.handle_platform_output(platform_output);
    }

    /// Prepare for a new frame by extracting the accumulated input,
    ///
    /// as well as setting [the time](egui::RawInput::time)
    ///
    /// You need to set [`egui::RawInput::viewports`] yourself though.
    #[inline]
    pub fn take_egui_input(&mut self) -> egui::RawInput {
        self.inner.take_egui_input()
    }

    /// Converts window coordinates to drawable pixels at the cached native
    /// pixels-per-point the layout uses.
    #[inline]
    fn pixels(&self, x: f32, y: f32) -> egui::Pos2 {
        // SDL reports window coordinates, and ppp converts drawable pixels.
        egui::pos2(x, y) * self.inner.native_pixels_per_point()
    }

    /// Call this when there is a new event.
    ///
    /// The result can be extracted with [`Self::take_egui_input`].
    pub fn on_event(
        &mut self,
        window: &sdl2::video::Window,
        event: &sdl2::event::Event,
    ) -> EventResponse {
        use sdl2::event::Event::*;
        match event {
            Window { win_event, .. } => self.on_window_event(*win_event, window),
            MouseButtonDown {
                mouse_btn, x, y, ..
            } => self.on_mouse_button_event(*mouse_btn, true, *x, *y),
            MouseButtonUp {
                mouse_btn, x, y, ..
            } => self.on_mouse_button_event(*mouse_btn, false, *x, *y),
            MouseMotion { x, y, .. } => {
                let pos = self.pixels(*x as f32, *y as f32);
                self.inner.on_pointer_moved(pos)
            }
            MouseWheel {
                x,
                y,
                precise_x,
                precise_y,
                direction,
                ..
            } => {
                // An older SDL leaves the precise deltas zero.
                let precise = egui::vec2(*precise_x, *precise_y);
                let delta = if precise == egui::Vec2::ZERO {
                    egui::vec2(*x as f32, *y as f32)
                } else {
                    precise
                };
                let delta = match direction {
                    MouseWheelDirection::Flipped => -delta,
                    _ => delta,
                };
                // SDL2 does not tell a wheel from a trackpad.
                self.inner
                    .on_mouse_wheel(delta, MouseWheelUnit::Line, MouseWheelSource::Unknown)
            }
            KeyUp {
                keycode: Some(kc),
                scancode: Some(sc),
                keymod,
                repeat,
                ..
            } => self.on_keyboard_event(*kc, *sc, *keymod, false, *repeat),
            KeyDown {
                keycode: Some(kc),
                scancode: Some(sc),
                keymod,
                repeat,
                ..
            } => self.on_keyboard_event(*kc, *sc, *keymod, true, *repeat),
            TextInput { text, .. } => self.inner.on_text(text),
            DropFile { filename, .. } => self
                .inner
                .on_dropped_file(std::path::PathBuf::from(filename)),
            FingerDown {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(TouchInfo {
                phase: egui::TouchPhase::Start,
                touch_id: *touch_id,
                finger_id: *finger_id,
                x: *x,
                y: *y,
                pressure: *pressure,
            }),
            FingerUp {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(TouchInfo {
                phase: egui::TouchPhase::End,
                touch_id: *touch_id,
                finger_id: *finger_id,
                x: *x,
                y: *y,
                pressure: *pressure,
            }),
            FingerMotion {
                touch_id,
                finger_id,
                x,
                y,
                pressure,
                ..
            } => self.on_touch(TouchInfo {
                phase: egui::TouchPhase::Move,
                touch_id: *touch_id,
                finger_id: *finger_id,
                x: *x,
                y: *y,
                pressure: *pressure,
            }),
            _ => EventResponse::default(),
        }
    }

    #[inline]
    fn on_touch(&mut self, info: TouchInfo) -> EventResponse {
        // Fingers come normalized to the window. The cached size shares one basis
        // with the cached ppp, so a touch mid-resize still lands where it was.
        let (draw_w, draw_h) = self.inner.drawable_size();
        self.inner.on_touch(egui_sdl_core::Touch {
            device_id: egui::TouchDeviceId(info.touch_id as u64),
            id: egui::TouchId::from(info.finger_id as u64),
            phase: info.phase,
            pos: egui::pos2(info.x * draw_w as f32, info.y * draw_h as f32),
            force: Some(info.pressure),
        })
    }

    fn on_window_event(&mut self, event: WindowEvent, window: &Window) -> EventResponse {
        match event {
            WindowEvent::Minimized
            | WindowEvent::Maximized
            | WindowEvent::Resized(_, _)
            | WindowEvent::SizeChanged(_, _) => {
                self.sync_window_size(window);
                EventResponse {
                    repaint: true,
                    consumed: false,
                }
            }
            WindowEvent::Shown
            | WindowEvent::Hidden
            | WindowEvent::Exposed
            | WindowEvent::Moved(_, _)
            | WindowEvent::Restored
            | WindowEvent::Enter
            | WindowEvent::Close => EventResponse {
                consumed: false,
                repaint: true,
            },
            WindowEvent::Leave => self.inner.on_pointer_gone(),
            WindowEvent::TakeFocus | WindowEvent::FocusGained => self.inner.on_focus(true),
            WindowEvent::FocusLost => self.inner.on_focus(false),
            WindowEvent::HitTest
            | WindowEvent::ICCProfChanged
            | WindowEvent::DisplayChanged(_)
            | WindowEvent::None => EventResponse::default(),
        }
    }

    fn on_mouse_button_event(
        &mut self,
        button: MouseButton,
        pressed: bool,
        x: i32,
        y: i32,
    ) -> EventResponse {
        let Some(button) = into_egui_button(button) else {
            return EventResponse::default();
        };

        let pos = self.pixels(x as f32, y as f32);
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

    /// Refresh the cached window/drawable size and native pixels-per-point from
    /// the live window. Call once per frame so an orientation change is reflected
    /// even when the platform doesn't deliver a size-changed event (Android is
    /// unreliable here — the surface can resize on rotation without an event).
    #[inline]
    pub fn sync_window_size(&mut self, window: &Window) {
        self.window_size = window.size();
        self.inner
            .on_resized(window.drawable_size(), native_pixels_per_point(window));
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

#[inline]
pub fn poiner_pos_in_points(
    egui_ctx: &egui::Context,
    window: &Window,
    x: f32,
    y: f32,
) -> egui::Pos2 {
    let pixels_per_point = pixels_per_point(egui_ctx, window);
    // SDL reports window coordinates, and ppp converts drawable pixels.
    let pixels = egui::pos2(x, y) * native_pixels_per_point(window);
    pixels / pixels_per_point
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
fn into_sdl2_cursor(cursor_icon: egui::CursorIcon) -> SystemCursor {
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
        //There doesn't seem to be a suitable SDL equivalent...
        _ => SystemCursor::Arrow,
    }
}

#[inline]
pub fn screen_size_in_pixels(window: &Window) -> egui::Vec2 {
    let (width, height) = window.drawable_size();
    egui::vec2(width as f32, height as f32)
}

#[inline]
pub fn pixels_per_point(egui_ctx: &egui::Context, window: &Window) -> f32 {
    let native_pixels_per_point = native_pixels_per_point(window);
    let egui_zoom_factor = egui_ctx.zoom_factor();
    egui_zoom_factor * native_pixels_per_point
}

#[inline]
pub fn native_pixels_per_point(window: &Window) -> f32 {
    let (win_w, win_h) = window.size();
    let (draw_w, _draw_h) = window.drawable_size();

    if win_w > 0 && win_h > 0 {
        draw_w as f32 / win_w as f32
    } else {
        1.0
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

        Keycode::Kp0 | Keycode::Num0 => Key::Num0,
        Keycode::Kp1 | Keycode::Num1 => Key::Num1,
        Keycode::Kp2 | Keycode::Num2 => Key::Num2,
        Keycode::Kp3 | Keycode::Num3 => Key::Num3,
        Keycode::Kp4 | Keycode::Num4 => Key::Num4,
        Keycode::Kp5 | Keycode::Num5 => Key::Num5,
        Keycode::Kp6 | Keycode::Num6 => Key::Num6,
        Keycode::Kp7 | Keycode::Num7 => Key::Num7,
        Keycode::Kp8 | Keycode::Num8 => Key::Num8,
        Keycode::Kp9 | Keycode::Num9 => Key::Num9,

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

        Scancode::Num0 => Some(Key::Num0),
        Scancode::Num1 => Some(Key::Num1),
        Scancode::Num2 => Some(Key::Num2),
        Scancode::Num3 => Some(Key::Num3),
        Scancode::Num4 => Some(Key::Num4),
        Scancode::Num5 => Some(Key::Num5),
        Scancode::Num6 => Some(Key::Num6),
        Scancode::Num7 => Some(Key::Num7),
        Scancode::Num8 => Some(Key::Num8),
        Scancode::Num9 => Some(Key::Num9),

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

struct TouchInfo {
    phase: egui::TouchPhase,
    touch_id: i64,
    finger_id: i64,
    x: f32,
    y: f32,
    pressure: f32,
}
