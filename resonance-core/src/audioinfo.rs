//! Technical details about an audio file (format, codec, bitrate, …) for the
//! "audio info" panel and the format badge in the player bar.

use std::io::BufReader;
use std::path::{Path, PathBuf};

use lofty::config::ParseOptions;
use lofty::file::FileType;
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::prelude::*;
use lofty::probe::Probe;

/// Above this sample rate, or deeper than 16-bit, lossless counts as Hi-Res.
const HIRES_SAMPLE_RATE: u32 = 48_000;
const HIRES_BIT_DEPTH: u8 = 16;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioInfo {
    pub path: PathBuf,
    pub file_name: String,
    /// Short label, e.g. "FLAC", "MP3", "ALAC", "AAC".
    pub format: String,
    /// Longer description, e.g. "Free Lossless Audio Codec (FLAC)".
    pub codec: String,
    pub container: String,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    /// `None` when it can't be determined.
    pub lossless: Option<bool>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: Option<u32>,
    pub has_cover: bool,
}

impl AudioInfo {
    /// Hi-Res = lossless with a sample rate above 48 kHz or more than 16 bits.
    pub fn is_hires(&self) -> bool {
        self.lossless == Some(true)
            && (self.sample_rate.is_some_and(|r| r > HIRES_SAMPLE_RATE)
                || self.bit_depth.is_some_and(|b| b > HIRES_BIT_DEPTH))
    }

    /// Compact badge text for the player bar, e.g. "FLAC · 24-bit/96 kHz" or
    /// "MP3 · 320 kbps". Empty when nothing is known.
    pub fn badge(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.format.is_empty() {
            parts.push(self.format.clone());
        }
        if self.is_hires() {
            parts.push("Hi-Res".into());
        }
        match (self.lossless, self.bit_depth, self.sample_rate) {
            (Some(true), depth, rate) => {
                let rate = rate.map(format_khz);
                match (depth, rate) {
                    (Some(d), Some(r)) => parts.push(format!("{d}-bit/{r}")),
                    (None, Some(r)) => parts.push(r),
                    (Some(d), None) => parts.push(format!("{d}-bit")),
                    (None, None) => {}
                }
            }
            _ => {
                if let Some(b) = self.bitrate_kbps {
                    parts.push(format!("{b} kbps"));
                } else if let Some(r) = self.sample_rate {
                    parts.push(format_khz(r));
                }
            }
        }
        parts.join(" · ")
    }
}

/// 44100 → "44.1 kHz", 48000 → "48 kHz", 96000 → "96 kHz".
pub fn format_khz(hz: u32) -> String {
    let k = hz as f64 / 1000.0;
    if (k - k.round()).abs() < 0.05 {
        format!("{} kHz", k.round() as u32)
    } else {
        format!("{k:.1} kHz")
    }
}

/// 1_234_567 → "1.2 MB".
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

fn describe(file_type: FileType) -> (&'static str, &'static str, &'static str, Option<bool>) {
    // (format label, codec description, container, lossless)
    match file_type {
        FileType::Flac => ("FLAC", "Free Lossless Audio Codec (FLAC)", "FLAC", Some(true)),
        FileType::Mpeg => ("MP3", "MPEG Audio Layer III", "MPEG audio", Some(false)),
        FileType::Opus => ("Opus", "Opus", "Ogg", Some(false)),
        FileType::Vorbis => ("Vorbis", "Ogg Vorbis", "Ogg", Some(false)),
        FileType::Speex => ("Speex", "Speex", "Ogg", Some(false)),
        FileType::Wav => ("WAV", "PCM (uncompressed)", "WAVE", Some(true)),
        FileType::Aiff => ("AIFF", "PCM (uncompressed)", "AIFF", Some(true)),
        FileType::Ape => ("APE", "Monkey's Audio", "APE", Some(true)),
        FileType::WavPack => ("WavPack", "WavPack", "WavPack", None),
        FileType::Mpc => ("MPC", "Musepack", "Musepack", Some(false)),
        FileType::Aac => ("AAC", "Advanced Audio Coding (AAC)", "ADTS", Some(false)),
        FileType::Dsf => ("DSF", "DSD", "DSF", Some(true)),
        FileType::Dff => ("DFF", "DSD", "DFF", Some(true)),
        FileType::Mp4 => ("M4A", "MPEG-4 audio", "MP4", None),
        _ => ("", "", "", None),
    }
}

