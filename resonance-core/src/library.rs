//! Music library: track model, folder scanning, tags, cover art, cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lofty::config::ParseOptions;
use lofty::picture::PictureType;
use lofty::prelude::*;
use lofty::probe::Probe;
use serde::{Deserialize, Serialize};

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "m4b", "mp4", "aac", "wav", "wv", "ape", "aiff", "aif", "mpc", "spx",
    "mka", "webm",
];

const COVER_NAMES: &[&str] = &["cover", "folder", "front", "album", "albumart", "albumartsmall"];
const COVER_EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub year: Option<u16>,
    #[serde(default)]
    pub track_no: Option<u32>,
    #[serde(default)]
    pub disc_no: Option<u32>,
    pub duration_ms: u64,
    #[serde(default)]
    pub mtime: u64,
}

impl Track {
    /// Minimal track for tests and files without tags.
    pub fn new(path: impl Into<PathBuf>, title: &str, artist: &str, album: &str) -> Self {
        Self {
            path: path.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            album_artist: artist.into(),
            genre: String::new(),
            year: None,
            track_no: None,
            disc_no: None,
            duration_ms: 0,
            mtime: 0,
        }
    }

    /// Artist used for grouping (album artist preferred).
    pub fn group_artist(&self) -> &str {
        if self.album_artist.is_empty() {
            &self.artist
        } else {
            &self.album_artist
        }
    }

    /// Stable key identifying the album this track belongs to.
    pub fn album_key(&self) -> String {
        format!(
            "{}\u{1f}{}",
            self.group_artist().to_lowercase(),
            self.album.to_lowercase()
        )
    }

    /// Lowercased text for search matching.
    pub fn search_text(&self) -> String {
        format!("{} {} {} {}", self.title, self.artist, self.album, self.album_artist).to_lowercase()
    }

    pub fn uri(&self) -> String {
        path_to_uri(&self.path)
    }
}

/// `file://` URI with percent-encoding of reserved bytes.
///
/// On Windows, `C:\Music\a.mp3` becomes `file:///C:/Music/a.mp3`.
pub fn path_to_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    let windows = cfg!(windows);
    if windows {
        out.push('/');
    }
    for &b in path.as_os_str().as_encoded_bytes() {
        let b = if windows && b == b'\\' { b'/' } else { b };
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) || (windows && b == b':') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

fn mtime_of(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn clean(s: Option<std::borrow::Cow<'_, str>>) -> String {
    s.map(|s| s.trim().trim_matches('\0').to_string()).unwrap_or_default()
}

/// Read tags + duration. Never fails: untagged files fall back to the file name.
pub fn read_track(path: &Path) -> Track {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut t = Track::new(path, &stem, "", "");
    t.album_artist.clear();
    t.mtime = mtime_of(path);

    let opts = ParseOptions::new().read_cover_art(false);
    let file = Probe::open(path)
        .ok()
        .and_then(|p| p.options(opts).guess_file_type().ok())
        .and_then(|p| p.read().ok());
    if let Some(file) = file {
        t.duration_ms = file.properties().duration().as_millis() as u64;
        if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
            let title = clean(tag.title());
            if !title.is_empty() {
                t.title = title;
            }
            t.artist = clean(tag.artist());
            t.album = clean(tag.album());
            t.genre = clean(tag.genre());
            t.album_artist = tag
                .get_string(ItemKey::AlbumArtist)
                .unwrap_or_default()
                .trim()
                .to_string();
            t.track_no = tag.track();
            t.disc_no = tag.disk();
            t.year = tag.date().map(|d| d.year).filter(|y| *y > 0).or_else(|| {
                tag.get_string(ItemKey::Year)
                    .and_then(|y| y.get(..4))
                    .and_then(|y| y.parse().ok())
            });
        }
    }
    if t.artist.is_empty() {
        t.artist = "Unknown Artist".into();
    }
    if t.album.is_empty() {
        t.album = "Unknown Album".into();
    }
    t
}

