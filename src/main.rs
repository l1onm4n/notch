// No console window on Windows
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod media;
mod online;
mod system;

use chrono::{Datelike, Local, NaiveDate, Timelike};
use config::{Config, PAGES};
use media::{Art, Command, Player, Track};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{Color, ComponentHandle, Global, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

slint::include_modules!();

const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const DAYS: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn icon(name: &str) -> Image {
    macro_rules! embedded {
        ($($n:literal),*) => {
            match name {
                $($n => include_bytes!(concat!("../assets/", $n, ".svg")).as_slice(),)*
                _ => include_bytes!("../assets/cloudy.svg").as_slice(),
            }
        };
    }
    let svg = embedded!("clear", "clear-night", "partly", "partly-night", "fog", "rain", "snow", "storm");
    Image::load_from_svg_data(svg).unwrap_or_default()
}

/// Where the song is right now. Counts by itself, because some players answer 0 while they play.
struct Clock {
    base: f32,
    since: Instant,
    playing: bool,
}

impl Clock {
    fn position(&self) -> f32 {
        self.base + if self.playing { self.since.elapsed().as_secs_f32() } else { 0.0 }
    }
    fn set(&mut self, seconds: f32) {
        self.base = seconds;
        self.since = Instant::now();
    }
    fn update(&mut self, track: &Track, new_song: bool) {
        if new_song {
            self.set(track.position);
        } else if track.position > 0.0 && (track.position - self.position()).abs() > 1.0 {
            self.set(track.position);
        }
        if track.playing != self.playing {
            self.set(self.position());
            self.playing = track.playing;
        }
    }
}

struct App {
    config: Config,
    track: Option<Track>,
    clock: Clock,
    lyrics: online::Lyrics,
    lyrics_of: String,
    weather_at: Option<Instant>,
    weather_request: u32,
    day: Option<NaiveDate>,
}

/// Cover picture and the colour taken from it
struct Cover {
    pixels: SharedPixelBuffer<Rgba8Pixel>,
    accent: Color,
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let hex: Vec<u8> = bytes.by_ref().take(2).collect();
            if let Some(value) = std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(value);
                continue;
            }
        }
        out.push(byte);
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Average of the colourful pixels, lightened so it stays readable on black; grey covers give white.
fn accent(pixels: &[u8]) -> Color {
    let (mut sum, mut total) = ([0f32; 3], 0f32);
    for px in pixels.chunks_exact(4) {
        let weight = f32::from(px[..3].iter().max().unwrap() - px[..3].iter().min().unwrap());
        for (channel, value) in sum.iter_mut().zip(px) {
            *channel += f32::from(*value) * weight;
        }
        total += weight;
    }
    let [r, g, b] = sum.map(|c| c / total.max(1.0) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (chroma, light) = (max - min, (max + min) / 2.0);
    let saturation = if chroma == 0.0 { 0.0 } else { chroma / (1.0 - (2.0 * light - 1.0).abs()) };
    if saturation <= 0.12 {
        return Color::from_rgb_u8(255, 255, 255);
    }
    let hue = 60.0 * if max == r { ((g - b) / chroma).rem_euclid(6.0) } else if max == g { (b - r) / chroma + 2.0 } else { (r - g) / chroma + 4.0 };
    let (s, l) = (saturation.clamp(0.5, 0.85), light.max(0.7));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let channel = |n: f32| {
        let k = (n + hue / 60.0).rem_euclid(6.0);
        let v = l + c / 2.0 - c * (k.min(4.0 - k)).clamp(0.0, 1.0);
        (v * 255.0).round() as u8
    };
    Color::from_rgb_u8(channel(5.0), channel(3.0), channel(1.0))
}

fn cover(art: &Art) -> Option<Cover> {
    let bytes = match art {
        Art::None => return None,
        Art::Bytes(bytes) => bytes.to_vec(),
        Art::Url(url) if url.starts_with("file://") => std::fs::read(percent_decode(&url[7..])).ok()?,
        Art::Url(url) if url.starts_with("http") => ureq::get(url.as_str()).call().ok()?.body_mut().read_to_vec().ok()?,
        Art::Url(_) => return None,
    };
    let picture = image::load_from_memory(&bytes).ok()?;
    let large = picture.resize_to_fill(160, 160, image::imageops::FilterType::Triangle).to_rgba8();
    let small = picture.resize_exact(12, 12, image::imageops::FilterType::Triangle).to_rgba8();
    Some(Cover { pixels: SharedPixelBuffer::clone_from_slice(large.as_raw(), 160, 160), accent: accent(small.as_raw()) })
}

thread_local!(static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) });

