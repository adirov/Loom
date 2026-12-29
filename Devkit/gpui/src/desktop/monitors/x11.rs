use super::{Changes, LoomArea, LoomMonitor, Named};
use std::{env, sync::Arc, thread};
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        Event,
        randr::{ConnectionExt as _, ModeFlag, ModeInfo, MonitorInfo, NotifyMask},
        xproto::{Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window},
    },
    resource_manager,
    rust_connection::RustConnection,
};

const CURRENT_DESKTOP: &str = "_NET_CURRENT_DESKTOP";
const NET_WORKAREA: &str = "_NET_WORKAREA";

pub struct Screen {
    connection: Arc<RustConnection>,
    root: Window,
}

fn area(x: i16, y: i16, width: u16, height: u16) -> LoomArea {
    LoomArea { x: x.into(), y: y.into(), width: width.into(), height: height.into() }
}

fn logical(area: LoomArea, scale: f64) -> LoomArea {
    LoomArea { x: area.x / scale, y: area.y / scale, width: area.width / scale, height: area.height / scale }
}

fn overlap(a: LoomArea, b: LoomArea) -> f64 {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    width.max(0.) * height.max(0.)
}

fn largest(areas: impl Iterator<Item = LoomArea>, target: LoomArea) -> Option<usize> {
    areas
        .map(|a| overlap(a, target))
        .enumerate()
        .filter(|(_, shared)| *shared > 0.)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(index, _)| index)
}

fn rate(mode: &ModeInfo) -> f64 {
    let mut lines = f64::from(mode.vtotal);
    if mode.mode_flags.contains(ModeFlag::DOUBLE_SCAN) {
        lines *= 2.;
    }
    if mode.mode_flags.contains(ModeFlag::INTERLACE) {
        lines /= 2.;
    }
    let total = f64::from(mode.htotal) * lines;
    if total > 0. { f64::from(mode.dot_clock) / total } else { 0. }
}

fn density(monitor: &MonitorInfo) -> Option<f64> {
    let millimeters = f64::from(monitor.width_in_millimeters) * f64::from(monitor.height_in_millimeters);
    if millimeters <= 0. {
        return None;
    }
    let per_inch = (f64::from(monitor.width) * f64::from(monitor.height) / millimeters).sqrt() * 25.4;
    let scale = (per_inch / 96. * 12.).round() / 12.;
    Some(if (1. ..=20.).contains(&scale) { scale } else { 1. })
}

fn areas(cardinals: &[u32]) -> Vec<LoomArea> {
    let rects = cardinals.as_chunks::<4>().0;
    rects.iter().map(|[x, y, w, h]| LoomArea { x: (*x as i32).into(), y: (*y as i32).into(), width: (*w).into(), height: (*h).into() }).collect()
}

fn work(monitor: LoomArea, alone: bool, own: &[LoomArea], shared: Option<LoomArea>) -> LoomArea {
    largest(own.iter().copied(), monitor).map(|index| own[index]).or(shared.filter(|_| alone)).unwrap_or(monitor)
}

fn resolve_monitor_name<E>(atom: Atom, lookup: impl FnOnce(Atom) -> Result<Vec<u8>, E>) -> Result<String, E> {
    if atom == x11rb::NONE {
        Ok(String::new())
    } else {
        lookup(atom).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}

fn resolve_scale(
    given: Option<&str>,
    xft_dpi: impl FnOnce() -> Option<f64>,
    monitors: &[MonitorInfo],
) -> f64 {
    let given = given.filter(|text| !text.is_empty());
    if let Some(scale) = given
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s > 0.)
    {
        return scale;
    }
    let force_randr = given.is_some_and(|text| text.eq_ignore_ascii_case("randr"));
    let dpi = (!force_randr).then(xft_dpi).flatten();
    if let Some(dpi) = dpi.filter(|d| d.is_finite() && *d > 0.) {
        return dpi / 96.;
    }
    let measured = monitors
        .iter()
        .find(|m| m.primary && density(m).is_some())
        .or(monitors.iter().find(|m| density(m).is_some()));
    measured.and_then(density).unwrap_or(1.)
}

