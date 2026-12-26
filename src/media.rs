//! What is playing on this computer: MPRIS on Linux, the system media controls on Windows.
use std::sync::Arc;

#[cfg_attr(target_os = "linux", path = "media_linux.rs")]
#[cfg_attr(windows, path = "media_windows.rs")]
mod system;
pub use system::Player;

#[derive(Clone, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub app: String,
    pub playing: bool,
    /// Seconds; 0 when the player does not say
    pub position: f32,
    pub length: f32,
    pub can_previous: bool,
    pub can_next: bool,
    pub can_seek: bool,
    pub art: Art,
}

#[derive(Clone, Default, PartialEq)]
pub enum Art {
    #[default]
    None,
    #[cfg_attr(windows, allow(dead_code))]
    Url(String),
    #[cfg_attr(not(windows), allow(dead_code))]
    Bytes(Arc<Vec<u8>>),
}

pub enum Command {
    PlayPause,
    Previous,
    Next,
    /// Seconds
    Seek(f32),
}
