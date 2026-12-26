use std::{env, thread, time::Duration};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer::ButtonState, wl_registry::{self, WlRegistry}},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

struct Driver;

impl Dispatch<WlRegistry, GlobalListContents> for Driver {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(Driver: ZwlrVirtualPointerManagerV1);
delegate_noop!(Driver: ZwlrVirtualPointerV1);

fn main() {
    let connection = Connection::connect_to_env().unwrap();
    let (globals, mut queue) = registry_queue_init::<Driver>(&connection).unwrap();
    let manager: ZwlrVirtualPointerManagerV1 = globals.bind(&queue.handle(), 1..=1, ()).unwrap();
    let mouse = manager.create_virtual_pointer(None, &queue.handle(), ());
    queue.roundtrip(&mut Driver).unwrap();
    for step in env::args().skip(1) {
        let parts: Vec<&str> = step.split(',').collect();
        let number = |i: usize| parts[i].parse::<f64>().unwrap();
        match parts[0] {
            "at" => mouse.motion_absolute(0, number(1) as u32, number(2) as u32, 1280, 720),
            "push" => mouse.motion(0, number(1), number(2)),
            "left" | "right" => {
                let button = if parts[0] == "left" { 0x110 } else { 0x111 };
                mouse.button(0, button, ButtonState::Pressed);
                mouse.frame();
                queue.roundtrip(&mut Driver).unwrap();
                thread::sleep(Duration::from_millis(60));
                mouse.button(0, button, ButtonState::Released);
            }
            "run" => {
                queue.roundtrip(&mut Driver).unwrap();
                std::process::Command::new("sh").args(["-c", parts[1]]).status().unwrap();
                continue;
            }
            "wait" => {
                thread::sleep(Duration::from_millis(number(1) as u64));
                continue;
            }
            _ => panic!("unknown step {step}"),
        }
        mouse.frame();
        queue.roundtrip(&mut Driver).unwrap();
        thread::sleep(Duration::from_millis(40));
    }
}
