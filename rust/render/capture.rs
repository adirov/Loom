use super::{Damage, Error, Input, Presenter, Revision, Surface, media, text};
use gpui::{
    AnyWindowHandle, AppContext, Context, IntoElement, Render, Styled, TestAppContext, Window,
    canvas, px, size,
};
use std::{cell::RefCell, rc::Rc};

struct Page(Rc<RefCell<Presenter>>, Option<u32>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let presenter = self.0.clone();
        let background = self.1;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, app| {
                if let Some(color) = background {
                    window.paint_quad(gpui::fill(bounds, gpui::rgba(color)));
                }
                presenter.borrow_mut().paint(window, app)
            },
        )
        .size_full()
    }
}

#[derive(Default)]
pub struct CaptureHistory {
    exits: super::exit_groups::Groups,
    swaps: super::swap_groups::Groups,
    blocks: Rc<text::batch::Retained>,
}

impl CaptureHistory {
    fn exchange(&mut self, presenter: &mut Presenter) {
        std::mem::swap(&mut self.exits, &mut presenter.exits);
        std::mem::swap(&mut self.swaps, &mut presenter.swaps);
        std::mem::swap(&mut self.blocks, &mut presenter.blocks);
    }
}

pub struct Capture {
    context: TestAppContext,
    handle: Option<AnyWindowHandle>,
    presenter: Rc<RefCell<Presenter>>,
    surface: Surface,
    background: Option<u32>,
}

impl Capture {
    pub fn open(width: f32, height: f32, scale: f32) -> Result<Self, Error> {
        Self::open_on(width, height, scale, None)
    }

    pub fn open_on(
        width: f32,
        height: f32,
        scale: f32,
        background: Option<u32>,
    ) -> Result<Self, Error> {
        let surface = Surface {
            width,
            height,
            scale,
            effects: false,
        };
        surface.validate()?;
        let context = crate::desktop::window::capture_context();
        text::install(Rc::new(gpui::WindowTextSystem::new(
            context.text_system().clone(),
        )));
        Ok(Self {
            context,
            handle: None,
            presenter: Rc::new(RefCell::new(Presenter::default())),
            surface,
            background,
        })
    }

    fn first_draw(
        &mut self,
        revision: Revision,
        input: Input<'_>,
        checkpoint: bool,
    ) -> Result<AnyWindowHandle, Error> {
        let presenter = self.presenter.clone();
        let surface = self.surface;
        let background = self.background;
        let mut result = Ok(());
        let mut effects = false;
        let mut provisional = None;
        let handle = self
            .context
            .open_headless_window(
                size(px(surface.width), px(surface.height)),
                |window, app| {
                    text::install(window.text_system().clone());
                    effects = window.supports_backdrop_effects() && super::glass::is_allowed();
                    if !cfg!(target_os = "macos") {
                        let initial = Surface {
                            effects,
                            scale: window.scale_factor(),
                            ..surface
                        };
                        provisional = Some(initial.scale);
                        result = presenter
                            .borrow_mut()
                            .update(initial, revision, input)
                            .map(|_| ());
                    }
                    app.new(|_| Page(presenter, background))
                },
            )
            .map_err(|_| Error::Surface)?
            .into();
        self.surface.effects = effects;
        self.handle = Some(handle);
        self.context
            .platform()
            .window(handle)
            .ok_or(Error::Surface)?
            .simulate_scale_factor_change(surface.scale);
        if checkpoint && provisional.is_some_and(|scale| scale != surface.scale) {
            // A checkpoint is a window of its own, drawn once in Swift. The
            // first update ran at the scale the window had before it was
            // resized and nothing shows it, so a blur drawn at the real scale
            // is the first one of its frame and not one that moved.
            self.presenter.borrow_mut().forget_blurs();
        }
        result?;
        Ok(handle)
    }

    #[cfg(test)]
    pub(super) fn pose(&mut self, pose: super::Pose) {
        self.presenter.borrow_mut().pose(pose, std::iter::empty());
    }

    pub fn render_checkpoint<'a>(
        &mut self,
        history: &mut CaptureHistory,
        revision: Revision,
        input: impl Into<Input<'a>>,
    ) -> Result<Option<image::RgbaImage>, Error> {
        history.exchange(&mut self.presenter.borrow_mut());
        let image = self.render_as(revision, input, true);
        history.exchange(&mut self.presenter.borrow_mut());
        image
    }

    pub fn render<'a>(
        &mut self,
        revision: Revision,
        input: impl Into<Input<'a>>,
    ) -> Result<Option<image::RgbaImage>, Error> {
        self.render_as(revision, input, false)
    }

    fn render_as<'a>(
        &mut self,
        revision: Revision,
        input: impl Into<Input<'a>>,
        checkpoint: bool,
    ) -> Result<Option<image::RgbaImage>, Error> {
        if self.presenter.borrow().last == Some((self.surface, revision)) {
            return Ok(None);
        }
        let input = input.into();
        let first = self.handle.is_none();
        let handle = match self.handle {
            Some(handle) => handle,
            None => self.first_draw(revision, input, checkpoint)?,
        };
        let damage = self
            .context
            .update_window(handle, |_, window, app| {
                text::install(window.text_system().clone());
                media::sweep(app, window);
                let damage = self
                    .presenter
                    .borrow_mut()
                    .update_scene(self.surface, revision, input, Some(super::damage::any));
                media::read_asked();
                damage
            })
            .map_err(|_| Error::Surface)??;
        if !first && damage == Damage::None {
            return Ok(None);
        }
        self.expose().map(Some)
    }

    #[cfg(test)]
    pub(super) fn blurs_on_the_graphics_card(&self) -> usize {
        let presenter = self.presenter.borrow();
        let items = presenter.scene.as_ref().map_or(&[][..], |scene| scene.items());
        items
            .iter()
            .filter(|item| {
                matches!(
                    item.shape,
                    super::Shape::Group(crate::desktop::group::Group::Blur(_), _)
                )
            })
            .count()
    }

    #[cfg(test)]
    pub(super) fn replayed(&self) -> usize {
        self.presenter.borrow().rows[0].replayed()
    }

    pub fn retried_media(&self) -> Vec<loom_render::runtime::DisplayLayer> {
        self.presenter.borrow().retried_media.clone()
    }

    pub fn swapped_media(&self) -> Vec<String> {
        self.presenter.borrow().swapped_media.clone()
    }

    pub fn expose(&mut self) -> Result<image::RgbaImage, Error> {
        let image = self
            .context
            .update_window(self.handle.ok_or(Error::Surface)?, |_, window, app| {
                text::install(window.text_system().clone());
                window.refresh();
                window.draw(app).clear(app);
                window.render_to_image()
            })
            .map_err(|_| Error::Surface)?
            .map_err(|_| Error::Surface)?;
        let extent = image.size();
        let mut bytes = image.into_bytes();
        for p in bytes.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        image::RgbaImage::from_raw(extent.width.0 as u32, extent.height.0 as u32, bytes)
            .ok_or(Error::Surface)
    }
}
