mod access;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod address;
#[cfg(target_os = "linux")]
mod activation;
#[cfg(target_os = "linux")]
mod awake;
mod audio;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod camera;
#[cfg(target_os = "windows")]
mod appearance;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod assistive;
#[cfg(target_os = "windows")]
mod capabilities;
#[cfg(target_os = "windows")]
mod hello;
#[cfg(target_os = "windows")]
mod passkey_creation;
#[cfg(target_os = "windows")]
mod clipboard;
#[cfg(target_os = "windows")]
mod dialogs;
#[cfg(target_os = "windows")]
mod displays;
mod backdrop;
mod blend;
mod drag_out;
mod drops;
#[cfg(any(target_os = "windows", test))]
mod badge;
mod carry;
mod blur;
#[cfg(target_os = "linux")]
mod bus;
mod field;
mod fonts;
mod glyph_atlas;
mod frame;
#[cfg(any(target_os = "windows", test))]
mod file_name;
#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod fprint;
mod glass;
mod glide;
mod group;
mod held_keys;
mod idle;
mod image_cache;
#[cfg(target_os = "linux")]
mod keyboard;
#[cfg(target_os = "linux")]
mod launcher;
#[cfg(target_os = "windows")]
mod layouts;
#[cfg(feature = "capture")]
mod lifecycle;
#[cfg(all(feature = "capture", any(target_os = "windows", target_os = "linux")))]
mod proof_png;
mod loom_shader;
mod media;
#[cfg(target_os = "linux")]
mod microphone;
#[cfg(target_os = "linux")]
mod monitors;
#[cfg(target_os = "windows")]
mod network;
mod panes;
#[cfg(target_os = "linux")]
mod parent;
mod passes;
#[cfg(target_os = "linux")]
mod pasteboard;
#[cfg(target_os = "windows")]
mod pictures;
mod pinch;
mod place;
mod pointer;
mod pointer_lock;
#[cfg(target_os = "windows")]
mod movie;
#[cfg(target_os = "linux")]
mod notifications;
#[cfg(target_os = "windows")]
mod notify_icon;
#[cfg(target_os = "linux")]
mod player;
#[cfg(target_os = "linux")]
mod programs;
#[cfg(target_os = "linux")]
mod portal;
#[cfg(target_os = "linux")]
mod power;
#[cfg(target_os = "linux")]
mod previewer;
#[cfg(target_os = "windows")]
mod preview;
#[cfg(target_os = "windows")]
mod processes;
#[cfg(target_os = "windows")]
mod protection;
#[cfg(target_os = "windows")]
mod resources;
mod screen_reader;
mod scroll;
#[cfg(target_os = "linux")]
mod search;
#[cfg(target_os = "linux")]
mod secrets;
#[cfg(target_os = "linux")]
mod selection;
#[cfg(target_os = "linux")]
mod session;
mod shade;
mod shader;
mod shader_code;
mod shader_fill;
mod shader_texture;
#[cfg(target_os = "windows")]
mod share;
mod shield;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod shortcuts;
mod silhouette;
#[cfg(target_os = "linux")]
mod sound_player;
#[cfg(target_os = "windows")]
mod sound_rate;
#[cfg(target_os = "windows")]
mod sounds;
#[cfg(target_os = "windows")]
mod speaker;
#[cfg(target_os = "windows")]
mod speech;
#[cfg(target_os = "windows")]
mod spelling;
mod stage;
mod stages;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod still;
mod stay;
mod surface;
#[cfg(target_os = "windows")]
mod taskbar;
mod text;
#[cfg(target_os = "linux")]
mod thumbnails;
#[cfg(target_os = "windows")]
mod time_zone;
#[cfg(target_os = "windows")]
mod toasts;
mod touch;
#[cfg(target_os = "windows")]
mod trace;
#[cfg(target_os = "linux")]
mod tray;
mod turn;
#[cfg(target_os = "windows")]
mod transport;
#[cfg(target_os = "windows")]
mod video;
#[cfg(target_os = "linux")]
mod wayland_queue;
#[cfg(target_os = "windows")]
mod web;
#[cfg(target_os = "linux")]
mod webkit;
mod window;
#[cfg(target_os = "windows")]
mod window_handle;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod window_icon;
#[cfg(target_os = "windows")]
mod windows_microphone;
mod wheel_press;
mod wm;
#[cfg(target_os = "windows")]
mod workspace;

#[cfg(feature = "capture")]
pub fn surface_lifecycle() -> bool {
    lifecycle::check()
}

#[cfg(feature = "desktop")]
pub use stage::runtime_render;