impl Screen {
    fn atom(&self, name: &str) -> Result<Atom, ReplyError> {
        Ok(self.connection.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn cardinals(&self, property: Atom) -> Result<Vec<u32>, ReplyError> {
        let reply = self.connection.get_property(false, self.root, property, AtomEnum::CARDINAL, 0, 1024)?.reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    }

    fn gtk_work_area(&self, current_desktop: Atom) -> Result<(u32, Atom), ReplyError> {
        let desktop = self.cardinals(current_desktop)?.first().copied().unwrap_or(0);
        Ok((desktop, self.atom(&format!("_GTK_WORKAREAS_D{desktop}"))?))
    }

    fn scale(&self, monitors: &[MonitorInfo]) -> f64 {
        let given = env::var("GPUI_X11_SCALE_FACTOR").ok();
        resolve_scale(
            given.as_deref(),
            || {
                resource_manager::new_from_default(&*self.connection)
                    .ok()?
                    .get_value::<f64>("Xft.dpi", "Xft.dpi")
                    .ok()?
            },
            monitors,
        )
    }

    fn refresh(&self, monitor: &MonitorInfo, modes: &[ModeInfo]) -> Result<f64, ReplyError> {
        let mut best = 0.;
        for output in &monitor.outputs {
            let crtc = self.connection.randr_get_output_info(*output, x11rb::CURRENT_TIME)?.reply()?.crtc;
            if crtc != 0 {
                let mode = self.connection.randr_get_crtc_info(crtc, x11rb::CURRENT_TIME)?.reply()?.mode;
                best = modes.iter().find(|m| m.id == mode).map_or(best, |m| rate(m).max(best));
            }
        }
        Ok(best)
    }

    pub fn monitors(&self) -> Result<Vec<Named>, ReplyError> {
        let found = self.connection.randr_get_monitors(self.root, true)?.reply()?.monitors;
        let modes = self.connection.randr_get_screen_resources_current(self.root)?.reply()?.modes;
        let scale = self.scale(&found);
        let (desktop, gtk) = self.gtk_work_area(self.atom(CURRENT_DESKTOP)?)?;
        let own = areas(&self.cardinals(gtk)?);
        let shared = areas(&self.cardinals(self.atom(NET_WORKAREA)?)?).get(desktop as usize).copied();
        let bounds: Vec<_> = found.iter().map(|m| area(m.x, m.y, m.width, m.height)).collect();
        let mut monitors = Vec::new();
        for (index, info) in found.iter().enumerate() {
            let name = resolve_monitor_name(info.name, |atom| Ok::<_, ReplyError>(self.connection.get_atom_name(atom)?.reply()?.name))?;
            let monitor = LoomMonitor {
                bounds: logical(bounds[index], scale),
                work: logical(work(bounds[index], found.len() == 1, &own, shared), scale),
                scale,
                refresh: self.refresh(info, &modes).unwrap_or(0.),
                primary: info.primary,
            };
            monitors.push((name, monitor));
        }
        Ok(monitors)
    }

    fn follow(&self, changes: &Changes) -> Result<(), ReplyError> {
        let mask = NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE;
        self.connection.randr_select_input(self.root, mask)?.check()?;
        let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY);
        self.connection.change_window_attributes(self.root, &events)?.check()?;
        let desktop = self.atom(CURRENT_DESKTOP)?;
        let (_, mut gtk) = self.gtk_work_area(desktop)?;
        let watched = [self.atom(NET_WORKAREA)?, AtomEnum::RESOURCE_MANAGER.into()];
        let screen = Self { connection: Arc::clone(&self.connection), root: self.root };
        let changes = changes.clone();
        let follow = move || {
            while let Ok(event) = screen.connection.wait_for_event() {
                let relevant = match event {
                    Event::RandrNotify(_) | Event::RandrScreenChangeNotify(_) | Event::ConfigureNotify(_) => true,
                    Event::PropertyNotify(e) if e.atom == desktop => {
                        if let Ok((_, atom)) = screen.gtk_work_area(desktop) {
                            gtk = atom;
                        }
                        true
                    }
                    Event::PropertyNotify(e) => e.atom == gtk || watched.contains(&e.atom),
                    _ => false,
                };
                if relevant && changes.unbounded_send(()).is_err() {
                    break;
                }
            }
        };
        let _ = thread::Builder::new().name("loom-monitors".into()).spawn(follow);
        Ok(())
    }
}

pub fn connect(changes: Changes) -> Option<Screen> {
    let (connection, index) = RustConnection::connect(None).ok()?;
    let root = connection.setup().roots.get(index)?.root;
    let version = connection.randr_query_version(1, 5).ok()?.reply().ok()?;
    if (version.major_version, version.minor_version) < (1, 5) {
        return None;
    }
    let screen = Screen { connection: Arc::new(connection), root };
    screen.monitors().ok()?;
    screen.follow(&changes).ok()?;
    Some(screen)
}

#[cfg(test)]
mod tests {
    use super::{
        LoomArea, ModeInfo, MonitorInfo, area, areas, connect, density, largest, logical, rate,
        resolve_monitor_name, resolve_scale, work,
    };
    use futures::channel::mpsc::{self, TryRecvError};
    use std::{
        thread,
        time::{Duration, Instant},
    };
    use x11rb::{
        connection::Connection,
        protocol::{
            randr::ModeFlag,
            xproto::{AtomEnum, ConnectionExt as _, PropMode},
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    };

    const LEFT: LoomArea = LoomArea { x: 0., y: 0., width: 1920., height: 1080. };
    const RIGHT: LoomArea = LoomArea { x: 1920., y: 0., width: 2560., height: 1440. };

    #[test]
    fn an_area_belongs_to_the_monitor_with_most_of_it() {
        let window = |x| LoomArea { x, y: 100., width: 1000., height: 600. };
        assert_eq!(largest([LEFT, RIGHT].into_iter(), window(1320.)), Some(0));
        assert_eq!(largest([LEFT, RIGHT].into_iter(), window(1520.)), Some(1));
        assert_eq!(largest([LEFT, RIGHT].into_iter(), window(1420.)), Some(0));
        assert_eq!(largest([LEFT, RIGHT].into_iter(), window(9000.)), None);
    }

    #[test]
    fn a_shared_work_area_is_used_only_for_a_single_monitor() {
        let own = areas(&[0, 32, 1920, 1048, 1920, 0, 2560, 1440, 7]);
        assert_eq!(own.len(), 2);
        assert_eq!(work(LEFT, false, &own, None), own[0]);
        assert_eq!(work(RIGHT, false, &own, None), RIGHT);
        let shared = LoomArea { y: 32., height: 1048., ..LEFT };
        assert_eq!(work(LEFT, true, &[], Some(shared)), shared);
        assert_eq!(work(LEFT, false, &[], Some(shared)), LEFT);
    }

    #[test]
    fn neighbors_still_touch_after_scaling() {
        let (left, right) = (logical(LEFT, 1.5), logical(RIGHT, 1.5));
        assert_eq!((left.width, left.height), (1280., 720.));
        assert_eq!(left.x + left.width, right.x);
    }

    #[test]
    fn negative_positions_survive_the_unsigned_property() {
        assert_eq!(areas(&[(-1920i32).cast_unsigned(), 0, 1920, 1080])[0].x, -1920.);
    }

    #[test]
    fn the_refresh_rate_follows_the_mode_flags() {
        let mut mode = ModeInfo { dot_clock: 148_500_000, htotal: 2200, vtotal: 1125, ..ModeInfo::default() };
        assert_eq!(rate(&mode), 60.);
        mode.mode_flags = ModeFlag::INTERLACE;
        assert_eq!(rate(&mode), 120.);
        mode.mode_flags = ModeFlag::DOUBLE_SCAN;
        assert_eq!(rate(&mode), 30.);
        assert_eq!(rate(&ModeInfo::default()), 0.);
    }

    #[test]
    fn the_density_is_rounded_to_twelfths() {
        let sized = |width, height, mm: (u32, u32)| {
            density(&MonitorInfo { width, height, width_in_millimeters: mm.0, height_in_millimeters: mm.1, ..MonitorInfo::default() })
        };
        assert_eq!(sized(3840, 2160, (597, 336)), Some(1.6666666666666667));
        assert_eq!(sized(1920, 1080, (600, 340)), Some(1.));
        assert_eq!(sized(1920, 1080, (0, 0)), None);
    }

    #[test]
    fn none_monitor_name_maps_to_empty_without_lookup() {
        let mut called = false;
        let name = resolve_monitor_name(x11rb::NONE, |_| {
            called = true;
            Err::<Vec<u8>, _>("unexpected lookup")
        });
        assert_eq!(name, Ok(String::new()));
        assert!(!called);
    }

    #[test]
    fn nonzero_monitor_name_decodes_lossily() {
        let mut requested = None;
        let name = resolve_monitor_name(42, |atom| {
            requested = Some(atom);
            Ok::<_, &str>(b"DP-1".to_vec())
        });
        assert_eq!(name, Ok("DP-1".into()));
        assert_eq!(requested, Some(42));

        let lossy = resolve_monitor_name(43, |_| Ok::<_, &str>(b"DP-\xff".to_vec()));
        assert_eq!(lossy, Ok("DP-\u{FFFD}".into()));
    }

    #[test]
    fn nonzero_monitor_name_lookup_error_propagates() {
        let name = resolve_monitor_name(42, |atom| {
            assert_ne!(atom, x11rb::NONE);
            Err("bad atom")
        });
        assert_eq!(name, Err("bad atom"));
    }

    #[test]
    fn valid_scale_and_randr_skip_xft_dpi() {
        let monitor = MonitorInfo {
            width: 3840,
            height: 2160,
            width_in_millimeters: 597,
            height_in_millimeters: 336,
            primary: true,
            ..MonitorInfo::default()
        };
        let expected_density = 1.6666666666666667;
        for (input, expected) in [
            ("1.5", 1.5),
            ("2", 2.),
            ("randr", expected_density),
            ("RANDR", expected_density),
            ("Randr", expected_density),
        ] {
            let mut dpi_called = false;
            let got = resolve_scale(
                Some(input),
                || {
                    dpi_called = true;
                    Some(192.)
                },
                std::slice::from_ref(&monitor),
            );
            assert_eq!(got, expected, "input={input}");
            assert!(!dpi_called, "input={input} should not query Xft.dpi");
        }
        let got = resolve_scale(
            Some("randr"),
            || panic!("randr should not query Xft.dpi"),
            &[],
        );
        assert_eq!(got, 1.);
    }

    #[test]
    fn invalid_or_empty_scale_falls_back_to_xft_dpi_then_density() {
        let one_x = MonitorInfo {
            width: 1920,
            height: 1080,
            width_in_millimeters: 600,
            height_in_millimeters: 340,
            primary: true,
            ..MonitorInfo::default()
        };
        let hi_dpi = MonitorInfo {
            width: 3840,
            height: 2160,
            width_in_millimeters: 597,
            height_in_millimeters: 336,
            ..MonitorInfo::default()
        };
        for input in [
            None,
            Some(""),
            Some("abc"),
            Some("-1"),
            Some("0"),
            Some("NaN"),
            Some("inf"),
            Some("-inf"),
        ] {
            let mut dpi_called = false;
            let got = resolve_scale(
                input,
                || {
                    dpi_called = true;
                    Some(192.)
                },
                std::slice::from_ref(&one_x),
            );
            assert!(dpi_called, "input={input:?} should query Xft.dpi");
            assert_eq!(got, 2., "input={input:?}");
        }
        for bad_dpi in [None, Some(0.), Some(-96.), Some(f64::NAN), Some(f64::INFINITY)] {
            assert_eq!(
                resolve_scale(Some("abc"), || bad_dpi, &[hi_dpi.clone(), one_x.clone()]),
                1.
            );
            assert_eq!(
                resolve_scale(Some("abc"), || bad_dpi, std::slice::from_ref(&hi_dpi)),
                1.6666666666666667
            );
            assert_eq!(resolve_scale(Some("abc"), || bad_dpi, &[]), 1.);
        }
    }

    #[test]
    #[ignore = "requires a private X11 server and GPUI_TEST_ISOLATED_DISPLAY=$DISPLAY"]
    fn only_the_current_desktops_gtk_work_area_is_observed() {
        assert_eq!(std::env::var("GPUI_TEST_ISOLATED_DISPLAY").unwrap(), std::env::var("DISPLAY").unwrap());
        let (writer, index) = RustConnection::connect(None).unwrap();
        let root = writer.setup().roots[index].root;
        let atom = |name: &[u8]| writer.intern_atom(false, name).unwrap().reply().unwrap().atom;
        let set = |property, values: &[u32]| {
            writer.change_property32(PropMode::REPLACE, root, property, AtomEnum::CARDINAL, values).unwrap().check().unwrap();
        };
        let desktop = atom(b"_NET_CURRENT_DESKTOP");
        let first = atom(b"_GTK_WORKAREAS_D0");
        writer.delete_property(root, desktop).unwrap().check().unwrap();
        set(first, &[0, 20, 800, 600]);

        let (sender, mut changes) = mpsc::unbounded();
        let screen = connect(sender).unwrap();
        let mut changed_within = |timeout| {
            let deadline = Instant::now() + timeout;
            loop {
                match changes.try_recv() {
                    Ok(()) => break true,
                    Err(TryRecvError::Empty) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                    Err(TryRecvError::Empty) => break false,
                    Err(TryRecvError::Closed) => panic!("X11 monitor watcher stopped"),
                }
            }
        };
        let check_area = |top| {
            let monitor = screen.monitors().unwrap()[0].1;
            assert_eq!(monitor.work, logical(area(0, top, 800, 600), monitor.scale));
        };
        let notification_timeout = Duration::from_secs(2);
        let idle_timeout = Duration::from_millis(100);

        check_area(20);
        set(first, &[0, 40, 800, 600]);
        assert!(changed_within(notification_timeout), "no notification for the default desktop's GTK work area");
        check_area(40);

        let unrelated = atom(b"_LOOM_TEST_UNRELATED");
        set(unrelated, &[1]);
        assert!(!changed_within(idle_timeout), "unrelated property woke the watcher");

        set(desktop, &[2]);
        assert!(changed_within(notification_timeout), "no notification for the desktop switch");
        let second = atom(b"_GTK_WORKAREAS_D2");
        set(first, &[0, 60, 800, 600]);
        assert!(!changed_within(idle_timeout), "inactive desktop's work area woke the watcher");

        set(second, &[0, 80, 800, 600]);
        assert!(changed_within(notification_timeout), "no notification for the new desktop's GTK work area");
        check_area(80);

        writer.delete_property(root, second).unwrap().check().unwrap();
        assert!(changed_within(notification_timeout), "no notification for deletion of the current desktop's GTK work area");
        let monitor = screen.monitors().unwrap()[0].1;
        assert_eq!(monitor.work, monitor.bounds);
        for property in [desktop, first, unrelated] {
            writer.delete_property(root, property).unwrap().check().unwrap();
        }
    }
}
