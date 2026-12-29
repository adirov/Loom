use super::{Area, Spot};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, OnceCell, RefCell};
use x11rb::{
    connection::Connection as _,
    errors::ReplyOrIdError,
    protocol::{
        xfixes::{Barrier, BarrierDirections, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
    },
    rust_connection::RustConnection,
};

#[derive(Clone, Default, Debug, PartialEq)]
struct Walls {
    area: Option<Area>,
    barriers: Vec<Barrier>,
}

struct Server {
    connection: RustConnection,
    root: xproto::Window,
}

thread_local! {
    static SERVER: OnceCell<Option<Server>> = const { OnceCell::new() };
    static PRESSED: Cell<Option<xproto::Window>> = const { Cell::new(None) };
    static WALLS: RefCell<Walls> = RefCell::default();
}

impl Server {
    fn connect() -> Option<Self> {
        let (connection, index) = RustConnection::connect(None).ok()?;
        let root = connection.setup().roots.get(index)?.root;
        let version = connection.xfixes_query_version(5, 0).ok()?.reply().ok()?;
        (version.major_version >= 5).then_some(Self { connection, root })
    }

    fn area(&self, window: xproto::Window) -> Result<Area, ReplyOrIdError> {
        let (size, screen) = (self.connection.get_geometry(window)?, self.connection.get_geometry(self.root)?);
        let origin = self.connection.translate_coordinates(window, self.root, 0, 0)?.reply()?;
        let (size, screen) = (size.reply()?, screen.reply()?);
        let shown = |start: i16, length: u16, end: u16| (i32::from(start).max(0), (i32::from(start) + i32::from(length)).min(end.into()));
        let ((left, right), (top, bottom)) = (shown(origin.dst_x, size.width, screen.width), shown(origin.dst_y, size.height, screen.height));
        Ok(Area { left, top, right, bottom })
    }

    fn pointer(&self) -> Result<Spot, ReplyOrIdError> {
        let pointer = self.connection.query_pointer(self.root)?.reply()?;
        Ok((pointer.root_x.into(), pointer.root_y.into()))
    }

    fn barrier(&self, [x1, y1, x2, y2]: [u16; 4]) -> Result<Barrier, ReplyOrIdError> {
        let barrier = self.connection.generate_id()?;
        self.connection.xfixes_create_pointer_barrier(barrier, self.root, x1, y1, x2, y2, BarrierDirections::from(0u32), &[])?.check()?;
        Ok(barrier)
    }

    fn place(&self, (x, y): Spot) -> Result<(), ReplyOrIdError> {
        let [x, y] = [x, y].map(|at| at.clamp(i16::MIN.into(), i16::MAX.into()) as i16);
        Ok(self.connection.warp_pointer(x11rb::NONE, self.root, 0, 0, 0, 0, x, y)?.check()?)
    }
}

fn with<T>(ask: impl FnOnce(&Server, xproto::Window) -> Result<T, ReplyOrIdError>) -> Option<T> {
    let window = PRESSED.get()?;
    SERVER.with(|server| ask(server.get_or_init(Server::connect).as_ref()?, window).ok())
}

fn with_server<T>(ask: impl FnOnce(&Server) -> Result<T, ReplyOrIdError>) -> Option<T> {
    SERVER.with(|server| ask(server.get()?.as_ref()?).ok())
}

pub fn pressed(window: &Window) {
    PRESSED.set(match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get()),
        _ => None,
    });
}

pub fn area() -> Option<Area> {
    with(Server::area).filter(|area| area.right - area.left > 2 && area.bottom - area.top > 2)
}

pub fn pointer() -> Option<Spot> {
    with(|server, _| server.pointer())
}

fn enclose(area: Area) -> bool {
    free();
    let [left, top, right, bottom] = [area.left, area.top, area.right, area.bottom].map(|edge| edge as u16);
    let edges = [[left, top, left, bottom], [right, top, right, bottom], [left, top, right, top], [left, bottom, right, bottom]];
    let is_closed = edges.into_iter().all(|edge| {
        let barrier = with(|server, _| server.barrier(edge));
        WALLS.with_borrow_mut(|walls| walls.barriers.extend(barrier));
        barrier.is_some()
    });
    WALLS.with_borrow_mut(|walls| walls.area = Some(area).filter(|_| is_closed));
    is_closed
}

