//! Persistent user settings (JSON in the XDG config dir).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::queue::RepeatMode;
use crate::shuffle::ShuffleMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub music_dirs: Vec<PathBuf>,
    /// Perceptual volume 0.0 ..= 1.0.
    pub volume: f64,
    pub muted: bool,
    pub shuffle: bool,
    pub shuffle_mode: ShuffleMode,
    pub repeat: RepeatMode,
    pub theme: Theme,
    pub gapless: bool,
    /// Apply ReplayGain tags so songs play at a similar loudness.
    pub replaygain: bool,
    pub show_translation: bool,
    pub show_romanization: bool,
    /// Per-track lyric timing correction, keyed by audio path (ms, + = later).
    pub lyrics_offsets: HashMap<String, i64>,
    pub enabled_plugins: Vec<String>,
    pub window_width: i32,
    pub window_height: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            music_dirs: Vec::new(),
            volume: 0.8,
            muted: false,
            shuffle: false,
            shuffle_mode: ShuffleMode::Balanced,
            repeat: RepeatMode::Off,
            theme: Theme::System,
            gapless: true,
            replaygain: false,
            show_translation: true,
            show_romanization: false,
            lyrics_offsets: HashMap::new(),
            enabled_plugins: Vec::new(),
            window_width: 1100,
            window_height: 720,
        }
    }
}

impl Settings {
    /// Load settings; a missing or corrupt file yields defaults.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cfg/settings.json");
        assert_eq!(Settings::load(&p), Settings::default());
        let mut s = Settings {
            volume: 0.3,
            repeat: RepeatMode::One,
            ..Default::default()
        };
        s.lyrics_offsets.insert("/a.mp3".into(), -250);
        s.save(&p).unwrap();
        assert_eq!(Settings::load(&p), s);
        // Partial / older files fill missing fields with defaults.
        std::fs::write(&p, r#"{"volume":0.5}"#).unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.volume, 0.5);
        assert!(s.gapless);
        std::fs::write(&p, "garbage").unwrap();
        assert_eq!(Settings::load(&p), Settings::default());
    }
}
