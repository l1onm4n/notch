//! Weather from open-meteo.com and lyrics from lrclib.net, both without an account.
use serde_json::Value;
use std::time::Duration;

fn get(url: &str, query: &[(&str, &str)]) -> Option<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .user_agent(concat!("notch/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut request = agent.get(url);
    for (key, value) in query {
        request = request.query(*key, *value);
    }
    let text = request.call().ok()?.body_mut().read_to_string().ok()?;
    serde_json::from_str(&text).ok()
}

pub struct Weather {
    pub name: String,
    pub text: String,
    pub details: String,
    pub air: String,
    pub temperature: String,
    pub icon: &'static str,
    pub hours: Vec<(String, &'static str, String)>,
}

fn degrees(value: &Value) -> String {
    format!("{}°", value.as_f64().unwrap_or_default().round())
}

/// WMO weather codes
fn describe(code: i64, day: bool) -> (&'static str, &'static str) {
    let (text, icon) = match code {
        0 => ("Klar", "clear"),
        1 => ("Überwiegend klar", "partly"),
        2 => ("Teils bewölkt", "partly"),
        3 => ("Bedeckt", "cloudy"),
        4..=48 => ("Nebel", "fog"),
        49..=57 => ("Nieselregen", "rain"),
        58..=67 => ("Regen", "rain"),
        68..=77 => ("Schnee", "snow"),
        78..=82 => ("Regenschauer", "rain"),
        83..=86 => ("Schneeschauer", "snow"),
        _ => ("Gewitter", "storm"),
    };
    let icon = match (icon, day) {
        ("clear", false) => "clear-night",
        ("partly", false) => "partly-night",
        _ => icon,
    };
    (text, icon)
}

pub fn weather(place: &str) -> Result<Weather, &'static str> {
    const DOWN: &str = "Wetter nicht erreichbar";
    let found = get("https://geocoding-api.open-meteo.com/v1/search", &[("count", "1"), ("language", "de"), ("name", place)]).ok_or(DOWN)?;
    let spot = found["results"].get(0).ok_or("Ort nicht gefunden")?;
    let forecast = get(
        "https://api.open-meteo.com/v1/forecast",
        &[
            ("latitude", &spot["latitude"].to_string()),
            ("longitude", &spot["longitude"].to_string()),
            ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day"),
            ("hourly", "temperature_2m,weather_code,is_day"),
            ("daily", "temperature_2m_max,temperature_2m_min"),
            ("timezone", "auto"),
            ("forecast_days", "2"),
        ],
    )
    .ok_or(DOWN)?;
    let now = &forecast["current"];
    let hourly = &forecast["hourly"];
    let times = hourly["time"].as_array().ok_or(DOWN)?;
    let clock = now["time"].as_str().ok_or(DOWN)?;
    let first = times.iter().position(|t| t.as_str() > Some(clock)).unwrap_or(0);
    let (text, icon) = describe(now["weather_code"].as_i64().unwrap_or(0), now["is_day"] == 1);
    let hours = [0, 3, 6, 9, 12, 15]
        .iter()
        .filter_map(|step| {
            let i = first + step;
            let time = times.get(i)?.as_str()?.get(11..16)?.to_string();
            let (_, icon) = describe(hourly["weather_code"][i].as_i64().unwrap_or(0), hourly["is_day"][i] == 1);
            Some((time, icon, degrees(&hourly["temperature_2m"][i])))
        })
        .collect();
    Ok(Weather {
        name: spot["name"].as_str().unwrap_or(place).to_string(),
        text: text.to_string(),
        details: format!(
            "H {}  T {}  ·  Gefühlt {}",
            degrees(&forecast["daily"]["temperature_2m_max"][0]),
            degrees(&forecast["daily"]["temperature_2m_min"][0]),
            degrees(&now["apparent_temperature"])
        ),
        air: format!(
            "Wind {} km/h  ·  Feuchte {} %",
            now["wind_speed_10m"].as_f64().unwrap_or_default().round(),
            now["relative_humidity_2m"]
        ),
        temperature: degrees(&now["temperature_2m"]),
        icon,
        hours,
    })
}

#[derive(Default, Clone)]
pub struct Lyrics {
    /// (seconds, text); seconds are 0 when the lyrics carry no timestamps
    pub lines: Vec<(f32, String)>,
    pub timed: bool,
    pub message: String,
}

/// "Title (feat. X) - Remastered 2011" is filed as "Title"
fn plain_title(track: &str) -> String {
    let mut title = track.to_string();
    for open in ["(feat", "(ft", "(with", "(mit", "[feat", "[ft", "[with", "[mit"] {
        // ASCII lowering keeps the byte positions
        if let Some(start) = title.to_ascii_lowercase().find(open) {
            title.truncate(start);
        }
    }
    if let Some(start) = title.rfind(" - ") {
        let tail = title[start..].to_ascii_lowercase();
        if ["remaster", "version", "edit", "mix", "live"].iter().any(|word| tail.contains(word)) {
            title.truncate(start);
        }
    }
    title.trim().to_string()
}

pub fn parse_lrc(lrc: &str) -> Vec<(f32, String)> {
    let mut lines = Vec::new();
    for row in lrc.lines() {
        let mut rest = row.trim_start();
        let mut stamps = Vec::new();
        while let Some(inner) = rest.strip_prefix('[') {
            let Some((stamp, after)) = inner.split_once(']') else { break };
            if let Some((minutes, seconds)) = stamp.split_once(':')
                && let (Ok(m), Ok(s)) = (minutes.parse::<f32>(), seconds.parse::<f32>())
            {
                stamps.push(m * 60.0 + s);
            }
            rest = after.trim_start();
        }
        let text = if rest.trim().is_empty() { "♪" } else { rest.trim() };
        lines.extend(stamps.into_iter().map(|at| (at, text.to_string())));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines
}

/// Line being sung, -1 before the first one. Without timestamps it follows the song's progress.
pub fn line_at(lyrics: &Lyrics, position: f32, length: f32) -> i32 {
    let count = lyrics.lines.len() as i32;
    if lyrics.timed {
        lyrics.lines.iter().take_while(|line| line.0 <= position).count() as i32 - 1
    } else if length > 0.0 {
        ((count as f32 * position / length) as i32).min(count - 1)
    } else {
        0
    }
}

pub fn lyrics(track: &str, artist: &str, length: f32) -> Option<Lyrics> {
    let found = get(
        "https://lrclib.net/api/search",
        &[("track_name", &plain_title(track)), ("artist_name", artist.split(", ").next().unwrap_or(artist))],
    )?;
    let mut songs = found.as_array()?.clone();
    let off = |song: &Value| (song["duration"].as_f64().unwrap_or(0.0) as f32 - length).abs();
    songs.sort_by(|a, b| off(a).total_cmp(&off(b)));
    let text = |song: &Value, key: &str| song[key].as_str().filter(|t| !t.is_empty()).map(str::to_string);
    let mut result = Lyrics::default();
    // Timestamps only fit the same recording
    if let Some(synced) = songs.iter().filter(|s| off(s) <= 3.0).find_map(|s| text(s, "syncedLyrics")) {
        result.lines = parse_lrc(&synced);
        result.timed = true;
    } else if let Some(plain) = songs.iter().find_map(|s| text(s, "plainLyrics")) {
        result.lines = plain.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| (0.0, l.to_string())).collect();
    }
    if result.lines.is_empty() {
        let instrumental = songs.iter().any(|s| s["instrumental"] == true);
        result.message = if instrumental { "Nur Musik, kein Text" } else { "Kein Songtext gefunden" }.to_string();
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_and_current_line() {
        let lines = parse_lrc("[ar: x]\n[00:12.50]Hello\n[01:00.00][00:05.00] Again\n[00:20.00]\n");
        let texts: Vec<_> = lines.iter().map(|l| (l.0, l.1.as_str())).collect();
        assert_eq!(texts, [(5.0, "Again"), (12.5, "Hello"), (20.0, "♪"), (60.0, "Again")]);
        let song = Lyrics { lines, timed: true, message: String::new() };
        assert_eq!(line_at(&song, 1.0, 100.0), -1);
        assert_eq!(line_at(&song, 13.0, 100.0), 1);
    }

    #[test]
    fn titles_lose_their_extras() {
        assert_eq!(plain_title("Song (feat. Somebody) - Remastered 2011"), "Song");
        assert_eq!(plain_title("Über - Alles"), "Über - Alles");
    }
}
