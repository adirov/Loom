use super::bus;
use safer_ffi::prelude::*;
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
};
use zbus::{
    blocking::{Connection, MessageIterator},
    fdo, interface,
    message::{Flags, Message},
    zvariant::{ObjectPath, OwnedObjectPath, Value},
};

const NAME: &str = "org.mpris.MediaPlayer2.telegram";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SUSPEND: u32 = 4;
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

const PLAY: u32 = 0;
const PAUSE: u32 = 1;
const PLAY_PAUSE: u32 = 2;
const STOP: u32 = 3;
const NEXT: u32 = 4;
const PREVIOUS: u32 = 5;
const SEEK: u32 = 6;
const SET_POSITION: u32 = 7;
const LOST: u32 = 8;

type Event = extern "C" fn(u32, i64, char_p::Raw);
type Position = extern "C" fn() -> i64;
type Fields = HashMap<&'static str, Value<'static>>;

#[derive(Clone, Debug, PartialEq)]
struct Content {
    status: String,
    rate: f64,
    track: OwnedObjectPath,
    length: Option<i64>,
    title: String,
    artists: Vec<String>,
    artwork: String,
    next: bool,
    previous: bool,
    seek: bool,
}

impl Default for Content {
    fn default() -> Self {
        let track = ObjectPath::from_static_str_unchecked(NO_TRACK).into();
        Self {
            status: "Stopped".into(),
            rate: 1.0,
            track,
            length: None,
            title: String::new(),
            artists: Vec::new(),
            artwork: String::new(),
            next: false,
            previous: false,
            seek: false,
        }
    }
}

struct Publication<'a> {
    status: &'a str,
    rate: f64,
    track: &'a str,
    length: Option<i64>,
    title: &'a str,
    artists: Vec<String>,
    artwork: &'a str,
    next: bool,
    previous: bool,
    seek: bool,
}

struct Player {
    connection: Connection,
    event: Event,
    position: Position,
    artists: Vec<String>,
    pending_artwork: String,
    shown: Content,
    exported: bool,
    hold: Option<String>,
    holds: u32,
}