/// Read technical info and basic tags. Never fails: unreadable files return
/// whatever could be learned (at least the file name and size).
pub fn read(path: &Path) -> AudioInfo {
    let mut info = AudioInfo {
        path: path.to_path_buf(),
        file_name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size_bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };
    let Some(file) = Probe::open(path)
        .ok()
        .and_then(|p| p.options(ParseOptions::new()).guess_file_type().ok())
        .and_then(|p| p.read().ok())
    else {
        return info;
    };
    let (format, codec, container, lossless) = describe(file.file_type());
    info.format = format.into();
    info.codec = codec.into();
    info.container = container.into();
    info.lossless = lossless;

    let p = file.properties();
    info.duration_ms = p.duration().as_millis() as u64;
    info.bitrate_kbps = p.audio_bitrate().or(p.overall_bitrate()).filter(|&b| b > 0);
    info.sample_rate = p.sample_rate().filter(|&r| r > 0);
    info.bit_depth = p.bit_depth().filter(|&b| b > 0);
    info.channels = p.channels().filter(|&c| c > 0);

    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        info.title = tag.title().map(|s| s.trim().to_string()).unwrap_or_default();
        info.artist = tag.artist().map(|s| s.trim().to_string()).unwrap_or_default();
        info.album = tag.album().map(|s| s.trim().to_string()).unwrap_or_default();
        info.year = tag.date().map(|d| d.year as u32).filter(|&y| y > 0);
    }
    info.has_cover = file.tags().iter().any(|t| !t.pictures().is_empty());

    if file.file_type() == FileType::Mp4
        && let Ok(f) = std::fs::File::open(path)
        && let Ok(mp4) = Mp4File::read_from(&mut BufReader::new(f), ParseOptions::new())
    {
        let (fmt, codec, lossless) = match mp4.properties().codec() {
            Some(Mp4Codec::ALAC) => ("ALAC", "Apple Lossless Audio Codec (ALAC)", Some(true)),
            Some(Mp4Codec::AAC) => ("AAC", "Advanced Audio Coding (AAC)", Some(false)),
            Some(Mp4Codec::MP3) => ("MP3", "MPEG Audio Layer III", Some(false)),
            Some(Mp4Codec::FLAC) => ("FLAC", "Free Lossless Audio Codec (FLAC)", Some(true)),
            _ => ("M4A", "MPEG-4 audio", None),
        };
        info.format = fmt.into();
        info.codec = codec.into();
        info.lossless = lossless;
    }
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal PCM WAV: 16-bit stereo 44.1 kHz, `frames` of silence.
    fn write_wav(path: &Path, rate: u32, bits: u16, channels: u16, frames: u32) {
        let block = channels * bits / 8;
        let data_len = frames * block as u32;
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * block as u32).to_le_bytes());
        b.extend_from_slice(&block.to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        b.resize(b.len() + data_len as usize, 0);
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn reads_wav_properties() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("tone.wav");
        write_wav(&p, 44_100, 16, 2, 44_100);
        let i = read(&p);
        assert_eq!(i.file_name, "tone.wav");
        assert_eq!(i.format, "WAV");
        assert_eq!(i.sample_rate, Some(44_100));
        assert_eq!(i.bit_depth, Some(16));
        assert_eq!(i.channels, Some(2));
        assert_eq!(i.lossless, Some(true));
        assert!((i.duration_ms as i64 - 1000).abs() < 20, "{}", i.duration_ms);
        assert!(i.size_bytes > 100_000);
        assert!(!i.is_hires());
        assert_eq!(i.badge(), "WAV · 16-bit/44.1 kHz");
    }

    #[test]
    fn hires_badge() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("hi.wav");
        write_wav(&p, 96_000, 24, 2, 9_600);
        let i = read(&p);
        assert!(i.is_hires());
        assert_eq!(i.badge(), "WAV · Hi-Res · 24-bit/96 kHz");
    }

    #[test]
    fn lossy_badge_uses_bitrate() {
        let i = AudioInfo {
            format: "MP3".into(),
            lossless: Some(false),
            bitrate_kbps: Some(320),
            sample_rate: Some(44_100),
            ..Default::default()
        };
        assert_eq!(i.badge(), "MP3 · 320 kbps");
        assert!(!i.is_hires());
    }

    #[test]
    fn unreadable_file_gives_partial_info() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("broken.flac");
        std::fs::write(&p, b"not audio at all").unwrap();
        let i = read(&p);
        assert_eq!(i.file_name, "broken.flac");
        assert_eq!(i.size_bytes, 16);
        assert_eq!(i.format, "");
        assert_eq!(i.badge(), "");
        assert_eq!(read(&d.path().join("missing.mp3")).size_bytes, 0);
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(format_khz(44_100), "44.1 kHz");
        assert_eq!(format_khz(48_000), "48 kHz");
        assert_eq!(format_khz(192_000), "192 kHz");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1_234_567), "1.2 MB");
        assert_eq!(format_size(40_248_474), "40.2 MB");
    }
}
