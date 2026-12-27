use gdk::{EventMask, WindowAttr, WindowType, WindowWindowClass, prelude::*};
use gtk::{Allocation, prelude::*, subclass::prelude::*};

glib::wrapper! {
    pub struct Hidden(ObjectSubclass<Drawn>) @extends gtk::Window, gtk::Bin, gtk::Container, gtk::Widget, @implements gtk::Buildable;
}

#[derive(Default)]
pub struct Drawn;

#[glib::object_subclass]
impl ObjectSubclass for Drawn {
    const NAME: &'static str = "LoomPageWindow";
    type Type = Hidden;
    type ParentType = gtk::Window;
}

pub fn hidden() -> gtk::Window {
    glib::Object::builder::<Hidden>().property("decorated", false).build().upcast()
}

pub fn dress(is_dark: bool) {
    let Some(settings) = gtk::Settings::default() else { return };
    let theme = settings.gtk_theme_name().unwrap_or_default();
    if let Some(bright) = theme.strip_suffix("-dark").or(theme.strip_suffix("-Dark")) {
        settings.set_gtk_theme_name(Some(bright));
    }
    if settings.is_gtk_application_prefer_dark_theme() != is_dark {
        settings.set_gtk_application_prefer_dark_theme(is_dark);
    }
}

impl ObjectImpl for Drawn {}

impl WidgetImpl for Drawn {
    fn realize(&self) {
        let widget = self.obj();
        let root = GtkWindowExt::screen(&*widget).and_then(|screen| screen.root_window());
        let attributes = WindowAttr { width: 1, height: 1, window_type: WindowType::Offscreen, wclass: WindowWindowClass::InputOutput, visual: widget.visual(), event_mask: EventMask::EXPOSURE_MASK, ..WindowAttr::default() };
        let window = gdk::Window::new(root.as_ref(), &attributes);
        if let Some(root) = &root {
            window.offscreen_window_set_embedder(root);
        }
        widget.set_realized(true);
        widget.register_window(&window);
        if let Some(child) = widget.child() {
            child.set_parent_window(&window);
        }
        widget.set_window(window);
    }
}

impl ContainerImpl for Drawn {
    fn check_resize(&self) {
        let widget = self.obj();
        if let (true, Some(child), Some(window)) = (widget.is_visible(), widget.child(), widget.window()) {
            let (size, _) = child.preferred_size();
            window.resize(size.width, size.height);
            widget.size_allocate(&Allocation::new(0, 0, size.width, size.height));
        }
    }
}

impl BinImpl for Drawn {}
impl WindowImpl for Drawn {}