static PLAYER_STATE: Mutex<Option<Player>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Player>> {
    PLAYER_STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn player<T>(f: impl FnOnce(&mut Player) -> T) -> Option<T> {
    lock().as_mut().map(f)
}

impl Player {
    fn follow_sleep(&mut self) {
        if (self.exported && self.shown.status == "Playing") == self.hold.is_some() {
            return;
        }
        report(match self.hold.take() {
            Some(hold) => bus::tell(&self.connection, PORTAL, &hold, "org.freedesktop.portal.Request", "Close"),
            None => self.hold_sleep(),
        });
    }

    fn hold_sleep(&mut self) -> zbus::Result<()> {
        self.holds += 1;
        let token = format!("player{}", self.holds);
        let options = HashMap::from([("handle_token", Value::from(token.as_str())), ("reason", "Telegram".into())]);
        let message = Message::method_call(PORTAL_PATH, "Inhibit")?
            .destination(PORTAL)?
            .interface("org.freedesktop.portal.Inhibit")?
            .with_flags(Flags::NoReplyExpected)?
            .build(&("", SUSPEND, options))?;
        self.connection.send(&message)?;
        let sender = self.connection.unique_name().map(|name| name[1..].replace('.', "_")).unwrap_or_default();
        self.hold = Some(format!("{PORTAL_PATH}/request/{sender}/{token}"));
        Ok(())
    }
}

fn emit(event: Event, kind: u32, value: i64, track: &str) {
    if let Ok(track) = char_p::Box::try_from(track.to_owned()) {
        event(kind, value, track.as_ref().into());
    }
}

fn shown<T: Default>(f: impl FnOnce(&Content) -> T) -> T {
    player(|p| f(&p.shown)).unwrap_or_default()
}

fn replace_str(dst: &mut String, src: &str) -> bool {
    if dst == src {
        return false;
    }
    dst.clear();
    dst.push_str(src);
    true
}

impl Content {
    fn metadata(&self) -> Fields {
        let mut fields = Fields::from([("mpris:trackid", Value::from(self.track.clone()))]);
        if let Some(length) = self.length {
            fields.insert("mpris:length", length.into());
        }
        if !self.title.is_empty() {
            fields.insert("xesam:title", self.title.clone().into());
        }
        if !self.artists.is_empty() {
            fields.insert("xesam:artist", self.artists.clone().into());
        }
        if !self.artwork.is_empty() {
            fields.insert("mpris:artUrl", self.artwork.clone().into());
        }
        fields
    }

    fn apply(&mut self, publication: Publication<'_>) -> Fields {
        let Publication {
            status,
            rate,
            track,
            length,
            title,
            artists,
            artwork,
            next,
            previous,
            seek,
        } = publication;
        let mut fields = Fields::new();
        if replace_str(&mut self.status, status) {
            fields.insert("PlaybackStatus", self.status.clone().into());
        }
        if rate.is_finite() && rate > 0.0 && self.rate != rate {
            self.rate = rate;
            fields.extend([
                ("Rate", rate.into()),
                ("MinimumRate", rate.min(1.0).into()),
                ("MaximumRate", rate.max(1.0).into()),
            ]);
        }
        let track_changed = if self.track.as_str() == track {
            false
        } else {
            let parsed = OwnedObjectPath::try_from(track)
                .unwrap_or_else(|_| ObjectPath::from_static_str_unchecked(NO_TRACK).into());
            let changed = parsed != self.track;
            self.track = parsed;
            changed
        };
        let length_changed = self.length != length;
        if length_changed {
            self.length = length;
        }
        let title_changed = replace_str(&mut self.title, title);
        let artists_changed = self.artists != artists;
        self.artists = artists;
        let artwork = match artwork.strip_prefix("file:///") {
            Some(path) if !path.is_empty() => artwork,
            _ => "",
        };
        let artwork_changed = replace_str(&mut self.artwork, artwork);
        if track_changed || length_changed || title_changed || artists_changed || artwork_changed {
            fields.insert("Metadata", self.metadata().into());
        }
        for (name, field, value) in [
            ("CanGoNext", &mut self.next, next),
            ("CanGoPrevious", &mut self.previous, previous),
            ("CanSeek", &mut self.seek, seek),
        ] {
            if *field != value {
                *field = value;
                fields.insert(name, value.into());
            }
        }
        fields
    }

    #[cfg(test)]
    fn changes(&self, old: &Content) -> Fields {
        let mut updated = old.clone();
        updated.apply(Publication {
            status: &self.status,
            rate: self.rate,
            track: self.track.as_str(),
            length: self.length,
            title: &self.title,
            artists: self.artists.clone(),
            artwork: &self.artwork,
            next: self.next,
            previous: self.previous,
            seek: self.seek,
        })
    }
}

struct App;

#[interface(name = "org.mpris.MediaPlayer2")]
impl App {
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        "Telegram"
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }

    fn raise(&self) {}

    fn quit(&self) {}
}

struct Controls {
    event: Event,
    position: Position,
}

impl Controls {
    fn send(&self, kind: u32, value: i64, track: &str) {
        emit(self.event, kind, value, track);
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Controls {
    #[zbus(property)]
    fn playback_status(&self) -> String {
        shown(|c| c.status.clone())
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        player(|p| p.shown.rate).unwrap_or(1.0)
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        player(|p| p.shown.rate.min(1.0)).unwrap_or(1.0)
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        player(|p| p.shown.rate.max(1.0)).unwrap_or(1.0)
    }

    #[zbus(property)]
    fn metadata(&self) -> Fields {
        shown(Content::metadata)
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        (self.position)()
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        shown(|c| c.next)
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        shown(|c| c.previous)
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        shown(|c| c.seek)
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }

    fn play(&self) {
        self.send(PLAY, 0, "");
    }

    fn pause(&self) {
        self.send(PAUSE, 0, "");
    }

    fn play_pause(&self) {
        self.send(PLAY_PAUSE, 0, "");
    }

    fn stop(&self) {
        self.send(STOP, 0, "");
    }

    fn next(&self) {
        self.send(NEXT, 0, "");
    }

    fn previous(&self) {
        self.send(PREVIOUS, 0, "");
    }

    fn seek(&self, offset: i64) {
        self.send(SEEK, offset, "");
    }

    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        self.send(SET_POSITION, position, track.as_str());
    }

    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("OpenUri".into()))
    }
}

