//! Input state for one window: plain input in, [`egui::RawInput`] out.
//!
//! Positions arrive in drawable pixels; [`State`] divides them by the
//! pixels-per-point (native times egui's zoom) and maps them back through the
//! [`Rotation`]. Clipboard and cursor go through the binding's [`Platform`].

use crate::Rotation;
use egui::{Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, Vec2};

#[must_use]
#[derive(Clone, Copy, Debug, Default)]
pub struct EventResponse {
    /// If true, egui consumed this event, i.e. wants exclusive use of this event
    /// (e.g. a mouse click on an egui window, or entering text into a text field).
    ///
    /// For instance, if you use egui for a game, you should only
    /// pass on the events to your game when [`Self::consumed`] is `false`.
    ///
    /// Note that egui uses `tab` to move focus between elements, so this will always be `true` for tabs.
    pub consumed: bool,

    /// Do we need an egui refresh because of this event?
    pub repaint: bool,
}

/// The windowing system's side of a [`State`]: clipboard, cursor and text input.
pub trait Platform {
    /// Returns the clipboard's text, `None` when it cannot be read.
    fn clipboard_text(&mut self) -> Option<String>;

    /// Puts `text` on the clipboard; returns the reason on failure.
    fn set_clipboard_text(&mut self, text: &str) -> Result<(), String>;

    /// Shows `icon` as the mouse cursor; `None` releases the one shown, for the
    /// system default. Returns the reason on failure.
    fn set_cursor_icon(&mut self, icon: Option<egui::CursorIcon>) -> Result<(), String>;

    /// Puts `text` in the primary selection; returns the reason on failure.
    fn set_primary_selection_text(&mut self, text: &str) -> Result<(), String>;

    /// Starts text input with the input method placed at `area`, the text
    /// cursor in drawable pixels, or stops it for `None`. Returns the reason on failure.
    fn set_text_input_area(&mut self, area: Option<Rect>) -> Result<(), String>;
}

/// A touch, with its position in drawable pixels.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    pub device_id: egui::TouchDeviceId,
    pub id: egui::TouchId,
    pub phase: egui::TouchPhase,
    pub pos: Pos2,
    pub force: Option<f32>,
}

/// egui input state for one window (viewport).
pub struct State<P> {
    egui_ctx: egui::Context,
    egui_input: egui::RawInput,
    start_time: std::time::Instant,
    viewport_id: egui::ViewportId,
    pointer_pos_in_points: Option<egui::Pos2>,
    /// The finger currently driving synthesized pointer events. The first finger
    /// down becomes the pointer; extra fingers only feed multi-touch gestures so
    /// they don't emit phantom clicks. Cleared on its up/cancel.
    pointer_touch_id: Option<egui::TouchId>,
    /// The cursor last handed to the platform; `None` while the pointer is out.
    cursor_icon: Option<egui::CursorIcon>,
    /// The text input area last handed to the platform; `None` while stopped.
    text_input_area: Option<Rect>,
    /// The held modifier keys. egui 0.36 takes them as a `ModifiersChanged`
    /// event rather than a `RawInput` field, so the current set lives here.
    modifiers: egui::Modifiers,
    /// How far the frame is turned on its way to the window. The layout rect is
    /// the turned screen, and pointer positions come back through it.
    rotation: Rotation,
    // Drawable size in pixels, cached and refreshed on resize. `take_egui_input`
    // divides it by the *current* zoom each frame to rebuild `screen_rect`, so a
    // `set_zoom_factor` after construction is reflected without waiting for a
    // resize event (otherwise the UI lays out for the wrong rect until rotation).
    drawable_size: (u32, u32),
    platform: P,
}

/// A file dropped onto the window. egui 0.36 takes dropped files as a trait
/// object the integration owns; SDL hands over a path, and the bytes are read
/// from it on demand.
#[derive(Debug)]
struct SdlDroppedFile(std::path::PathBuf);

impl egui::DroppedFile for SdlDroppedFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

