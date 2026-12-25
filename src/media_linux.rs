use super::{Art, Command, Track};
use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy, fdo::DBusProxy, proxy::Builder};
use zbus::proxy::CacheProperties;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

const PREFIX: &str = "org.mpris.MediaPlayer2.";

pub struct Player {
    bus: Connection,
    name: Option<String>,
    track_id: String,
}

fn proxy(bus: &Connection, name: &str, interface: &'static str) -> Option<Proxy<'static>> {
    Builder::<Proxy>::new(bus)
        .destination(name.to_string())
        .ok()?
        .path("/org/mpris/MediaPlayer2")
        .ok()?
        .interface(interface)
        .ok()?
        .cache_properties(CacheProperties::No)
        .build()
        .ok()
}

fn text(value: Option<&OwnedValue>) -> String {
    match value.map(|v| &**v) {
        Some(Value::Str(s)) => s.to_string(),
        Some(Value::ObjectPath(p)) => p.to_string(),
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|v| if let Value::Str(s) = v { Some(s.as_str()) } else { None })
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    }
}

fn number(value: Option<&OwnedValue>) -> i64 {
    match value.map(|v| &**v) {
        Some(Value::I64(n)) => *n,
        Some(Value::U64(n)) => *n as i64,
        Some(Value::I32(n)) => i64::from(*n),
        Some(Value::U32(n)) => i64::from(*n),
        _ => 0,
    }
}

impl Player {
    pub fn new() -> Option<Self> {
        Some(Self { bus: Connection::session().ok()?, name: None, track_id: String::new() })
    }

    /// A playing player wins; otherwise the paused one shown before, or any paused one.
    pub fn current(&mut self) -> Option<Track> {
        let names = DBusProxy::new(&self.bus).ok()?.list_names().ok()?;
        let mut paused = None;
        let mut chosen = None;
        for name in names.iter().map(|n| n.as_str()).filter(|n| n.starts_with(PREFIX)) {
            let Some(player) = proxy(&self.bus, name, "org.mpris.MediaPlayer2.Player") else { continue };
            let Ok(status) = player.get_property::<String>("PlaybackStatus") else { continue };
            if status == "Stopped" {
                continue;
            }
            let app: String = proxy(&self.bus, name, "org.mpris.MediaPlayer2")
                .and_then(|p| p.get_property("Identity").ok())
                .unwrap_or_default();
            // Rustify adds the device to its name while the music plays somewhere else: "Rustify · Phone"
            if app.starts_with("Rustify · ") {
                continue;
            }
            let found = (name.to_string(), app, player, status == "Playing");
            if found.3 {
                chosen = Some(found);
                break;
            }
            if paused.is_none() || self.name.as_deref() == Some(name) {
                paused = Some(found);
            }
        }
        let Some((name, app, player, playing)) = chosen.or(paused) else {
            self.name = None;
            return None;
        };
        self.name = Some(name);
        let data: HashMap<String, OwnedValue> = player.get_property("Metadata").unwrap_or_default();
        self.track_id = text(data.get("mpris:trackid"));
        let flag = |name| player.get_property::<bool>(name).unwrap_or(false);
        let art = text(data.get("mpris:artUrl"));
        let title = text(data.get("xesam:title"));
        Some(Track {
            title: if title.is_empty() { app.clone() } else { title },
            artist: text(data.get("xesam:artist")),
            app,
            playing,
            position: player.get_property::<i64>("Position").unwrap_or(0) as f32 / 1e6,
            length: number(data.get("mpris:length")) as f32 / 1e6,
            can_previous: flag("CanGoPrevious"),
            can_next: flag("CanGoNext"),
            can_seek: flag("CanSeek"),
            art: if art.is_empty() { Art::None } else { Art::Url(art) },
        })
    }

    pub fn send(&mut self, command: Command) {
        let Some(player) = self.name.as_ref().and_then(|n| proxy(&self.bus, n, "org.mpris.MediaPlayer2.Player")) else { return };
        let sent = match command {
            Command::PlayPause => player.call_method("PlayPause", &()),
            Command::Previous => player.call_method("Previous", &()),
            Command::Next => player.call_method("Next", &()),
            Command::Seek(seconds) => match ObjectPath::try_from(self.track_id.as_str()) {
                Ok(id) => player.call_method("SetPosition", &(id, (seconds * 1e6) as i64)),
                Err(_) => return,
            },
        };
        if let Err(error) = sent {
            eprintln!("notch: player did not take the command: {error}");
        }
    }
}
