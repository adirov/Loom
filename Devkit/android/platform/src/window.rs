use crate::{activity, display::AndroidDisplay, pacing::Pacing, platform::stroke, signal};
use gpui::{
    BackdropEffect, Bounds, Capslock, DevicePixels, DrawOutcome, EffectBuild, EffectState, GpuSpecs, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, Pixels,
    PlatformAtlas, PlatformDisplay, PlatformInput, PlatformWindow, Point, RequestFrameOptions, Scene, Size, WindowAppearance, WindowBackgroundAppearance, WindowBounds, WindowCallbacks,
    WindowInsets, WindowVisibility, px, size,
};
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use ndk::{
    native_window::NativeWindow,
    trace::{Section, is_trace_enabled},
};
use raw_window_handle::{AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Surface(NativeWindow);

impl Surface {
    pub fn new(window: NativeWindow) -> Self {
        Self(window)
    }

    fn size(&self) -> Size<DevicePixels> {
        size(DevicePixels(self.0.width().max(1)), DevicePixels(self.0.height().max(1)))
    }

    fn config(&self) -> WgpuSurfaceConfig {
        WgpuSurfaceConfig { size: self.size(), transparent: false, preferred_present_mode: None }
    }
}

impl HasWindowHandle for Surface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = AndroidNdkWindowHandle::new(self.0.ptr().cast());
        Ok(unsafe { WindowHandle::borrow_raw(handle.into()) })
    }
}

impl HasDisplayHandle for Surface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(AndroidDisplayHandle::new().into()) })
    }
}

pub fn appearance() -> WindowAppearance {
    if activity::surroundings().chrome_dark { WindowAppearance::Dark } else { WindowAppearance::Light }
}

struct State {
    renderer: WgpuRenderer,
    surface: Option<Surface>,
    is_given_back: bool,
    size: Size<DevicePixels>,
    scale: f32,
    appearance: WindowAppearance,
    insets: WindowInsets,
}

pub struct WindowInner {
    pub callbacks: Rc<WindowCallbacks>,
    gpu: GpuContext,
    state: RefCell<State>,
    pointer: Cell<Point<Pixels>>,
    modifiers: Cell<Modifiers>,
    background: Cell<WindowBackgroundAppearance>,
    needs_frame: Cell<bool>,
    needs_redraw: Cell<bool>,
    pacing: RefCell<Pacing>,
    is_active: Cell<bool>,
    is_visible: Cell<bool>,
    is_closed: Cell<bool>,
}

impl WindowInner {
    pub fn is_closed(&self) -> bool {
        self.is_closed.get()
    }

    pub fn is_active(&self) -> bool {
        self.is_active.get()
    }

    pub fn attach(&self, surface: &Surface) {
        let mut state = self.state.borrow_mut();
        let attached = if state.is_given_back {
            state.renderer.recover(surface)
        } else {
            let gpu = self.gpu.borrow();
            let Some(context) = gpu.as_ref() else { return };
            state.renderer.replace_surface(surface, surface.config(), &context.instance)
        };
        match attached {
            Ok(()) => (state.surface, state.is_given_back) = (Some(surface.clone()), false),
            Err(error) => log::error!("surface: {error:#}"),
        }
        self.require_redraw();
    }

    pub fn detach(&self) {
        let mut state = self.state.borrow_mut();
        state.renderer.unconfigure_surface();
        state.surface = None;
    }

    pub fn give_back(&self) {
        let mut state = self.state.borrow_mut();
        if state.surface.is_some() || state.is_given_back {
            return;
        }
        state.renderer.forget_uploads();
        state.renderer.destroy();
        state.renderer.sprite_atlas().schedule_reclaim_poll();
        state.is_given_back = true;
    }

    fn require_redraw(&self) {
        self.needs_redraw.set(true);
        self.needs_frame.set(true);
    }