impl<P: Platform> State<P> {
    /// Creates the state for a drawable of `drawable_size` pixels, unturned.
    pub fn new(
        egui_ctx: egui::Context,
        viewport_id: egui::ViewportId,
        drawable_size: (u32, u32),
        native_pixels_per_point: f32,
        platform: P,
    ) -> Self {
        let egui_input = egui::RawInput {
            focused: false, // event will tell us when we have focus
            ..Default::default()
        };
        let mut state = State {
            egui_ctx,
            viewport_id,
            start_time: std::time::Instant::now(),
            egui_input,
            pointer_pos_in_points: None,
            pointer_touch_id: None,
            cursor_icon: None,
            text_input_area: None,
            modifiers: egui::Modifiers::default(),
            rotation: Rotation::None,
            drawable_size,
            platform,
        };
        state.on_resized(drawable_size, native_pixels_per_point);
        state
    }

    /// Lays egui out for the screen turned by `rotation` and maps pointer
    /// positions back into it; turning the painted frame is the painter's half.
    #[inline]
    pub fn set_rotation(&mut self, rotation: Rotation) {
        self.rotation = rotation;
    }

    #[inline]
    pub fn rotation(&self) -> Rotation {
        self.rotation
    }

    /// Drawable (physical pixel) size, cached and refreshed on resize.
    #[inline]
    pub fn drawable_size(&self) -> (u32, u32) {
        self.drawable_size
    }

    #[inline]
    pub fn pointer_pos_in_points(&self) -> Option<egui::Pos2> {
        self.pointer_pos_in_points
    }

    /// Drawable pixels per egui point before zoom, as last given to [`Self::on_resized`].
    #[inline]
    pub fn native_pixels_per_point(&self) -> f32 {
        self.egui_input
            .viewports
            .get(&self.viewport_id)
            .and_then(|v| v.native_pixels_per_point)
            .unwrap_or(1.0)
    }

    /// Drawable pixels per egui point: the cached native value times the live
    /// zoom, so a zoom change applies within the frame.
    #[inline]
    pub fn pixels_per_point(&self) -> f32 {
        self.egui_ctx.zoom_factor() * self.native_pixels_per_point()
    }

    /// Cap the texture size egui lays its font atlas out for, from the painter's
    /// own limit. egui defaults to 2048, past what handheld drivers accept, and
    /// the atlas is allocated before the first frame.
    #[inline]
    pub fn set_max_texture_side(&mut self, max_texture_side: Option<usize>) {
        self.egui_input.max_texture_side = max_texture_side;
    }

    #[inline]
    pub fn set_theme(&mut self, theme: egui::Theme) {
        self.egui_input.system_theme.replace(theme);
    }

    /// Records a new drawable size and native pixels-per-point.
    pub fn on_resized(&mut self, drawable_size: (u32, u32), native_pixels_per_point: f32) {
        self.drawable_size = drawable_size;
        self.egui_input
            .viewports
            .entry(self.viewport_id)
            .or_default()
            .native_pixels_per_point = Some(native_pixels_per_point);
        self.egui_input.screen_rect = self.screen_rect();
    }

    /// The turned screen in points; `None` while the drawable is empty.
    fn screen_rect(&self) -> Option<Rect> {
        let ppp = self.pixels_per_point();
        if ppp <= 0.0 {
            return None;
        }
        let points = egui::vec2(self.drawable_size.0 as f32, self.drawable_size.1 as f32) / ppp;
        // The screen egui lays out for is the *turned* one: a quarter
        // turn trades width for height.
        (points.x > 0.0 && points.y > 0.0)
            .then(|| Rect::from_min_size(Pos2::ZERO, self.rotation.screen_size(points)))
    }