pub fn hold(area: Area) -> bool {
    (WALLS.with_borrow(|walls| walls.area == Some(area)) || enclose(area)) && place(area.center())
}

pub fn place(spot: Spot) -> bool {
    with(|server, _| server.place(spot)).is_some()
}

pub fn free() {
    for barrier in WALLS.take().barriers {
        with_server(|server| Ok(server.connection.xfixes_delete_pointer_barrier(barrier)?.check()?));
    }
}

pub fn show(visible: bool) {
    with_server(|server| {
        // The server counts by client and screen, and the window may be gone.
        let asked = if visible { server.connection.xfixes_show_cursor(server.root) } else { server.connection.xfixes_hide_cursor(server.root) };
        Ok(asked?.check()?)
    });
}

#[cfg(test)]
mod tests {
    use super::{super::*, *};
    use x11rb::protocol::{
        xproto::{ConfigureWindowAux, CreateWindowAux, MOTION_NOTIFY_EVENT, WindowClass},
        xtest::ConnectionExt as _,
    };

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn a_locked_mouse_stays_in_the_window_and_returns() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        let mouse = Server::connect().unwrap();
        let window = mouse.connection.generate_id().unwrap();
        let class = WindowClass::INPUT_OUTPUT;
        mouse.connection.create_window(0, window, mouse.root, 100, 50, 300, 200, 0, class, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        mouse.connection.map_window(window).unwrap().check().unwrap();
        mouse.place((120, 60)).unwrap();
        let push = |dx: i16, dy: i16| {
            mouse.connection.xtest_fake_input(MOTION_NOTIFY_EVENT, 1, 0, x11rb::NONE, dx, dy, 0).unwrap().check().unwrap();
            mouse.pointer().unwrap()
        };
        assert!(!loom_pointer_lock());
        PRESSED.set(Some(window));

        assert!(loom_pointer_lock());
        assert_eq!(mouse.pointer().unwrap(), (250, 150));
        let walls = WALLS.with_borrow(Walls::clone);
        assert_eq!(walls.barriers.len(), 4);
        assert_eq!(push(12, -7), (262, 143));
        assert_eq!(loom_pointer_move(), LoomPointerMove { dx: 12., dy: -7. });
        assert_eq!(mouse.pointer().unwrap(), (250, 150));
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());
        assert_eq!(push(-900, 900), (100, 249));
        assert_eq!(WALLS.with_borrow(Walls::clone), walls);

        mouse.connection.configure_window(window, &ConfigureWindowAux::new().x(400)).unwrap().check().unwrap();
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());
        assert_eq!(push(900, -900), (699, 50));

        mouse.connection.configure_window(window, &ConfigureWindowAux::new().x(-200)).unwrap().check().unwrap();
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());
        assert_eq!(mouse.pointer().unwrap(), (50, 150));
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());

        loom_pointer_unlock();
        assert_eq!(mouse.pointer().unwrap(), (120, 60));
        assert_eq!(push(-120, 0), (0, 60));

        assert!(loom_pointer_lock());
        mouse.connection.destroy_window(window).unwrap().check().unwrap();
        assert_eq!(loom_pointer_move(), LoomPointerMove::default());
        assert!(!loom_pointer_locked());
        assert_eq!(push(-900, 0).0, 0);
        let show = |server: &Server| server.connection.xfixes_show_cursor(server.root).unwrap().check();
        assert!(SERVER.with(|server| show(server.get().unwrap().as_ref().unwrap())).is_err(), "the cursor was still hidden");
    }

    #[test]
    fn cleanup_does_not_connect_without_an_existing_server() {
        for window in [None, Some(1)] {
            PRESSED.set(window);
            WALLS.set(Walls { area: None, barriers: vec![1] });
            assert_eq!(with_server(|_| Ok(())), None);
            free();
            show(true);
            assert_eq!(WALLS.take(), Walls::default());
            assert!(SERVER.with(|server| server.get().is_none()));
        }
        PRESSED.set(None);
    }
}