fn report(result: zbus::Result<()>) -> bool {
    result.inspect_err(|e| eprintln!("Loom player: {e}")).is_ok()
}

fn connect(connection: Connection, position: Position, event: Event) -> zbus::Result<()> {
    let messages = MessageIterator::from(&connection);
    *lock() = Some(Player {
        connection,
        event,
        position,
        artists: Vec::new(),
        pending_artwork: String::new(),
        shown: Content::default(),
        exported: false,
        hold: None,
        holds: 0,
    });
    thread::Builder::new()
        .name("loom-player".into())
        .spawn(move || {
            messages.take_while(Result::is_ok).for_each(drop);
            lock().take();
            emit(event, LOST, 0, "");
        })?;
    Ok(())
}

fn export(connection: &Connection, controls: Controls) -> zbus::Result<()> {
    connection.object_server().at(PATH, App)?;
    connection.object_server().at(PATH, controls)?;
    Ok(())
}

fn withdraw(connection: &Connection) -> zbus::Result<()> {
    connection.object_server().remove::<Controls, _>(PATH)?;
    connection.object_server().remove::<App, _>(PATH)?;
    Ok(())
}

fn name() -> String {
    format!("{NAME}.instance{}", std::process::id())
}

#[ffi_export]
pub fn loom_player_connect(position: extern "C" fn() -> i64, event: extern "C" fn(u32, i64, char_p::Raw)) -> bool {
    lock().is_none() && bus::session().and_then(|connection| connect(connection, position, event)).is_ok()
}

#[ffi_export]
pub fn loom_player_artist(name: char_p::Ref<'_>) {
    player(|p| p.artists.push(name.to_string()));
}

#[ffi_export]
pub fn loom_player_artwork(uri: char_p::Ref<'_>) {
    player(|p| replace_str(&mut p.pending_artwork, uri.to_str()));
}

#[ffi_export]
pub fn loom_player_publish(status: char_p::Ref<'_>, rate: f64, track: char_p::Ref<'_>, length: i64, title: char_p::Ref<'_>, next: bool, previous: bool, seek: bool) {
    let Some(Some((connection, changes))) = player(|p| {
        let artists = std::mem::take(&mut p.artists);
        let changes = p.shown.apply(Publication {
            status: status.to_str(),
            rate,
            track: track.to_str(),
            length: (length >= 0).then_some(length),
            title: title.to_str(),
            artists,
            artwork: &p.pending_artwork,
            next,
            previous,
            seek,
        });
        p.pending_artwork.clear();
        p.follow_sleep();
        (p.exported && !changes.is_empty()).then(|| (p.connection.clone(), changes))
    }) else {
        return;
    };
    report(connection.emit_signal(None::<&str>, PATH, "org.freedesktop.DBus.Properties", "PropertiesChanged", &(PLAYER, changes, Vec::<&str>::new())));
}

#[ffi_export]
pub fn loom_player_register() -> bool {
    let Some(fresh) = player(|p| (!std::mem::replace(&mut p.exported, true)).then(|| (p.connection.clone(), Controls { event: p.event, position: p.position }))) else {
        return false;
    };
    let Some((connection, controls)) = fresh else { return true };
    let registered = report(export(&connection, controls).and_then(|()| connection.request_name(name())));
    if registered {
        player(Player::follow_sleep);
    } else {
        player(|p| p.exported = false);
        report(withdraw(&connection));
    }
    registered
}

#[ffi_export]
pub fn loom_player_seeked(position: i64) {
    if let Some(Some(connection)) = player(|p| p.exported.then(|| p.connection.clone())) {
        report(connection.emit_signal(None::<&str>, PATH, PLAYER, "Seeked", &(position,)));
    }
}

