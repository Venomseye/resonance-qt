//! Qt-independent application state: library views, queue, settings and
//! lyrics. Everything here is plain Rust so it can be unit tested without Qt.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use resonance_core::library::{self, Album, Track};
use resonance_core::lyrics::{self, Lyrics, LyricsFormat};
use resonance_core::palette::{self, Palette};
use resonance_core::queue::Queue;
use resonance_core::session::{self, Session};
use resonance_core::settings::Settings;
use serde_json::{Value, json};

/// Columns of the Songs list.
pub const COL_TITLE: i32 = 0;
pub const COL_ARTIST: i32 = 1;
pub const COL_ALBUM: i32 = 2;
pub const COL_TIME: i32 = 3;

pub struct Paths {
    pub settings: PathBuf,
    pub library_cache: PathBuf,
    pub session: PathBuf,
    pub playlists: PathBuf,
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
            home.join(fallback)
        })
}

impl Paths {
    /// Same files as the GTK frontend, so both share settings and library.
    pub fn new() -> Self {
        let config = xdg("XDG_CONFIG_HOME", ".config").join("resonance");
        let cache = xdg("XDG_CACHE_HOME", ".cache").join("resonance");
        Self {
            settings: config.join("settings.json"),
            session: config.join("qt-session.json"),
            playlists: config.join("playlists"),
            library_cache: cache.join("library.json"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LyricsState {
    #[default]
    None,
    Loading,
    Ready,
    Missing,
}

pub struct Core {
    pub paths: Paths,
    pub settings: Settings,
    pub library: Vec<Arc<Track>>,
    pub albums: Vec<Album>,
    /// Lower-cased search text per library track (same index as `library`).
    search_keys: Vec<String>,
    /// Songs shown in the list: indices into `library`.
    pub songs: Vec<usize>,
    /// Albums shown in the grid: indices into `albums`.
    pub album_view: Vec<usize>,
    search: String,
    pub sort_col: Option<i32>,
    pub sort_asc: bool,
    pub queue: Queue,
    pub duration_ms: u64,
    pub error_streak: usize,
    pub scanning: bool,
    pub lyrics_base: Option<Lyrics>,
    pub lyrics_final: Option<Lyrics>,
    pub lyrics_source: String,
    pub lyrics_state: LyricsState,
    pub lyrics_token: u64,
    pub info_token: u64,
    pub badge: String,
    pub hires: bool,
}

impl Core {
    pub fn new() -> Self {
        let paths = Paths::new();
        let settings = Settings::load(&paths.settings);
        let mut queue = Queue::new();
        queue.set_shuffle_mode(settings.shuffle_mode);
        queue.set_shuffle(settings.shuffle);
        queue.set_repeat(settings.repeat);
        Self {
            paths,
            settings,
            library: Vec::new(),
            albums: Vec::new(),
            search_keys: Vec::new(),
            songs: Vec::new(),
            album_view: Vec::new(),
            search: String::new(),
            sort_col: None,
            sort_asc: true,
            queue,
            duration_ms: 0,
            error_streak: 0,
            scanning: false,
            lyrics_base: None,
            lyrics_final: None,
            lyrics_source: String::new(),
            lyrics_state: LyricsState::None,
            lyrics_token: 0,
            info_token: 0,
            badge: String::new(),
            hires: false,
        }
    }

    // ---- library -------------------------------------------------------

    pub fn set_library(&mut self, tracks: Vec<Track>) {
        self.library = tracks.into_iter().map(Arc::new).collect();
        self.albums = library::albums(&self.library);
        self.search_keys = self.library.iter().map(|t| t.search_text().to_lowercase()).collect();
        self.refresh_views();
    }

    pub fn set_search(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        if text != self.search {
            self.search = text;
            self.refresh_views();
        }
    }

    /// Rebuild the filtered/sorted song and album views.
    pub fn refresh_views(&mut self) {
        let terms: Vec<&str> = self.search.split_whitespace().collect();
        let matches = |hay: &str| terms.iter().all(|t| hay.contains(t));
        let mut songs: Vec<usize> = (0..self.library.len())
            .filter(|&i| terms.is_empty() || matches(&self.search_keys[i]))
            .collect();
        if let Some(col) = self.sort_col {
            let lib = &self.library;
            let key = |i: usize| -> String {
                let t = &lib[i];
                match col {
                    COL_TITLE => t.title.to_lowercase(),
                    COL_ARTIST => t.artist.to_lowercase(),
                    COL_ALBUM => t.album.to_lowercase(),
                    _ => String::new(),
                }
            };
            if col == COL_TIME {
                songs.sort_by_key(|&i| lib[i].duration_ms);
            } else {
                songs.sort_by_cached_key(|&i| key(i));
            }
            if !self.sort_asc {
                songs.reverse();
            }
        }
        self.songs = songs;
        self.album_view = (0..self.albums.len())
            .filter(|&a| {
                terms.is_empty() || {
                    let al = &self.albums[a];
                    matches(&format!("{} {}", al.title, al.artist).to_lowercase())
                        || al.tracks.iter().any(|&i| matches(&self.search_keys[i]))
                }
            })
            .collect();
    }

    /// Click on a column header: first ascending, then descending, then library order.
    pub fn sort_by(&mut self, col: i32) {
        match self.sort_col {
            Some(c) if c == col && self.sort_asc => self.sort_asc = false,
            Some(c) if c == col => self.sort_col = None,
            _ => {
                self.sort_col = Some(col);
                self.sort_asc = true;
            }
        }
        self.refresh_views();
    }

    pub fn song(&self, row: usize) -> Option<&Arc<Track>> {
        self.songs.get(row).map(|&i| &self.library[i])
    }

    pub fn album_tracks(&self, row: usize) -> Vec<Arc<Track>> {
        self.album_view
            .get(row)
            .map(|&a| self.albums[a].tracks.iter().map(|&i| self.library[i].clone()).collect())
            .unwrap_or_default()
    }

    // ---- resume and playlists -------------------------------------------

    pub fn save_session(&self, position_ms: u64) {
        let session = Session {
            paths: self.queue.iter().map(|t| t.path.clone()).filter(|p| p.to_str().is_some()).collect(),
            position: self.queue.position().unwrap_or(0),
            position_ms,
        };
        if let Err(e) = session::save(&self.paths.session, &session) {
            eprintln!("resonance-qt: cannot save the queue: {e}");
        }
    }

    /// Tracks for saved paths; files that no longer exist are left out.
    pub fn tracks_for(&self, paths: &[PathBuf]) -> Vec<Arc<Track>> {
        let known: HashMap<&Path, &Arc<Track>> = self.library.iter().map(|t| (t.path.as_path(), t)).collect();
        paths
            .iter()
            .filter(|p| p.is_file())
            .map(|p| match known.get(p.as_path()) {
                Some(&t) => t.clone(),
                None => Arc::new(library::read_track(p)),
            })
            .collect()
    }

    // ---- settings ------------------------------------------------------

    pub fn save_settings(&self) {
        if let Err(e) = self.settings.save(&self.paths.settings) {
            eprintln!("resonance-qt: cannot save settings: {e}");
        }
    }

    pub fn lyrics_offset(&self) -> i64 {
        self.queue
            .current()
            .and_then(|t| self.settings.lyrics_offsets.get(&*t.path.to_string_lossy()).copied())
            .unwrap_or(0)
    }

    // ---- lyrics --------------------------------------------------------

    /// Apply the per-track offset and instrumental markers to the base lyrics.
    pub fn apply_lyrics(&mut self) {
        let Some(base) = self.lyrics_base.clone() else {
            self.lyrics_final = None;
            return;
        };
        let offset = self.lyrics_offset();
        let mut l = base;
        if offset != 0 {
            l.shift(offset);
        }
        l.insert_instrumentals(self.queue.current().map(|t| t.duration_ms).filter(|&d| d > 0));
        self.lyrics_final = Some(l);
        self.lyrics_state = LyricsState::Ready;
    }

    pub fn lyrics_description(&self) -> String {
        let Some(l) = &self.lyrics_final else {
            return String::new();
        };
        let mut desc = format!("{} · {}", l.format, self.lyrics_source);
        if l.synced && l.has_word_timing() {
            desc.push_str(" · word-synced");
        } else if !l.synced {
            desc.push_str(" · not synced");
        }
        desc
    }

    pub fn lyrics_json(&self) -> String {
        let Some(l) = &self.lyrics_final else {
            return "{}".into();
        };
        let words = |ws: &[lyrics::Word]| -> Value {
            Value::Array(ws.iter().map(|w| json!([w.start, w.end, w.text])).collect())
        };
        let lines: Vec<Value> = l
            .lines
            .iter()
            .map(|ln| {
                json!({
                    "s": ln.start,
                    "e": ln.end,
                    "t": ln.text,
                    "w": words(&ln.words),
                    "bg": words(&ln.background),
                    "tr": ln.translation,
                    "ro": ln.romanization,
                    "end": ln.alignment == lyrics::Alignment::End,
                    "ins": ln.is_instrumental(),
                })
            })
            .collect();
        json!({ "synced": l.synced, "lines": lines }).to_string()
    }
}

/// Lyrics next to the song or embedded in its tags.
pub fn find_local_lyrics(path: &Path) -> Option<(Lyrics, String)> {
    if let Some((l, file)) = lyrics::load_sidecar(path) {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return Some((l, name));
    }
    let text = library::embedded_lyrics(path)?;
    lyrics::parse(&text, None::<LyricsFormat>)
        .ok()
        .map(|l| (l, "embedded in file".to_string()))
}

/// Raw cover image bytes for a song (embedded art, else a cover file in its folder).
pub fn cover_bytes(path: &Path) -> Option<Vec<u8>> {
    library::cover_art(path).or_else(|| {
        let dir = path.parent()?;
        std::fs::read(library::folder_cover(dir)?).ok()
    })
}

/// `#rrggbb` accent, accent text and glow colors for decoded cover pixels
/// (tightly packed RGB, 3 bytes per pixel).
pub fn colors_for_pixels(rgb: &[u8], width: usize, height: usize) -> (String, String, Vec<String>) {
    let p = if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        Palette::default()
    } else {
        palette::analyze(rgb, 3, width, height, width * 3)
    };
    colors_for_palette(&p)
}

pub fn colors_for_palette(p: &Palette) -> (String, String, Vec<String>) {
    let a = palette::accent_from(p);
    let glow = p
        .colors
        .iter()
        .map(|&c| palette::to_hex(palette::glow_color(c)))
        .collect();
    (palette::to_hex(a.bg), palette::to_hex(a.text), glow)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_with(titles: &[(&str, &str, &str)]) -> Core {
        let mut c = Core::new();
        let tracks = titles
            .iter()
            .map(|(t, a, al)| Track::new(format!("/music/{t}.flac"), t, a, al))
            .collect();
        c.set_library(tracks);
        c
    }

    #[test]
    fn search_filters_songs_and_albums() {
        let mut c = core_with(&[("Alpha", "Ann", "One"), ("Beta", "Bob", "Two")]);
        assert_eq!(c.songs.len(), 2);
        c.set_search("bob");
        assert_eq!(c.songs.len(), 1);
        assert_eq!(c.album_view.len(), 1);
        assert_eq!(c.song(0).unwrap().title, "Beta");
        c.set_search("");
        assert_eq!(c.songs.len(), 2);
    }

    #[test]
    fn sorting_cycles_asc_desc_off() {
        let mut c = core_with(&[("Beta", "Bob", "Two"), ("Alpha", "Ann", "One")]);
        c.sort_by(COL_TITLE);
        assert_eq!(c.song(0).unwrap().title, "Alpha");
        c.sort_by(COL_TITLE);
        assert_eq!(c.song(0).unwrap().title, "Beta");
        c.sort_by(COL_TITLE);
        assert_eq!(c.sort_col, None);
    }

    #[test]
    fn colors_fall_back_for_bad_pixels() {
        let (bg, text, glow) = colors_for_pixels(&[], 0, 0);
        assert!(bg.starts_with('#') && text.starts_with('#'));
        assert!(!glow.is_empty());
    }
}
