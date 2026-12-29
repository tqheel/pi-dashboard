//! Talks to a running VLC over D-Bus, using the MPRIS media player interface.
use gtk::{gio, glib, prelude::*};

const PREFIX: &str = "org.mpris.MediaPlayer2.vlc";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// Calls block the interface, so give up quickly if VLC hangs.
const TIMEOUT_MS: i32 = 1000;

/// A movie that is open in VLC.
pub struct Vlc {
    bus: gio::DBusConnection,
    name: String,
    track: String,
    pub uri: String,
    /// Microseconds.
    pub position: i64,
    playing: bool,
}

fn call(
    bus: &gio::DBusConnection,
    name: &str,
    path: &str,
    method: (&str, &str),
    arguments: Option<&glib::Variant>,
) -> Option<glib::Variant> {
    bus.call_sync(
        Some(name),
        path,
        method.0,
        method.1,
        arguments,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        TIMEOUT_MS,
        gio::Cancellable::NONE,
    )
    .map_err(|e| eprintln!("vlc: {e}"))
    .ok()
}

impl Vlc {
    /// The movie playing in VLC, or else one that is paused.
    pub fn find() -> Option<Self> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        let dbus = "org.freedesktop.DBus";
        let names = call(&bus, dbus, "/org/freedesktop/DBus", (dbus, "ListNames"), None)?;
        let mut open: Vec<Self> = names
            .child_value(0)
            .get::<Vec<String>>()?
            .into_iter()
            .filter(|name| name.starts_with(PREFIX))
            .filter_map(|name| Self::read(&bus, name))
            .collect();
        let index = open.iter().position(|v| v.playing).unwrap_or(0);
        (!open.is_empty()).then(|| open.swap_remove(index))
    }

    fn read(bus: &gio::DBusConnection, name: String) -> Option<Self> {
        let all = ("org.freedesktop.DBus.Properties", "GetAll");
        let reply = call(bus, &name, PATH, all, Some(&(PLAYER,).to_variant()))?;
        let properties = glib::VariantDict::new(Some(&reply.child_value(0)));
        let metadata = properties.lookup_value("Metadata", None)?;
        let metadata = glib::VariantDict::new(Some(&metadata));
        let text = |dict: &glib::VariantDict, key: &str| {
            dict.lookup_value(key, None).and_then(|v| v.str().map(String::from))
        };
        Some(Self {
            bus: bus.clone(),
            track: text(&metadata, "mpris:trackid")?,
            uri: text(&metadata, "xesam:url")?,
            position: properties.lookup_value("Position", None)?.get()?,
            playing: text(&properties, "PlaybackStatus").as_deref() == Some("Playing"),
            name,
        })
    }

    pub fn pause(&self) {
        call(&self.bus, &self.name, PATH, (PLAYER, "Pause"), None);
    }

    /// Moves VLC to a position, if it still has the same movie open.
    pub fn set_position(&self, microseconds: i64) {
        let same = Self::read(&self.bus, self.name.clone())
            .is_some_and(|now| now.track == self.track && now.uri == self.uri);
        if !same {
            return;
        }
        if let Ok(track) = glib::variant::ObjectPath::try_from(self.track.clone()) {
            let arguments = (track, microseconds).to_variant();
            call(&self.bus, &self.name, PATH, (PLAYER, "SetPosition"), Some(&arguments));
        }
    }
}