    /// Applies egui's output: cursor, clipboard, primary selection, text input
    /// area, clicked links.
    #[inline]
    pub fn handle_platform_output(&mut self, platform_output: egui::PlatformOutput) {
        for command in &platform_output.commands {
            match command {
                egui::OutputCommand::CopyText(text) => {
                    let result = self.platform.set_clipboard_text(text);

                    if result.is_err() {
                        log::warn!("Failed to set copied text to clipboard");
                    }
                }
                egui::OutputCommand::TextSelectionSettled(text) => {
                    if let Err(e) = self.platform.set_primary_selection_text(text) {
                        log::warn!("Failed to set primary selection: {e}");
                    }
                }
                egui::OutputCommand::CopyImage(_color_image) => {
                    log::warn!("CopyImage is not supported")
                }
                egui::OutputCommand::OpenUrl(_url) => {
                    #[cfg(feature = "links")]
                    if let Err(err) = webbrowser::open(&_url.url) {
                        log::warn!("Failed to open url: {}", err);
                    }

                    #[cfg(not(feature = "links"))]
                    {
                        log::warn!("Cannot open url - feature \"links\" not enabled.");
                    }
                }
            }
        }

        self.set_cursor_icon(platform_output.cursor_icon);
        let text_input_area = platform_output
            .ime
            .map(|ime| self.rect_in_pixels(ime.cursor_rect));
        self.set_text_input_area(text_input_area);
    }

    /// Prepare for a new frame by extracting the accumulated input,
    ///
    /// as well as setting [the time](egui::RawInput::time)
    ///
    /// You need to set [`egui::RawInput::viewports`] yourself though.
    #[inline]
    pub fn take_egui_input(&mut self) -> egui::RawInput {
        self.egui_input.time = Some(self.start_time.elapsed().as_secs_f64());
        // Tell egui which viewport is now active:
        self.egui_input.viewport_id = self.viewport_id;

        // Rebuild `screen_rect` from the cached drawable size and the *current*
        // zoom factor every frame. `screen_rect` is in points (pixels / ppp), and
        // ppp depends on `zoom_factor`, which the embedder can change after `new`
        // (e.g. a HiDPI `set_zoom_factor` on Android). Recomputing here keeps the
        // layout rect correct without needing a resize event to trigger it.
        if let Some(screen_rect) = self.screen_rect() {
            self.egui_input.screen_rect = Some(screen_rect);
        }

        self.egui_input.take()
    }

    /// Converts drawable pixels to egui points, back through the rotation: egui
    /// laid the frame out for the turned screen, so that is where a press lands.
    #[inline]
    fn pos_in_points(&self, pixels: Pos2) -> egui::Pos2 {
        let (scale, window) = self.scale_and_window();
        self.rotation.from_window(pixels / scale, window)
    }

    /// Converts a rect egui laid out to drawable pixels, through the rotation.
    fn rect_in_pixels(&self, rect: Rect) -> Rect {
        let (scale, window) = self.scale_and_window();
        let rect = self.rotation.rect_to_window(rect, window);
        Rect::from_min_max(rect.min * scale, rect.max * scale)
    }

    /// Returns the pixels-per-point, `1.0` when it is not positive, and the
    /// window's size in points at that scale.
    fn scale_and_window(&self) -> (f32, Vec2) {
        let ppp = self.pixels_per_point();
        let scale = if ppp > 0.0 { ppp } else { 1.0 };
        let window = egui::vec2(self.drawable_size.0 as f32, self.drawable_size.1 as f32) / scale;
        (scale, window)
    }

    /// Feeds a pointer move to `pos`, in drawable pixels.
    pub fn on_pointer_moved(&mut self, pos: Pos2) -> EventResponse {
        let pos = self.pos_in_points(pos);
        self.pointer_pos_in_points = Some(pos);
        self.egui_input.events.push(egui::Event::PointerMoved(pos));
        EventResponse {
            repaint: true,
            consumed: self.egui_ctx.egui_is_using_pointer(),
        }
    }