    pub fn update(&self, is_active: bool) {
        let (is_resized, is_recolored, is_visible, content, scale, moved) = {
            let mut state = self.state.borrow_mut();
            let size = state.surface.as_ref().map_or(state.size, Surface::size);
            let scale = activity::scale();
            let is_resized = size != state.size || scale != state.scale;
            if is_resized {
                state.renderer.update_drawable_size(size);
                (state.size, state.scale) = (size, scale);
            }
            let appearance = appearance();
            let is_recolored = std::mem::replace(&mut state.appearance, appearance) != appearance;
            let insets = activity::surroundings().window_insets(scale);
            let moved = (state.insets != insets).then(|| insets.clone());
            state.insets = insets;
            (is_resized, is_recolored, state.surface.is_some(), content_size(&state), scale, moved)
        };
        if is_resized {
            self.callbacks.resize.with(|callback| callback(content, scale));
            self.require_redraw();
        }
        if let Some(insets) = moved {
            self.callbacks.insets_changed.with(|callback| callback(insets));
        }
        if is_recolored {
            self.callbacks.appearance_changed.with(|callback| callback());
            self.require_redraw();
        }
        if self.is_visible.replace(is_visible) != is_visible {
            self.callbacks.visibility_change.with(|callback| callback(self.visibility()));
        }
        if self.is_active.replace(is_active) != is_active {
            self.callbacks.active_status_change.with(|callback| callback(is_active));
        }
    }

    fn visibility(&self) -> WindowVisibility {
        if self.is_visible.get() { WindowVisibility::Visible } else { WindowVisibility::Hidden }
    }

    pub fn dispatch(&self, input: PlatformInput) -> bool {
        match &input {
            PlatformInput::Touch(touch) => self.pointer.set(touch.position),
            PlatformInput::Scroll(scroll) => self.pointer.set(scroll.position),
            _ => {}
        }
        self.callbacks.dispatch_input(input)
    }

    pub fn change_modifiers(&self, modifiers: Modifiers) {
        if self.modifiers.replace(modifiers) != modifiers {
            self.dispatch(PlatformInput::ModifiersChanged(ModifiersChangedEvent { modifiers, capslock: Capslock::default() }));
        }
    }

    pub fn key(&self, keystroke: Keystroke, pressed: bool, is_held: bool) {
        self.change_modifiers(keystroke.modifiers);
        if !pressed {
            self.dispatch(PlatformInput::KeyUp(KeyUpEvent { keystroke }));
            return;
        }
        let is_command = keystroke.modifiers.control || keystroke.modifiers.platform;
        let text = keystroke.key_char.clone().filter(|_| !is_command);
        let is_handled = self.dispatch(PlatformInput::KeyDown(KeyDownEvent { keystroke, is_held, prefer_character_input: false }));
        if let Some(text) = text.filter(|_| !is_handled) {
            self.callbacks.input_handler.with(|handler| handler.replace_text_in_range(None, &text));
        }
    }

    pub fn press(&self, name: &str, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.key(stroke(name, modifiers), pressed, false);
        }
        self.change_modifiers(Modifiers::default());
    }

    fn wants_frame(&self) -> bool {
        self.needs_frame.get() && self.is_visible.get()
    }

    pub fn next_frame(&self) -> Option<Instant> {
        if !self.wants_frame() {
            return None;
        }
        let now = Instant::now();
        let mut pacing = self.pacing.borrow_mut();
        if pacing.ask(now) {
            signal::ask();
        }
        Some(pacing.next(now))
    }

    pub fn refreshed(&self) -> Option<Duration> {
        let mut pacing = self.pacing.borrow_mut();
        let is_measured = signal::take().is_some_and(|at| pacing.signal(at));
        let is_told = signal::interval().is_some_and(|interval| pacing.told(interval));
        (is_measured || is_told).then(|| pacing.interval())
    }

    pub fn finger_moved(&self) {
        self.pacing.borrow_mut().moved(Instant::now());
    }

    pub fn finger_left(&self) {
        self.pacing.borrow_mut().left();
    }

    pub fn worked(&self) {
        self.pacing.borrow_mut().worked(Instant::now());
    }

    pub fn show_frame(&self) {
        if !self.wants_frame() {
            return;
        }
        let Some(time) = self.pacing.borrow_mut().show(Instant::now()) else { return };
        let _frame = traced("Loom frame");
        self.recover();
        self.needs_frame.set(false);
        let force_render = self.needs_redraw.take();
        let options = RequestFrameOptions { require_presentation: force_render, force_render, ..RequestFrameOptions::default() };
        signal::at(time, || self.callbacks.request_frame.with(|callback| callback(options)));
    }

    fn recover(&self) {
        let mut state = self.state.borrow_mut();
        let State { renderer, surface: Some(surface), .. } = &mut *state else { return };
        if !renderer.device_lost() {
            return;
        }
        if let Err(error) = renderer.recover(surface) {
            log::error!("graphics: {error:#}");
        }
        self.needs_redraw.set(true);
    }

    fn draw(&self, scene: &Scene, required: bool) -> DrawOutcome {
        let mut state = self.state.borrow_mut();
        if state.surface.is_none() {
            return DrawOutcome::Deferred;
        }
        if !required && !self.needs_redraw.get() && state.renderer.shows(scene) {
            return DrawOutcome::Unchanged;
        }
        let is_presented = {
            let _draw = traced("Loom draw");
            state.renderer.draw(scene)
        };
        if state.renderer.needs_redraw() {
            self.require_redraw();
        }
        if is_presented {
            return DrawOutcome::Presented;
        }
        self.needs_frame.set(true);
        DrawOutcome::Deferred
    }
}

