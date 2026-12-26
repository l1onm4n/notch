use super::{Art, Command, Track};
use std::sync::Arc;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    GlobalSystemMediaTransportControlsSessionTimelineProperties as Timeline,
};
use windows::Storage::Streams::DataReader;

pub struct Player {
    manager: Manager,
    session: Option<Session>,
    art_of: String,
    art: Art,
}

fn thumbnail(session: &Session) -> windows::core::Result<Vec<u8>> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// Ticks of 100 ns
fn seconds(ticks: i64) -> f32 {
    ticks as f32 / 1e7
}

/// Windows keeps the position of the player's last report, so add the time played since then.
/// 0 stays 0: it means the player does not say.
fn position(reported: f32, since_report: f32, playing: bool) -> f32 {
    if playing && reported > 0.0 { reported + since_report.max(0.0) } else { reported }
}

fn since_report(timeline: &Timeline) -> Option<f32> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    let reported = timeline.LastUpdatedTime().ok()?.unix_millis();
    (reported > 0).then(|| (now - reported) as f32 / 1000.0)
}

impl Player {
    pub fn new() -> Option<Self> {
        let manager = Manager::RequestAsync().ok()?.join().ok()?;
        Some(Self { manager, session: None, art_of: String::new(), art: Art::None })
    }

    pub fn current(&mut self) -> Option<Track> {
        self.session = self.manager.GetCurrentSession().ok();
        let session = self.session.as_ref()?;
        let info = session.GetPlaybackInfo().ok()?;
        let status = info.PlaybackStatus().ok()?;
        if status != Status::Playing && status != Status::Paused {
            return None;
        }
        let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = properties.Title().unwrap_or_default().to_string_lossy();
        let artist = properties.Artist().unwrap_or_default().to_string_lossy();
        let app = session.SourceAppUserModelId().unwrap_or_default().to_string_lossy();
        let app = app.rsplit(['\\', '!']).next().unwrap_or_default().trim_end_matches(".exe").to_string();
        // The picture often arrives after the title, so ask again while there is none
        let key = format!("{title}\n{artist}");
        if key != self.art_of || self.art == Art::None {
            self.art = thumbnail(session).map(|b| Art::Bytes(Arc::new(b))).unwrap_or_default();
            self.art_of = key;
        }
        let timeline = session.GetTimelineProperties().ok();
        let time = |value: Option<windows::Foundation::TimeSpan>| value.map_or(0.0, |t| seconds(t.duration));
        let controls = info.Controls().ok();
        let can = |value: Option<windows::core::Result<bool>>| value.and_then(|v| v.ok()).unwrap_or(false);
        let playing = status == Status::Playing;
        let reported = time(timeline.as_ref().and_then(|t| t.Position().ok()));
        Some(Track {
            title: if title.is_empty() { app.clone() } else { title },
            artist,
            app,
            playing,
            position: position(reported, timeline.as_ref().and_then(since_report).unwrap_or(0.0), playing),
            length: time(timeline.as_ref().and_then(|t| t.EndTime().ok())),
            can_previous: can(controls.as_ref().map(|c| c.IsPreviousEnabled())),
            can_next: can(controls.as_ref().map(|c| c.IsNextEnabled())),
            can_seek: can(controls.as_ref().map(|c| c.IsPlaybackPositionEnabled())),
            art: self.art.clone(),
        })
    }

    pub fn send(&mut self, command: Command) {
        let Some(session) = self.session.as_ref() else { return };
        let sent = match command {
            Command::PlayPause => session.TryTogglePlayPauseAsync().and_then(|a| a.join()),
            Command::Previous => session.TrySkipPreviousAsync().and_then(|a| a.join()),
            Command::Next => session.TrySkipNextAsync().and_then(|a| a.join()),
            Command::Seek(at) => session.TryChangePlaybackPositionAsync((at * 1e7) as i64).and_then(|a| a.join()),
        };
        if let Err(error) = sent {
            eprintln!("notch: player did not take the command: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::position;

    #[test]
    fn position_counts_on_from_the_last_report() {
        assert_eq!(position(10.0, 5.0, true), 15.0);
        assert_eq!(position(10.0, 5.0, false), 10.0);
        assert_eq!(position(0.0, 5.0, true), 0.0);
    }
}
