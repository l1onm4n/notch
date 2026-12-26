use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const PAGES: [&str; 7] = ["Musik und Uhr", "Songtext", "Kalender", "Wetter", "System", "Akku und Geräte", "Downloads"];

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub speed: f32,        // percent
    pub bounce: f32,       // 0..100
    pub player_scale: f32, // percent
    pub idle_width: f32,
    pub music_width: f32,
    pub corner_radius: f32,
    pub open_on_hover: bool,
    pub hover_delay: f32, // ms
    pub cover_color: bool,
    /// Windows only: animate although its animation effects are switched off
    pub always_animate: bool,
    pub weather_place: String,
    pub tab_order: Vec<usize>,
    pub hidden_tabs: Vec<usize>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            speed: 100.0,
            bounce: 45.0,
            player_scale: 100.0,
            idle_width: 184.0,
            music_width: 264.0,
            corner_radius: 32.0,
            open_on_hover: true,
            hover_delay: 150.0,
            cover_color: true,
            always_animate: false,
            weather_place: String::new(),
            tab_order: (0..PAGES.len()).collect(),
            hidden_tabs: Vec::new(),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("notch").join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        let written = serde_json::to_string_pretty(self).map_err(std::io::Error::other).and_then(|text| {
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(&path, text)
        });
        if let Err(error) = written {
            eprintln!("notch: settings not saved: {error}");
        }
    }

    /// All pages in the chosen order, including hidden ones.
    pub fn all_tabs(&self) -> Vec<usize> {
        let mut tabs = Vec::new();
        for id in self.tab_order.iter().copied().chain(0..PAGES.len()) {
            if id < PAGES.len() && !tabs.contains(&id) {
                tabs.push(id);
            }
        }
        tabs
    }

    /// The pages the notch shows.
    pub fn order(&self) -> Vec<usize> {
        let shown: Vec<usize> = self.all_tabs().into_iter().filter(|id| !self.hidden_tabs.contains(id)).collect();
        if shown.is_empty() { vec![0] } else { shown }
    }
}

/// The page `step` entries away; the lyrics page (1) is skipped without music.
pub fn turn(order: &[usize], page: usize, step: i32, music: bool) -> usize {
    let at = |index: i32| usize::try_from(index).ok().and_then(|i| order.get(i).copied());
    let here = order.iter().position(|&id| id == page).map_or(0, |i| i as i32);
    let mut next = here + step;
    if !music && at(next) == Some(1) {
        next += step;
    }
    at(next).unwrap_or(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_repairs_bad_settings() {
        let config = Config { tab_order: vec![3, 3, 99, 1], hidden_tabs: vec![0, 2], ..Config::default() };
        assert_eq!(config.order(), vec![3, 1, 4, 5, 6]);
        let all_hidden = Config { hidden_tabs: (0..PAGES.len()).collect(), ..Config::default() };
        assert_eq!(all_hidden.order(), vec![0]);
    }

    #[test]
    fn turning_skips_lyrics_without_music() {
        let order = [0, 1, 2];
        assert_eq!(turn(&order, 0, 1, false), 2);
        assert_eq!(turn(&order, 0, 1, true), 1);
        assert_eq!(turn(&order, 0, -1, true), 0);
        assert_eq!(turn(&order, 2, 1, true), 2);
    }
}