/// Runs `change` on the UI thread
fn on_ui(ui: &slint::Weak<Notch>, change: impl FnOnce(&Notch, &mut App) + Send + 'static) {
    let _ = ui.upgrade_in_event_loop(move |ui| {
        if let Some(app) = APP.with(|a| a.borrow().clone()) {
            change(&ui, &mut app.borrow_mut());
        }
    });
}

fn media_thread(ui: slint::Weak<Notch>, commands: Receiver<Command>) {
    std::thread::spawn(move || {
        let Some(mut player) = Player::new() else {
            eprintln!("notch: no access to the media players");
            return;
        };
        let mut art = Art::None;
        loop {
            match commands.recv_timeout(Duration::from_millis(500)) {
                Ok(command) => {
                    player.send(command);
                    std::thread::sleep(Duration::from_millis(120));
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            let track = player.current();
            let now = track.as_ref().map(|t| t.art.clone()).unwrap_or_default();
            let changed = (now != art).then(|| {
                art = now;
                cover(&art)
            });
            on_ui(&ui, move |ui, app| show_track(ui, app, track, changed));
        }
    });
}

fn show_track(ui: &Notch, app: &mut App, track: Option<Track>, changed_cover: Option<Option<Cover>>) {
    if let Some(cover) = changed_cover {
        ui.set_has_cover(cover.is_some());
        ui.set_accent(match &cover {
            Some(c) if app.config.cover_color => c.accent,
            _ => Color::from_rgb_u8(255, 255, 255),
        });
        ui.set_cover(cover.map_or_else(Image::default, |c| Image::from_rgba8(c.pixels)));
    }
    let key = |t: &Track| format!("{}\n{}", t.title, t.artist);
    let new_song = track.as_ref().map(key) != app.track.as_ref().map(key);
    ui.set_active(track.is_some());
    ui.set_playing(track.as_ref().is_some_and(|t| t.playing));
    if let Some(t) = &track {
        app.clock.update(t, new_song);
        ui.set_track(t.title.as_str().into());
        ui.set_artist(t.artist.as_str().into());
        ui.set_app(t.app.as_str().into());
        ui.set_length(t.length);
        ui.set_can_previous(t.can_previous);
        ui.set_can_next(t.can_next);
        ui.set_can_seek(t.can_seek);
    }
    app.track = track;
    ui.set_first_page(first_page(&app.config, app.track.is_some()));
}

fn first_page(config: &Config, music: bool) -> i32 {
    config.order().into_iter().find(|&id| id != 1 || music).unwrap_or(0) as i32
}

fn time_text(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{}:{:02}", s / 60, s % 60)
}

fn calendar(ui: &Notch, today: NaiveDate) {
    let pages = Pages::get(ui);
    let first = today.with_day(1).unwrap();
    let lead = first.weekday().num_days_from_monday();
    let count = (1..=31).rev().find(|&d| today.with_day(d).is_some()).unwrap();
    let mut days: Vec<Day> = (0..lead).map(|_| Day::default()).collect();
    days.extend((1..=count).map(|d| Day {
        label: d.to_string().into(),
        today: d == today.day(),
        weekend: (lead + d - 1) % 7 >= 5,
    }));
    let weekday = DAYS[today.weekday().num_days_from_monday() as usize];
    let month = MONTHS[today.month0() as usize];
    pages.set_month(month.into());
    pages.set_year(today.year().to_string().into());
    pages.set_day_number(today.day().to_string().into());
    pages.set_weekday(weekday.into());
    pages.set_weekdays(model(["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"].iter().map(|&d| SharedString::from(d)).collect()));
    pages.set_days(model(days));
    ui.set_date(format!("{weekday}, {}. {month}", today.day()).into());
}

/// Refreshes clock, song position and the lyric line; loads lyrics when their page is up.
fn tick(ui: &Notch, app: &mut App, weak: &slint::Weak<Notch>, page: i32) {
    let now = Local::now();
    if app.day != Some(now.date_naive()) {
        app.day = Some(now.date_naive());
        calendar(ui, now.date_naive());
    }
    ui.set_time(format!("{:02}:{:02}", now.hour(), now.minute()).into());
    if page < 0 {
        return;
    }
    let Some(track) = app.track.clone() else { return };
    let position = app.clock.position().min(if track.length > 0.0 { track.length } else { f32::MAX });
    ui.set_position(position);
    ui.set_position_text(time_text(position).into());
    ui.set_remaining_text(format!("-{}", time_text(track.length - position)).into());
    if page != 1 {
        return;
    }
    let song = format!("{}\n{}", track.title, track.artist);
    let pages = Pages::get(ui);
    if song != app.lyrics_of {
        app.lyrics_of = song.clone();
        app.lyrics = online::Lyrics::default();
        pages.set_lyrics(model(Vec::new()));
        pages.set_lyrics_message("Songtext wird geladen …".into());
        let weak = weak.clone();
        std::thread::spawn(move || {
            // Title, artist and length arrive one after the other
            std::thread::sleep(Duration::from_millis(300));
            let found = online::lyrics(&track.title, &track.artist, track.length);
            on_ui(&weak, move |ui, app| {
                if app.lyrics_of != song {
                    return;
                }
                let pages = Pages::get(ui);
                match found {
                    Some(lyrics) => {
                        pages.set_lyrics(model(lyrics.lines.iter().map(|l| Line { text: l.1.as_str().into() }).collect()));
                        pages.set_lyrics_timed(lyrics.timed);
                        pages.set_lyrics_message(lyrics.message.as_str().into());
                        app.lyrics = lyrics;
                    }
                    None => {
                        pages.set_lyrics_message("Songtexte nicht erreichbar".into());
                        app.lyrics_of.clear(); // try again next time
                    }
                }
            });
        });
    }
    pages.set_lyric_line(online::line_at(&app.lyrics, position, track.length));
}

fn load_weather(ui: &Notch, app: &mut App, weak: &slint::Weak<Notch>) {
    let place = app.config.weather_place.trim().to_string();
    let pages = Pages::get(ui);
    pages.set_weather_needs_place(place.is_empty());
    if place.is_empty() {
        pages.set_weather_ready(false);
        pages.set_weather_message("Noch kein Ort eingestellt".into());
        return;
    }
    if app.weather_at.is_some_and(|at| at.elapsed() < Duration::from_secs(30 * 60)) {
        return;
    }
    app.weather_at = Some(Instant::now());
    app.weather_request += 1;
    let request = app.weather_request;
    if !pages.get_weather_ready() {
        pages.set_weather_message("Wetter wird geladen …".into());
    }
    let weak = weak.clone();
    std::thread::spawn(move || {
        let found = online::weather(&place);
        on_ui(&weak, move |ui, app| {
            if request != app.weather_request {
                return;
            }
            let pages = Pages::get(ui);
            match found {
                Ok(w) => {
                    pages.set_weather_name(w.name.into());
                    pages.set_weather_text(w.text.into());
                    pages.set_weather_details(w.details.into());
                    pages.set_weather_air(w.air.into());
                    pages.set_weather_temperature(w.temperature.into());
                    pages.set_weather_icon(icon(w.icon));
                    pages.set_hours(model(w.hours.into_iter().map(|(time, name, temperature)| Hour { time: time.into(), icon: icon(name), temperature: temperature.into() }).collect()));
                    pages.set_weather_ready(true);
                }
                Err(message) => {
                    pages.set_weather_ready(false);
                    pages.set_weather_needs_place(message == "Ort nicht gefunden");
                    pages.set_weather_message(message.into());
                    app.weather_at = None;
                }
            }
        });
    });
}

/// Samples system, battery and downloads while one of those pages is open.
fn stats_thread(ui: slint::Weak<Notch>, page: Arc<AtomicI32>, wake: Receiver<()>) {
    std::thread::spawn(move || {
        let mut sampler = system::Sampler::new();
        loop {
            match page.load(Ordering::Relaxed) {
                4 => {
                    let meters = sampler.as_mut().map(system::Sampler::meters).unwrap_or_default();
                    on_ui(&ui, move |ui, _| {
                        Pages::get(ui).set_meters(model(meters.into_iter().map(|m| Meter { name: m.name.into(), value: m.value.into(), share: m.share }).collect()));
                    });
                }
                5 => {
                    let list = system::batteries();
                    on_ui(&ui, move |ui, _| {
                        Pages::get(ui).set_devices(model(list.into_iter().map(|b| Device { name: b.name.into(), note: b.note.into(), percent: b.percent }).collect()));
                    });
                }
                6 => {
                    let list = system::downloads(&system::download_dir());
                    on_ui(&ui, move |ui, _| {
                        Pages::get(ui).set_files(model(list.into_iter().map(|d| FileRow { name: d.name.into(), note: d.note.into(), path: d.path.to_string_lossy().as_ref().into() }).collect()));
                    });
                }
                _ => {}
            }
            if wake.recv_timeout(Duration::from_millis(1500)) == Err(RecvTimeoutError::Disconnected) {
                return;
            }
        }
    });
}

fn apply(ui: &Notch, config: &Config, music: bool) {
    ui.set_speed(config.speed.clamp(25.0, 300.0) / 100.0);
    ui.set_bounce(config.bounce.clamp(0.0, 100.0) / 100.0);
    ui.set_player_scale(config.player_scale.clamp(80.0, 160.0) / 100.0);
    ui.set_idle_width(config.idle_width.clamp(80.0, 300.0));
    ui.set_music_width(config.music_width.clamp(120.0, 380.0));
    ui.set_corner_radius(config.corner_radius.clamp(8.0, 48.0));
    ui.set_open_on_hover(config.open_on_hover);
    ui.set_hover_delay(config.hover_delay as i64);
    ui.set_order(model(config.order().into_iter().map(|id| id as i32).collect()));
    ui.set_first_page(first_page(config, music));
}

fn tabs(config: &Config) -> ModelRc<Tab> {
    model(config.all_tabs().into_iter().map(|id| Tab { id: id as i32, name: PAGES[id].into(), shown: !config.hidden_tabs.contains(&id) }).collect())
}

fn open_settings(ui: &Notch, app: &Rc<RefCell<App>>, slot: &Rc<RefCell<Option<Settings>>>) -> Result<(), slint::PlatformError> {
    if let Some(window) = slot.borrow().as_ref() {
        return window.show();
    }
    let window = Settings::new()?;
    {
        let config = &app.borrow().config;
        window.set_speed(config.speed);
        window.set_bounce(config.bounce);
        window.set_player_scale(config.player_scale);
        window.set_idle_width(config.idle_width);
        window.set_music_width(config.music_width);
        window.set_corner_radius(config.corner_radius);
        window.set_open_on_hover(config.open_on_hover);
        window.set_hover_delay(config.hover_delay);
        window.set_cover_color(config.cover_color);
        window.set_always_animate(config.always_animate);
        window.set_weather_place(config.weather_place.as_str().into());
        window.set_tabs(tabs(config));
    }

    // Saves, then shows the change in the notch right away
    let commit = {
        let (ui, app) = (ui.as_weak(), app.clone());
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let app = app.borrow();
            let music = app.track.is_some();
            app.config.save();
            apply(&ui, &app.config, music);
            ui.invoke_apply_size();
        }
    };
    let commit = Rc::new(commit);

    window.on_changed_by_user({
        let (window, app, commit) = (window.as_weak(), app.clone(), commit.clone());
        move || {
            let Some(w) = window.upgrade() else { return };
            {
                let mut app = app.borrow_mut();
                let place = w.get_weather_place().trim().to_string();
                if place != app.config.weather_place {
                    app.weather_at = None;
                }
                let c = &mut app.config;
                c.speed = w.get_speed();
                c.bounce = w.get_bounce();
                c.player_scale = w.get_player_scale();
                c.idle_width = w.get_idle_width();
                c.music_width = w.get_music_width();
                c.corner_radius = w.get_corner_radius();
                c.open_on_hover = w.get_open_on_hover();
                c.hover_delay = w.get_hover_delay();
                c.cover_color = w.get_cover_color();
                c.always_animate = w.get_always_animate();
                c.weather_place = place;
            }
            commit();
        }
    });
    window.on_move_tab({
        let (window, app, commit) = (window.as_weak(), app.clone(), commit.clone());
        move |id, step| {
            {
                let config = &mut app.borrow_mut().config;
                let mut order = config.all_tabs();
                let Some(at) = order.iter().position(|&t| t == id as usize) else { return };
                let to = at.saturating_add_signed(step as isize).min(order.len() - 1);
                order.swap(at, to);
                config.tab_order = order;
            }
            if let Some(w) = window.upgrade() {
                w.set_tabs(tabs(&app.borrow().config));
            }
            commit();
        }
    });
    window.on_show_tab({
        let (app, commit) = (app.clone(), commit.clone());
        move |id, shown| {
            {
                let hidden = &mut app.borrow_mut().config.hidden_tabs;
                hidden.retain(|&t| t != id as usize);
                if !shown {
                    hidden.push(id as usize);
                }
            }
            commit();
        }
    });
    // Forget the window when it closes, so the next one starts from the saved values
    window.window().on_close_requested({
        let slot = Rc::downgrade(slot);
        move || {
            let slot = slot.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(slot) = slot.upgrade() {
                    slot.borrow_mut().take();
                }
            });
            slint::CloseRequestResponse::HideWindow
        }
    });
    window.show()?;
    *slot.borrow_mut() = Some(window);
    Ok(())
}