#[ffi_export]
pub fn loom_player_withdraw() {
    let connection = player(|p| {
        p.shown = Content::default();
        p.pending_artwork.clear();
        let exported = std::mem::take(&mut p.exported);
        p.follow_sleep();
        exported.then(|| p.connection.clone())
    });
    if let Some(Some(connection)) = connection {
        report(connection.release_name(name()).map(drop));
        report(withdraw(&connection));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static EVENTS: Mutex<Vec<(u32, i64)>> = Mutex::new(Vec::new());

    extern "C" fn record(kind: u32, value: i64, _track: char_p::Raw) {
        EVENTS.lock().unwrap().push((kind, value));
    }

    extern "C" fn position() -> i64 {
        12_000_000
    }

    fn song() -> Content {
        let track = OwnedObjectPath::try_from("/org/telegram/desktop/track/1").unwrap();
        Content { status: "Playing".into(), track, length: Some(60_000_000), title: "Песня".into(), artists: vec!["Artist".into()], next: true, ..Content::default() }
    }

    fn names(fields: Fields) -> Vec<&'static str> {
        let mut names: Vec<_> = fields.into_keys().collect();
        names.sort();
        names
    }

    #[test]
    fn only_changed_properties_are_announced() {
        assert!(names(song().changes(&song())).is_empty());
        assert_eq!(names(song().changes(&Content::default())), ["CanGoNext", "Metadata", "PlaybackStatus"]);
        assert_eq!(names(Content { rate: 2.0, ..song() }.changes(&song())), ["MaximumRate", "MinimumRate", "Rate"]);
        assert_eq!(names(Content { length: None, seek: true, ..song() }.changes(&song())), ["CanSeek", "Metadata"]);
    }

    #[test]
    fn metadata_leaves_out_what_is_unknown() {
        assert_eq!(names(song().metadata()), ["mpris:length", "mpris:trackid", "xesam:artist", "xesam:title"]);
        assert_eq!(names(Content::default().metadata()), ["mpris:trackid"]);
    }

    #[test]
    fn artwork_announces_only_metadata() {
        let without_artwork = song();
        let first = Content {
            artwork: "file:///tmp/first%20cover.png".into(),
            ..song()
        };
        let second = Content {
            artwork: "file:///tmp/second.png".into(),
            ..song()
        };
        for (old, new, uri) in [
            (&without_artwork, &first, "file:///tmp/first%20cover.png"),
            (&first, &second, "file:///tmp/second.png"),
        ] {
            let mut metadata = without_artwork.metadata();
            metadata.insert("mpris:artUrl", uri.into());
            assert_eq!(
                new.changes(old),
                Fields::from([("Metadata", metadata.into())])
            );
            assert!(new.changes(new).is_empty());
        }
        let cleared = Fields::from([("Metadata", without_artwork.metadata().into())]);
        assert_eq!(without_artwork.changes(&second), cleared);
        for uri in [
            "https://example.com/cover.png",
            "file://remote/cover.png",
            "file:///",
        ] {
            let invalid = Content {
                artwork: uri.into(),
                ..song()
            };
            assert_eq!(invalid.changes(&second), cleared);
            assert!(invalid.changes(&without_artwork).is_empty());
        }
    }

    extern "C" fn ignored(_kind: u32, _value: i64, _track: char_p::Raw) {}

    #[test]
    fn the_computer_stays_awake_while_something_plays() {
        let (_daemon, address) = bus::testing::daemon();
        let desktop = bus::testing::client(&address);
        let calls = MessageIterator::from(&desktop);
        desktop.request_name(PORTAL).unwrap();
        connect(bus::testing::client(&address), position, ignored).unwrap();
        let publish = |status: &std::ffi::CStr| loom_player_publish(status.into(), 1.0, c"/track/1".into(), -1, c"Song".into(), false, false, false);
        publish(c"Playing");
        assert!(loom_player_register());
        for status in [c"Playing", c"Paused", c"Paused", c"Playing"] {
            publish(status);
        }
        loom_player_withdraw();
        let mut calls = calls.map(Result::unwrap).filter(|call| call.message_type() == zbus::message::Type::MethodCall);
        for token in ["player1", "player2"] {
            let (hold, end) = (calls.next().unwrap(), calls.next().unwrap());
            let sender = hold.header().sender().unwrap()[1..].replace('.', "_");
            assert_eq!(hold.header().path().unwrap().as_str(), PORTAL_PATH);
            let body = hold.body();
            let (window, flags, options): (&str, u32, HashMap<&str, Value<'_>>) = body.deserialize().unwrap();
            assert_eq!((window, flags, options["handle_token"].clone()), ("", SUSPEND, token.into()));
            assert_eq!(end.header().member().unwrap(), "Close");
            assert_eq!(end.header().path().unwrap().as_str(), format!("{PORTAL_PATH}/request/{sender}/{token}"));
        }
        lock().take();
        let controls = Controls {
            event: ignored,
            position,
        };
        assert_eq!(
            (
                controls.rate(),
                controls.minimum_rate(),
                controls.maximum_rate()
            ),
            (1.0, 1.0, 1.0)
        );
    }

    #[test]
    fn requests_reach_the_app_with_their_values() {
        let controls = Controls { event: record, position };
        assert_eq!(controls.position(), 12_000_000);
        controls.play_pause();
        controls.seek(-5);
        controls.set_position(ObjectPath::try_from("/a").unwrap(), 7);
        assert!(controls.open_uri("file:///a").is_err());
        assert_eq!(*EVENTS.lock().unwrap(), [(PLAY_PAUSE, 0), (SEEK, -5), (SET_POSITION, 7)]);
    }

    #[test]
    fn apply_reuses_buffers_and_announces_only_changes() {
        let mut content = Content::default();
        content.status.reserve(32);
        content.title.reserve(32);
        let status_ptr = content.status.as_ptr();
        let title_ptr = content.title.as_ptr();
        let stopped = Publication {
            status: "Stopped",
            rate: 1.0,
            track: NO_TRACK,
            length: None,
            title: "",
            artists: Vec::new(),
            artwork: "",
            next: false,
            previous: false,
            seek: false,
        };
        assert!(content.apply(stopped).is_empty());
        assert_eq!(content.status.as_ptr(), status_ptr);
        assert_eq!(content.title.as_ptr(), title_ptr);
        let playing = |track| Publication {
            status: "Playing",
            rate: 1.0,
            track,
            length: Some(42),
            title: "Track",
            artists: vec!["Artist".into()],
            artwork: "",
            next: true,
            previous: false,
            seek: false,
        };
        let track = "/org/telegram/desktop/track/2";
        let changed = content.apply(playing(track));
        assert_eq!(names(changed), ["CanGoNext", "Metadata", "PlaybackStatus"]);
        assert_eq!(content.status.as_ptr(), status_ptr);
        assert_eq!(content.title.as_ptr(), title_ptr);
        assert!(content.apply(playing(track)).is_empty());
        assert!(content.apply(playing("invalid")).contains_key("Metadata"));
        assert_eq!(content.track.as_str(), NO_TRACK);
    }

    #[test]
    fn invalid_rates_are_ignored_and_keep_previous_rate() {
        let mut content = Content::default();
        assert_eq!(content.rate, 1.0);
        let publish = |content: &mut Content, rate| {
            content.apply(Publication {
                status: "Playing",
                rate,
                track: "/org/telegram/desktop/track/1",
                length: Some(60_000_000),
                title: "Track",
                artists: vec!["Artist".into()],
                artwork: "",
                next: false,
                previous: false,
                seek: false,
            })
        };
        assert!(!publish(&mut content, 1.5).is_empty());
        assert_eq!(content.rate, 1.5);
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, 0.0, -0.0] {
            assert!(
                publish(&mut content, invalid).is_empty(),
                "rate {invalid:?}"
            );
            assert_eq!(content.rate, 1.5, "rate {invalid:?}");
            assert!(
                publish(&mut content, invalid).is_empty(),
                "repeat rate {invalid:?}"
            );
            assert_eq!(content.rate, 1.5, "repeat rate {invalid:?}");
        }
        assert_eq!(
            names(publish(&mut content, 0.5)),
            ["MaximumRate", "MinimumRate", "Rate"]
        );
        assert_eq!(content.rate, 0.5);
    }
}