    /// Feeds a press or release of `button` at `pos`, in drawable pixels.
    pub fn on_pointer_button(
        &mut self,
        button: PointerButton,
        pressed: bool,
        pos: Pos2,
    ) -> EventResponse {
        let pos = self.pos_in_points(pos);
        self.pointer_pos_in_points = Some(pos);
        self.egui_input.events.push(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: self.modifiers,
        });
        EventResponse {
            repaint: true,
            consumed: self.egui_ctx.egui_wants_pointer_input(),
        }
    }

    /// Feeds the pointer leaving the window.
    pub fn on_pointer_gone(&mut self) -> EventResponse {
        self.pointer_pos_in_points = None;
        self.egui_input.events.push(egui::Event::PointerGone);
        EventResponse {
            repaint: true,
            consumed: false,
        }
    }

    /// Feeds a wheel turn; the held modifiers make it a zoom or a sideways scroll.
    pub fn on_mouse_wheel(
        &mut self,
        delta: Vec2,
        unit: MouseWheelUnit,
        source: MouseWheelSource,
    ) -> EventResponse {
        if self.modifiers.command {
            // zoom
            let delta = (delta.y / 125.0).exp();
            self.egui_input.events.push(egui::Event::Zoom(delta));
        } else if self.modifiers.shift {
            // horizontal scroll
            self.egui_input.events.push(egui::Event::MouseWheel {
                unit,
                delta: egui::vec2(delta.x + delta.y, 0.0),
                phase: egui::TouchPhase::Move,
                source,
                modifiers: self.modifiers,
            });
        } else {
            // regular scroll
            self.egui_input.events.push(egui::Event::MouseWheel {
                unit,
                delta,
                phase: egui::TouchPhase::Move,
                source,
                modifiers: self.modifiers,
            });
        }
        EventResponse {
            repaint: true,
            consumed: self.egui_ctx.egui_wants_pointer_input(),
        }
    }

    /// Feeds a key press or release with the modifiers held at the time; a
    /// clipboard key or command shortcut also copies, cuts or pastes.
    pub fn on_key(
        &mut self,
        key: Key,
        physical_key: Option<Key>,
        pressed: bool,
        repeat: bool,
        modifiers: Modifiers,
    ) -> EventResponse {
        if modifiers != self.modifiers {
            self.modifiers = modifiers;
            // Before the key event, so egui reads the key under the new set.
            self.egui_input
                .events
                .push(egui::Event::ModifiersChanged(modifiers));
        }
        self.egui_input.events.push(egui::Event::Key {
            key,
            physical_key,
            pressed,
            repeat,
            modifiers: self.modifiers,
        });
        // When pressing the Tab key, egui focuses the first focusable element, hence Tab always consumes.
        let consumed = self.egui_ctx.egui_wants_keyboard_input() || key == Key::Tab;

        if pressed {
            let command = self.modifiers.command;
            if key == Key::Copy || (command && key == Key::C) {
                self.egui_input.events.push(egui::Event::Copy);
            } else if key == Key::Cut || (command && key == Key::X) {
                self.egui_input.events.push(egui::Event::Cut);
            } else if key == Key::Paste || (command && key == Key::V) {
                if let Some(contents) = self.platform.clipboard_text() {
                    self.egui_input.events.push(egui::Event::Text(contents));
                }
            }
        }

        EventResponse {
            repaint: true,
            consumed,
        }
    }

    /// Feeds typed text.
    pub fn on_text(&mut self, text: &str) -> EventResponse {
        let mut resp = EventResponse {
            consumed: true,
            repaint: false,
        };
        if !text.is_empty() {
            // On some platforms we get here when the user presses Cmd-C (copy), ctrl-W, etc.
            // We need to ignore these characters that are side-effects of commands.
            let is_cmd = self.modifiers.ctrl || self.modifiers.command || self.modifiers.mac_cmd;

            if !is_cmd {
                self.egui_input
                    .events
                    .push(egui::Event::Text(text.to_owned()));

                resp.repaint = true;
            }
        }

        resp
    }

    /// Feeds a file dropped onto the window.
    pub fn on_dropped_file(&mut self, path: std::path::PathBuf) -> EventResponse {
        self.egui_input
            .dropped_files
            .push(std::sync::Arc::new(SdlDroppedFile(path)));
        EventResponse {
            repaint: true,
            consumed: false,
        }
    }

    /// Feeds the window gaining or losing keyboard focus.
    pub fn on_focus(&mut self, focused: bool) -> EventResponse {
        self.egui_input.focused = focused;
        self.egui_input
            .events
            .push(egui::Event::WindowFocused(focused));
        EventResponse {
            repaint: true,
            consumed: false,
        }
    }

    /// Feeds a touch; the first finger down also drives the pointer.
    pub fn on_touch(&mut self, touch: Touch) -> EventResponse {
        let consumed = match touch.phase {
            egui::TouchPhase::Start | egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                self.egui_ctx.egui_wants_pointer_input()
            }
            egui::TouchPhase::Move => self.egui_ctx.egui_is_using_pointer(),
        };

        let pos = self.pos_in_points(touch.pos);
        self.egui_input.events.push(egui::Event::Touch {
            device_id: touch.device_id,
            id: touch.id,
            phase: touch.phase,
            pos,
            force: touch.force,
        });

        // egui's widget layer reacts to pointer events, not raw touch events, so
        // synthesize a primary-button pointer stream from the first finger (the
        // same thing egui-winit does). Without this, taps never click buttons on
        // platforms where the windowing layer doesn't synthesize mouse events from
        // touch (e.g. Android with SDL_TOUCH_MOUSE_EVENTS off). Extra fingers are
        // left to the multi-touch event above so they don't emit phantom presses.
        match touch.phase {
            egui::TouchPhase::Start if self.pointer_touch_id.is_none() => {
                self.pointer_touch_id = Some(touch.id);
                self.pointer_pos_in_points = Some(pos);
                // Move to the press point first so egui has a current pointer pos.
                self.egui_input.events.push(egui::Event::PointerMoved(pos));
                self.egui_input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: self.modifiers,
                });
            }
            egui::TouchPhase::Move if self.pointer_touch_id == Some(touch.id) => {
                self.pointer_pos_in_points = Some(pos);
                self.egui_input.events.push(egui::Event::PointerMoved(pos));
            }
            egui::TouchPhase::End | egui::TouchPhase::Cancel
                if self.pointer_touch_id == Some(touch.id) =>
            {
                self.pointer_touch_id = None;
                if touch.phase == egui::TouchPhase::End {
                    self.egui_input.events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: self.modifiers,
                    });
                }
                // A touch pointer has no hover position once lifted; tell egui it's
                // gone so the next press starts a fresh interaction.
                self.egui_input.events.push(egui::Event::PointerGone);
                self.pointer_pos_in_points = None;
            }
            _ => {}
        }

        EventResponse {
            repaint: true,
            consumed,
        }
    }

    #[inline]
    fn set_cursor_icon(&mut self, cursor_icon: egui::CursorIcon) {
        let icon = self.pointer_pos_in_points.is_some().then_some(cursor_icon);
        if self.cursor_icon == icon {
            return;
        }
        self.cursor_icon = icon;
        if let Err(e) = self.platform.set_cursor_icon(icon) {
            log::warn!("Failed to set cursor: {e}")
        }
    }

    fn set_text_input_area(&mut self, area: Option<Rect>) {
        if self.text_input_area == area {
            return;
        }
        self.text_input_area = area;
        if let Err(e) = self.platform.set_text_input_area(area) {
            log::warn!("Failed to set text input: {e}")
        }
    }
}

/// Returns the egui modifiers for the held modifier keys; either control or
/// the GUI key counts as the command key.
#[inline]
pub fn modifiers(ctrl: bool, shift: bool, alt: bool, gui: bool) -> Modifiers {
    Modifiers {
        alt,
        ctrl,
        shift,
        mac_cmd: gui,
        command: ctrl || gui,
    }
}

impl<P: Platform> crate::Integration for State<P> {
    fn take_egui_input(&mut self) -> egui::RawInput {
        State::take_egui_input(self)
    }

    fn handle_platform_output(&mut self, platform_output: egui::PlatformOutput) {
        State::handle_platform_output(self, platform_output)
    }
}