fn traced(name: &str) -> Option<Section> {
    is_trace_enabled().then(|| Section::new(name).ok()).flatten()
}

fn content_size(state: &State) -> Size<Pixels> {
    state.size.map(|side| px(side.0 as f32 / state.scale))
}

pub struct AndroidWindow {
    inner: Rc<WindowInner>,
    display: Rc<AndroidDisplay>,
}

impl AndroidWindow {
    pub fn new(gpu: GpuContext, surface: Surface, display: Rc<AndroidDisplay>) -> anyhow::Result<Self> {
        let renderer = WgpuRenderer::new(gpu.clone(), &surface, surface.config(), None)?;
        if let Some(specs) = renderer.gpu_specs() {
            log::info!("{specs:?}");
        }
        let scale = activity::scale();
        let insets = activity::surroundings().window_insets(scale);
        let state = State { renderer, size: surface.size(), surface: Some(surface), is_given_back: false, scale, appearance: appearance(), insets };
        let inner = WindowInner {
            callbacks: Rc::default(),
            gpu,
            state: RefCell::new(state),
            pointer: Cell::default(),
            modifiers: Cell::default(),
            background: Cell::new(WindowBackgroundAppearance::Opaque),
            needs_frame: Cell::new(true),
            needs_redraw: Cell::new(true),
            pacing: RefCell::default(),
            is_active: Cell::new(true),
            is_visible: Cell::new(true),
            is_closed: Cell::new(false),
        };
        Ok(Self { inner: Rc::new(inner), display })
    }

    pub fn inner(&self) -> Rc<WindowInner> {
        self.inner.clone()
    }
}

impl Drop for AndroidWindow {
    fn drop(&mut self) {
        self.inner.is_closed.set(true);
        self.inner.detach();
    }
}

impl HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::android())
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.content_size())
    }

    fn is_maximized(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        content_size(&self.inner.state.borrow())
    }

    fn insets(&self) -> WindowInsets {
        self.inner.state.borrow().insets.clone()
    }

    fn resize(&mut self, _size: Size<Pixels>) {}

    fn scale_factor(&self) -> f32 {
        self.inner.state.borrow().scale
    }

    fn appearance(&self) -> WindowAppearance {
        appearance()
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.display.clone())
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.inner.pointer.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.inner.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.inner.is_active()
    }

    fn visibility(&self) -> WindowVisibility {
        self.inner.visibility()
    }

    fn is_hovered(&self) -> bool {
        self.inner.is_active()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.inner.background.get()
    }

    fn set_background_appearance(&self, background: WindowBackgroundAppearance) {
        self.inner.background.set(background);
    }

    fn set_title(&mut self, _title: &str) {}

    fn minimize(&self) {
        activity::loom_android_leave();
    }

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        false
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let inner = Rc::downgrade(&self.inner);
        Some(Rc::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.needs_frame.set(true);
            }
        }))
    }

    fn callbacks(&self) -> Rc<WindowCallbacks> {
        self.inner.callbacks.clone()
    }

    fn draw(&self, scene: &Scene) -> DrawOutcome {
        self.inner.draw(scene, true)
    }

    fn draw_if_changed(&self, scene: &Scene) -> DrawOutcome {
        self.inner.draw(scene, false)
    }

    fn schedule_frame(&self) {
        self.inner.needs_frame.set(true);
    }

    fn sprite_atlas(&self) -> Rc<dyn PlatformAtlas> {
        self.inner.state.borrow().renderer.sprite_atlas().clone()
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.inner.state.borrow().renderer.gpu_specs()
    }

    fn supports_backdrop_effects(&self) -> bool {
        self.inner.state.borrow().renderer.supports_backdrop_effects()
    }

    fn prepare_backdrop_effect(&self, effect: &BackdropEffect) -> (EffectState, Option<EffectBuild>) {
        self.inner.state.borrow().renderer.prepare_backdrop_effect(effect)
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}
}
