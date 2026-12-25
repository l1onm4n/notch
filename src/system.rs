//! System load, batteries and recent downloads, read only while their page is open.
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use sysinfo::{Components, Disks, Networks, System};

pub fn bytes(value: f64) -> String {
    let mut value = value;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if unit == "B" || value >= 100.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}").replace('.', ",")
    }
}

pub struct Meter {
    pub name: &'static str,
    pub value: String,
    /// 0..1, or -1 without a bar
    pub share: f32,
}

pub struct Sampler {
    system: System,
    networks: Networks,
    components: Components,
    last: Instant,
}

impl Sampler {
    /// None on a system sysinfo does not support
    pub fn new() -> Option<Self> {
        Some(Self {
            system: System::new().ok()?,
            networks: Networks::new_with_refreshed_list().ok()?,
            components: Components::new_with_refreshed_list().ok()?,
            last: Instant::now(),
        })
    }

    pub fn meters(&mut self) -> Vec<Meter> {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.networks.refresh(true);
        self.components.refresh(false);
        let passed = self.last.elapsed().as_secs_f64().max(0.1);
        self.last = Instant::now();

        let (mut down, mut up) = (0, 0);
        for (name, data) in &self.networks {
            if name != "lo" {
                down += data.received();
                up += data.transmitted();
            }
        }
        let cpu = self.system.global_cpu_usage();
        let (used, total) = (self.system.used_memory(), self.system.total_memory().max(1));
        let hottest = self.components.iter().filter_map(|c| c.temperature()).filter(|t| t.is_finite()).reduce(f32::max);
        let disks = Disks::new_with_refreshed_list().ok();
        let home = dirs::home_dir().unwrap_or_default();
        let disk = disks
            .iter()
            .flat_map(|d| d.iter())
            .filter(|d| home.starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
            .map(|d| (d.total_space() - d.available_space(), d.total_space().max(1)));
        let meter = |name, value, share| Meter { name, value, share };
        let of = |a: u64, b: u64| format!("{} / {}", bytes(a as f64), bytes(b as f64));
        vec![
            meter("Prozessor", format!("{cpu:.0} %"), cpu / 100.0),
            meter("Download", format!("{}/s", bytes(down as f64 / passed)), -1.0),
            meter("Arbeitsspeicher", of(used, total), used as f32 / total as f32),
            meter("Upload", format!("{}/s", bytes(up as f64 / passed)), -1.0),
            meter("Temperatur", hottest.map_or("–".into(), |t| format!("{t:.0} °C")), hottest.map_or(-1.0, |t| t / 100.0)),
            meter("Festplatte", disk.map_or("–".into(), |d| of(d.0, d.1)), disk.map_or(-1.0, |d| d.0 as f32 / d.1 as f32)),
        ]
    }
}

pub struct Battery {
    pub name: String,
    pub note: &'static str,
    pub percent: i32,
}

/// The computer's battery and those of devices that report one (mice, headphones, ...).
#[cfg(target_os = "linux")]
pub fn batteries() -> Vec<Battery> {
    let read = |dir: &Path, file: &str| std::fs::read_to_string(dir.join(file)).unwrap_or_default().trim().to_string();
    let mut list: Vec<(bool, Battery)> = std::fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let dir = entry.path();
            if read(&dir, "type") != "Battery" {
                return None;
            }
            let percent = read(&dir, "capacity").parse().ok()?;
            let device = read(&dir, "scope") == "Device";
            let name = if device { read(&dir, "model_name") } else { "Dieser Rechner".into() };
            let note = match read(&dir, "status").as_str() {
                "Charging" => "Lädt",
                "Full" => "Voll",
                _ if device => "Verbunden",
                "Discharging" => "Akku",
                _ => "Am Netz",
            };
            Some((device, Battery { name, note, percent }))
        })
        .collect();
    list.sort_by_key(|b| b.0);
    list.into_iter().map(|b| b.1).take(3).collect()
}

#[cfg(windows)]
pub fn batteries() -> Vec<Battery> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // Flag 128: no battery; 255 percent: unknown
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() || status.BatteryFlag & 128 != 0 || status.BatteryLifePercent > 100 {
        return Vec::new();
    }
    let note = if status.BatteryFlag & 8 != 0 { "Lädt" } else if status.ACLineStatus == 1 { "Am Netz" } else { "Akku" };
    vec![Battery { name: "Dieser Rechner".into(), note, percent: i32::from(status.BatteryLifePercent) }]
}

pub struct Download {
    pub name: String,
    pub note: String,
    pub path: PathBuf,
}

pub fn download_dir() -> PathBuf {
    dirs::download_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Downloads"))
}

/// The final name of a file a browser is still writing, e.g. "a.4f3b2c1d.pdf.part" -> "a.pdf"
fn loading_name(name: &str) -> Option<String> {
    let (rest, ending) = name.rsplit_once('.')?;
    if !["part", "crdownload", "download", "partial"].contains(&ending) {
        return None;
    }
    let mut parts: Vec<&str> = rest.split('.').collect();
    if parts.len() > 2 && parts[parts.len() - 2].len() == 8 {
        parts.remove(parts.len() - 2);
    }
    Some(parts.join("."))
}

fn age(modified: SystemTime) -> String {
    let minutes = modified.elapsed().map_or(0, |d| d.as_secs() / 60);
    match minutes {
        0 => "gerade eben".into(),
        1..60 => format!("vor {minutes} Min."),
        60..1440 => format!("vor {} Std.", minutes / 60),
        _ => chrono::DateTime::<chrono::Local>::from(modified).format("%d.%m.%Y").to_string(),
    }
}

pub fn downloads(folder: &Path) -> Vec<Download> {
    let mut files: Vec<(SystemTime, u64, String, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            (meta.is_file() && !name.starts_with('.')).then(|| (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len(), name, entry.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let loading: Vec<String> = files.iter().filter_map(|f| loading_name(&f.2)).collect();
    files
        .into_iter()
        // Browsers leave an empty placeholder next to the file they are loading
        .filter(|f| f.1 > 0 && !(loading.contains(&f.2)))
        .take(3)
        .map(|(modified, size, name, path)| match loading_name(&name) {
            Some(name) => Download { name, note: format!("Wird geladen …  ·  {}", bytes(size as f64)), path: folder.to_path_buf() },
            None => Download { name, note: format!("{}  ·  {}", bytes(size as f64), age(modified)), path },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_loading_files() {
        assert_eq!(bytes(900.0), "900 B");
        assert_eq!(bytes(1536.0), "1,5 KB");
        assert_eq!(loading_name("a.4f3b2c1d.pdf.part").as_deref(), Some("a.pdf"));
        assert_eq!(loading_name("film.mkv.crdownload").as_deref(), Some("film.mkv"));
        assert_eq!(loading_name("notes.txt"), None);
    }

    #[test]
    fn newest_downloads_without_placeholders() {
        let dir = std::env::temp_dir().join(format!("notch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, content) in [("done.txt", "x"), ("big.zip", ""), ("big.zip.part", "half"), (".hidden", "x")] {
            std::fs::write(dir.join(name), content).unwrap();
        }
        let mut names: Vec<String> = downloads(&dir).into_iter().map(|d| d.name).collect();
        names.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["big.zip", "done.txt"]);
    }
}