/// Lyrics stored inside the audio file's tags (USLT, LYRICS, ©lyr …).
pub fn embedded_lyrics(path: &Path) -> Option<String> {
    let opts = ParseOptions::new().read_cover_art(false).read_properties(false);
    let file = Probe::open(path)
        .ok()?
        .options(opts)
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    for tag in file.tags() {
        for key in [ItemKey::Lyrics, ItemKey::UnsyncLyrics] {
            if let Some(s) = tag.get_string(key)
                && !s.trim().is_empty()
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

/// Embedded front cover, else first embedded picture, else a cover image
/// in the track's folder.
pub fn cover_art(path: &Path) -> Option<Vec<u8>> {
    if let Some(data) = embedded_cover(path) {
        return Some(data);
    }
    folder_cover(path.parent()?).and_then(|p| std::fs::read(p).ok())
}

fn embedded_cover(path: &Path) -> Option<Vec<u8>> {
    let opts = ParseOptions::new().read_properties(false);
    let file = Probe::open(path)
        .ok()?
        .options(opts)
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let pics: Vec<_> = file.tags().iter().flat_map(|t| t.pictures().iter()).collect();
    pics.iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or(pics.first())
        .map(|p| p.data().to_vec())
}

pub fn folder_cover(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut best: Option<(usize, PathBuf)> = None;
    for e in entries.flatten() {
        let p = e.path();
        let (Some(stem), Some(ext)) = (
            p.file_stem().and_then(|s| s.to_str()),
            p.extension().and_then(|s| s.to_str()),
        ) else {
            continue;
        };
        if !COVER_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
            continue;
        }
        let stem = stem.to_ascii_lowercase();
        let rank = COVER_NAMES
            .iter()
            .position(|n| stem == *n || stem.starts_with(&format!("{n}_")));
        if let Some(rank) = rank
            && best.as_ref().is_none_or(|(r, _)| rank < *r)
        {
            best = Some((rank, p));
        }
    }
    best.map(|(_, p)| p)
}

/// Scan folders recursively. Tracks whose mtime matches the cache are reused.
/// `progress` is called with the number of files processed so far.
pub fn scan(dirs: &[PathBuf], cache: &[Track], mut progress: impl FnMut(usize)) -> Vec<Track> {
    let cached: HashMap<&Path, &Track> = cache.iter().map(|t| (t.path.as_path(), t)).collect();
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        for entry in walkdir::WalkDir::new(dir).follow_links(true).into_iter().flatten() {
            let path = entry.path();
            if !entry.file_type().is_file() || !is_audio_file(path) {
                continue;
            }
            if !seen.insert(path.to_path_buf()) {
                continue;
            }
            let mtime = mtime_of(path);
            let track = match cached.get(path) {
                Some(t) if t.mtime == mtime && mtime != 0 => (*t).clone(),
                _ => read_track(path),
            };
            out.push(track);
            progress(out.len());
        }
    }
    sort_tracks(&mut out);
    out
}

/// Library order: album artist, album, disc, track number, title.
pub fn sort_tracks(tracks: &mut [Track]) {
    tracks.sort_by(|a, b| {
        a.group_artist()
            .to_lowercase()
            .cmp(&b.group_artist().to_lowercase())
            .then_with(|| a.album.to_lowercase().cmp(&b.album.to_lowercase()))
            .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
            .then_with(|| a.track_no.unwrap_or(u32::MAX).cmp(&b.track_no.unwrap_or(u32::MAX)))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

pub fn load_cache(path: &Path) -> Vec<Track> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save_cache(path: &Path, tracks: &[Track]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(tracks)?)?;
    std::fs::rename(tmp, path)
}

/// An album aggregated from tracks.
#[derive(Debug, Clone)]
pub struct Album {
    pub key: String,
    pub title: String,
    pub artist: String,
    pub year: Option<u16>,
    /// Indices into the library track list, in track order.
    pub tracks: Vec<usize>,
}

/// Group a (sorted) library into albums.
pub fn albums<T: std::borrow::Borrow<Track>>(tracks: &[T]) -> Vec<Album> {
    let mut map: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Album> = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let t: &Track = t.borrow();
        let key = t.album_key();
        let idx = *map.entry(key.clone()).or_insert_with(|| {
            out.push(Album {
                key,
                title: t.album.clone(),
                artist: t.group_artist().to_string(),
                year: t.year,
                tracks: Vec::new(),
            });
            out.len() - 1
        });
        out[idx].tracks.push(i);
        if out[idx].year.is_none() {
            out[idx].year = t.year;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn uri_encoding() {
        assert_eq!(path_to_uri(Path::new("/a b/c#d.mp3")), "file:///a%20b/c%23d.mp3");
        assert_eq!(path_to_uri(Path::new("/é")), "file:///%C3%A9");
    }
    #[cfg(windows)]
    #[test]
    fn uri_encoding_windows() {
        assert_eq!(
            path_to_uri(Path::new(r"C:\My Music\a#b.mp3")),
            "file:///C:/My%20Music/a%23b.mp3"
        );
    }

    #[test]
    fn extension_filter() {
        assert!(is_audio_file(Path::new("x.FLAC")));
        assert!(!is_audio_file(Path::new("x.lrc")));
    }

    #[test]
    fn folder_cover_priority() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("Folder.jpg"), b"1").unwrap();
        std::fs::write(d.path().join("cover.png"), b"2").unwrap();
        std::fs::write(d.path().join("notes.jpg"), b"3").unwrap();
        assert!(folder_cover(d.path()).unwrap().ends_with("cover.png"));
    }

    #[test]
    fn untagged_files_use_filename_and_scan_reuses_cache() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("My Song.mp3"), b"not really audio").unwrap();
        std::fs::write(d.path().join("readme.txt"), b"x").unwrap();
        let tracks = scan(&[d.path().to_path_buf()], &[], |_| {});
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "My Song");
        assert_eq!(tracks[0].artist, "Unknown Artist");

        let mut cached = tracks.clone();
        cached[0].title = "From Cache".into();
        let again = scan(&[d.path().to_path_buf()], &cached, |_| {});
        assert_eq!(again[0].title, "From Cache");
    }

    #[test]
    fn album_grouping() {
        let mut t = vec![
            Track::new("/1", "a", "X", "A1"),
            Track::new("/2", "b", "X", "A1"),
            Track::new("/3", "c", "Y", "A1"),
        ];
        sort_tracks(&mut t);
        let a = albums(&t);
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].tracks.len(), 2);
    }
}