/// Top centre of the primary screen
fn place(ui: &Notch, width: f32, height: f32) {
    let window = ui.window();
    window.set_size(slint::LogicalSize::new(width, height));
    let scale = window.scale_factor();
    let screen = window
        .with_winit_window(|w| w.primary_monitor().or_else(|| w.current_monitor()).map(|m| (m.position(), m.size())))
        .flatten();
    if let Some((at, size)) = screen {
        let x = at.x + (size.width as i32 - (width * scale) as i32) / 2;
        window.set_position(slint::PhysicalPosition::new(x, at.y));
    }
}

/// Slint skips animations while Windows has its animation effects off, and asks again whenever
/// a window gets the focus, so this has to be repeated. There is no public call for it.
#[cfg(windows)]
fn always_animate(ui: &Notch) {
    use slint::private_unstable_api::re_exports::WindowInner;
    WindowInner::from_pub(ui.window()).context().set_motion_preference(Default::default());
}

/// The first window is the notch: no frame, not in the task bar, above the panels.
fn select_backend() -> Result<(), slint::PlatformError> {
    static NOTCH: AtomicBool = AtomicBool::new(true);
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes: winit::window::WindowAttributes| {
            if !NOTCH.swap(false, Ordering::Relaxed) {
                return attributes;
            }
            let attributes = attributes.with_transparent(true).with_active(false);
            #[cfg(target_os = "linux")]
            let attributes = {
                use winit::platform::x11::{WindowAttributesExtX11, WindowType};
                attributes.with_x11_window_type(vec![WindowType::Dock])
            };
            #[cfg(windows)]
            let attributes = {
                use winit::platform::windows::WindowAttributesExtWindows;
                attributes.with_skip_taskbar(true)
            };
            attributes
        })
        .select()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    select_backend()?;
    let ui = Notch::new()?;
    let app = Rc::new(RefCell::new(App {
        config: Config::load(),
        track: None,
        clock: Clock { base: 0.0, since: Instant::now(), playing: false },
        lyrics: online::Lyrics::default(),
        lyrics_of: String::new(),
        weather_at: None,
        weather_request: 0,
        day: None,
    }));
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));
    apply(&ui, &app.borrow().config, false);

    let page = Arc::new(AtomicI32::new(-1));
    let (commands, command_queue): (Sender<Command>, _) = channel();
    let (wake, woken) = channel();
    media_thread(ui.as_weak(), command_queue);
    stats_thread(ui.as_weak(), page.clone(), woken);

    let send = move |command| {
        let _ = commands.send(command);
    };
    ui.on_play_pause({
        let send = send.clone();
        move || send(Command::PlayPause)
    });
    ui.on_previous({
        let send = send.clone();
        move || send(Command::Previous)
    });
    ui.on_next({
        let send = send.clone();
        move || send(Command::Next)
    });
    ui.on_seek({
        let app = app.clone();
        move |seconds| {
            app.borrow_mut().clock.set(seconds);
            send(Command::Seek(seconds));
        }
    });
    ui.on_turn({
        let (ui, app) = (ui.as_weak(), app.clone());
        move |step| {
            let Some(ui) = ui.upgrade() else { return };
            let next = {
                let app = app.borrow();
                config::turn(&app.config.order(), ui.get_page() as usize, step, app.track.is_some())
            };
            ui.set_page(next as i32);
        }
    });
    ui.on_resize({
        let ui = ui.as_weak();
        move |width, height| {
            if let Some(ui) = ui.upgrade() {
                place(&ui, width, height);
            }
        }
    });
    ui.on_visible_page({
        let (ui, app, page) = (ui.as_weak(), app.clone(), page.clone());
        move |now| {
            page.store(now, Ordering::Relaxed);
            let _ = wake.send(());
            let Some(ui) = ui.upgrade() else { return };
            // May run while the state is borrowed, so wait for the next turn of the event loop
            let (ui, app) = (ui.as_weak(), app.clone());
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let (3, Some(ui)) = (now, ui.upgrade()) {
                    load_weather(&ui, &mut app.borrow_mut(), &ui.as_weak());
                }
            });
        }
    });
    Pages::get(&ui).on_open_file(|path| {
        if let Err(error) = open::that_detached(path.as_str()) {
            eprintln!("notch: could not open {path}: {error}");
        }
    });
    Pages::get(&ui).on_open_downloads(|| {
        if let Err(error) = open::that_detached(system::download_dir()) {
            eprintln!("notch: could not open the downloads folder: {error}");
        }
    });

    let settings: Rc<RefCell<Option<Settings>>> = Rc::default();
    let show_settings = {
        let (ui, app, settings) = (ui.as_weak(), app.clone(), settings.clone());
        move || {
            let (ui, app, settings) = (ui.clone(), app.clone(), settings.clone());
            slint::Timer::single_shot(Duration::ZERO, move || {
                let Some(ui) = ui.upgrade() else { return };
                if let Err(error) = open_settings(&ui, &app, &settings) {
                    eprintln!("notch: no settings window: {error}");
                }
            });
        }
    };
    ui.on_settings(show_settings.clone());
    Pages::get(&ui).on_settings(show_settings.clone());

    // Some desktops have no tray; the notch still works, settings stay on right click
    let tray = Tray::new().and_then(|tray| {
        tray.on_settings(show_settings);
        tray.on_quit(|| {
            let _ = slint::quit_event_loop();
        });
        tray.show().map(|()| tray)
    });
    if let Err(error) = &tray {
        eprintln!("notch: no tray icon: {error}");
    }

    let ticker = slint::Timer::default();
    ticker.start(slint::TimerMode::Repeated, Duration::from_millis(100), {
        let (ui, app, page) = (ui.as_weak(), app.clone(), page.clone());
        move || {
            if let Some(ui) = ui.upgrade() {
                #[cfg(windows)]
                if app.borrow().config.always_animate {
                    always_animate(&ui);
                }
                tick(&ui, &mut app.borrow_mut(), &ui.as_weak(), page.load(Ordering::Relaxed));
            }
        }
    });

    ui.show()?;
    // The screen is known once the window exists
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(100), move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.invoke_apply_size();
        // NOTCH_OPEN=3 opens that page and keeps it open, for screenshots
        if let Some(number) = std::env::var("NOTCH_OPEN").ok().and_then(|p| p.parse::<i32>().ok()) {
            ui.set_pinned(true);
            ui.invoke_show_open();
            ui.set_page(number);
        }
    });
    slint::run_event_loop_until_quit()?;
    Ok(())
}
