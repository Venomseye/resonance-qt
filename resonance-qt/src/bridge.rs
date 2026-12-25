//! The `Backend` QObject: the single object the Qt widgets talk to. It owns
//! the GStreamer player and all application state, exposes plain getters for
//! the list models, and emits signals when something changes.
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QList, QString, QStringList};
use resonance_audio::player::{PlayState, Player, PlayerEvent};
use resonance_core::audioinfo;
use resonance_core::library::{self, Track};
use resonance_core::lyrics::{self, format_time};
use resonance_core::{playlists, session};
use resonance_core::queue::RepeatMode;
use resonance_core::shuffle::ShuffleMode;
use serde_json::json;

use crate::state::{self as app, Core, LyricsState};

/// "Previous" restarts the song when it has played longer than this.
const RESTART_THRESHOLD_MS: u64 = 3000;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    extern "RustQt" {
        #[qobject]
        type Backend = super::BackendRust;

        // ---- lifecycle ----
        #[qinvokable]
        fn start(self: Pin<&mut Backend>) -> QString;
        #[qinvokable]
        fn shutdown(self: Pin<&mut Backend>);
        #[qinvokable]
        fn open_paths(self: Pin<&mut Backend>, paths: &QStringList);
        #[qinvokable]
        fn window_size(self: &Backend) -> QList_i32;
        #[qinvokable]
        fn save_window_size(self: Pin<&mut Backend>, width: i32, height: i32);

        // ---- library ----
        #[qinvokable]
        fn songs_count(self: &Backend) -> i32;
        #[qinvokable]
        fn song_title(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn song_artist(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn song_album(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn song_path(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn song_duration(self: &Backend, row: i32) -> i64;
        #[qinvokable]
        fn library_size(self: &Backend) -> i32;
        #[qinvokable]
        fn set_search(self: Pin<&mut Backend>, text: &QString);
        #[qinvokable]
        fn sort_by(self: Pin<&mut Backend>, column: i32);
        /// -1 when the list is in library order.
        #[qinvokable]
        fn sort_column(self: &Backend) -> i32;
        #[qinvokable]
        fn sort_ascending(self: &Backend) -> bool;
        #[qinvokable]
        fn play_song(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn play_song_next(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn queue_song(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn play_song_after(self: Pin<&mut Backend>, row: i32);

        #[qinvokable]
        fn albums_count(self: &Backend) -> i32;
        #[qinvokable]
        fn album_title(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn album_artist(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn album_track_count(self: &Backend, row: i32) -> i32;
        /// Path of a song whose cover represents the album.
        #[qinvokable]
        fn album_cover_path(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn play_album(self: Pin<&mut Backend>, row: i32, shuffled: bool);
        #[qinvokable]
        fn queue_album(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn play_album_next(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn play_album_after(self: Pin<&mut Backend>, row: i32);

        #[qinvokable]
        fn music_folders(self: &Backend) -> QStringList;
        #[qinvokable]
        fn add_music_folder(self: Pin<&mut Backend>, path: &QString);
        #[qinvokable]
        fn remove_music_folder(self: Pin<&mut Backend>, path: &QString);
        #[qinvokable]
        fn rescan(self: Pin<&mut Backend>);

        // ---- queue ----
        #[qinvokable]
        fn queue_count(self: &Backend) -> i32;
        #[qinvokable]
        fn queue_title(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn queue_artist(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn queue_path(self: &Backend, row: i32) -> QString;
        #[qinvokable]
        fn queue_duration(self: &Backend, row: i32) -> i64;
        /// Row of the current song, or -1.
        #[qinvokable]
        fn queue_position(self: &Backend) -> i32;
        #[qinvokable]
        fn queue_jump(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn queue_remove(self: Pin<&mut Backend>, row: i32);
        #[qinvokable]
        fn queue_move(self: Pin<&mut Backend>, from: i32, to: i32);
        #[qinvokable]
        fn queue_clear(self: Pin<&mut Backend>);

        // ---- playlists ----
        #[qinvokable]
        fn playlist_names(self: &Backend) -> QStringList;
        #[qinvokable]
        fn album_paths(self: &Backend, row: i32) -> QStringList;
        #[qinvokable]
        fn queue_paths(self: Pin<&mut Backend>, paths: &QStringList, how: i32);
        #[qinvokable]
        fn add_paths_to_playlist(self: Pin<&mut Backend>, name: &QString, paths: &QStringList);
        #[qinvokable]
        fn save_queue_as_playlist(self: Pin<&mut Backend>, name: &QString);
        #[qinvokable]
        fn add_to_playlist(self: Pin<&mut Backend>, name: &QString, path: &QString);
        #[qinvokable]
        fn play_playlist(self: Pin<&mut Backend>, name: &QString);
        #[qinvokable]
        fn queue_playlist(self: Pin<&mut Backend>, name: &QString);
        #[qinvokable]
        fn delete_playlist(self: Pin<&mut Backend>, name: &QString);
        #[qinvokable]
        fn playlist_paths(self: &Backend, name: &QString) -> QStringList;
        #[qinvokable]
        fn playlist_labels(self: &Backend, name: &QString) -> QStringList;
        #[qinvokable]
        fn playlist_write(self: Pin<&mut Backend>, name: &QString, paths: &QStringList) -> bool;
        #[qinvokable]
        fn rename_playlist(self: Pin<&mut Backend>, from: &QString, to: &QString) -> bool;

        #[qinvokable]
        fn set_replaygain(self: Pin<&mut Backend>, on: bool);
        #[qinvokable]
        fn replaygain(self: &Backend) -> bool;

        // ---- transport ----
        #[qinvokable]
        fn toggle_play(self: Pin<&mut Backend>);
        #[qinvokable]
        fn next(self: Pin<&mut Backend>);
        #[qinvokable]
        fn previous(self: Pin<&mut Backend>);
        #[qinvokable]
        fn seek(self: Pin<&mut Backend>, ms: i64);
        #[qinvokable]
        fn seek_relative(self: Pin<&mut Backend>, delta_ms: i64);
        #[qinvokable]
        fn set_volume(self: Pin<&mut Backend>, volume: f64);
        #[qinvokable]
        fn toggle_mute(self: Pin<&mut Backend>);
        #[qinvokable]
        fn toggle_shuffle(self: Pin<&mut Backend>);
        #[qinvokable]
        fn set_shuffle_balanced(self: Pin<&mut Backend>, balanced: bool);
        #[qinvokable]
        fn cycle_repeat(self: Pin<&mut Backend>);
        #[qinvokable]
        fn set_gapless(self: Pin<&mut Backend>, on: bool);

        #[qinvokable]
        fn is_playing(self: &Backend) -> bool;
        #[qinvokable]
        fn has_track(self: &Backend) -> bool;
        #[qinvokable]
        fn position_ms(self: &Backend) -> i64;
        #[qinvokable]
        fn duration_ms(self: &Backend) -> i64;
        #[qinvokable]
        fn volume(self: &Backend) -> f64;
        #[qinvokable]
        fn muted(self: &Backend) -> bool;
        #[qinvokable]
        fn shuffle(self: &Backend) -> bool;
        #[qinvokable]
        fn shuffle_balanced(self: &Backend) -> bool;
        /// 0 = off, 1 = all, 2 = one.
        #[qinvokable]
        fn repeat_mode(self: &Backend) -> i32;
        #[qinvokable]
        fn gapless(self: &Backend) -> bool;

        // ---- now playing ----
        #[qinvokable]
        fn now_title(self: &Backend) -> QString;
        #[qinvokable]
        fn now_artist(self: &Backend) -> QString;
        #[qinvokable]
        fn now_album(self: &Backend) -> QString;
        #[qinvokable]
        fn now_path(self: &Backend) -> QString;
        #[qinvokable]
        fn now_badge(self: &Backend) -> QString;
        #[qinvokable]
        fn now_is_hires(self: &Backend) -> bool;
        /// JSON object with file and codec details for the info dialog.
        #[qinvokable]
        fn audio_info_json(self: &Backend) -> QString;
        #[qinvokable]
        fn format_time(self: &Backend, ms: i64) -> QString;

        // ---- lyrics ----
        /// "none", "loading", "ready" or "missing".
        #[qinvokable]
        fn lyrics_state(self: &Backend) -> QString;
        #[qinvokable]
        fn lyrics_json(self: &Backend) -> QString;
        #[qinvokable]
        fn lyrics_description(self: &Backend) -> QString;
        #[qinvokable]
        fn lyrics_active_lines(self: &Backend, pos_ms: i64) -> QList_i32;
        #[qinvokable]
        fn lyrics_offset_ms(self: &Backend) -> i64;
        #[qinvokable]
        fn lyrics_synced(self: &Backend) -> bool;
        /// Shift timing by `delta_ms`, or reset it when `reset` is true.
        #[qinvokable]
        fn shift_lyrics(self: Pin<&mut Backend>, delta_ms: i64, reset: bool);
        #[qinvokable]
        fn show_translation(self: &Backend) -> bool;
        #[qinvokable]
        fn show_romanization(self: &Backend) -> bool;
        #[qinvokable]
        fn set_lyrics_display(self: Pin<&mut Backend>, translation: bool, romanization: bool);

        // ---- cover colors ----
        /// Tightly packed RGB pixels of the playing song's (downscaled) cover.
        #[qinvokable]
        fn set_cover_pixels(self: Pin<&mut Backend>, rgb: &QByteArray, width: i32, height: i32);
        #[qinvokable]
        fn clear_cover(self: Pin<&mut Backend>);

        // ---- signals ----
        #[qsignal]
        fn track_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn state_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn queue_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn library_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn lyrics_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn badge_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn settings_changed(self: Pin<&mut Backend>);
        #[qsignal]
        fn scan_state_changed(self: Pin<&mut Backend>, scanning: bool);
        #[qsignal]
        fn message(self: Pin<&mut Backend>, text: &QString);
        /// `glow` is a comma-separated list of `#rrggbb` colors.
        #[qsignal]
        fn accent_changed(self: Pin<&mut Backend>, accent: &QString, accent_text: &QString, glow: &QString);
    }

    impl cxx_qt::Threading for Backend {}

    // Thread-safe helpers for cover loading on worker threads.
    extern "Rust" {
        #[cxx_name = "resonanceCoverBytes"]
        fn resonance_cover_bytes(path: &QString) -> QByteArray;
    }
}

use qobject::Backend;

fn resonance_cover_bytes(path: &QString) -> QByteArray {
    let p = PathBuf::from(path.to_string());
    match app::cover_bytes(&p) {
        Some(b) => QByteArray::from(b.as_slice()),
        None => QByteArray::default(),
    }
}

pub struct BackendRust {
    core: Core,
    player: Option<Player>,
    play_state: PlayState,
    /// Where to seek once a restored song is ready.
    pending_seek: Option<u64>,
}

impl Default for BackendRust {
    fn default() -> Self {
        Self {
            core: Core::new(),
            player: None,
            play_state: PlayState::Stopped,
            pending_seek: None,
        }
    }
}

fn q(s: impl AsRef<str>) -> QString {
    QString::from(s.as_ref())
}

fn list_i32(v: &[i32]) -> QList<i32> {
    let mut l = QList::default();
    for &x in v {
        l.append(x);
    }
    l
}

fn row(r: i32) -> Option<usize> {
    usize::try_from(r).ok()
}

impl Backend {
    fn c(&self) -> &Core {
        &self.rust().core
    }

    fn st(self: Pin<&mut Self>) -> &mut BackendRust {
        self.rust_mut().get_mut()
    }

    fn toast(self: Pin<&mut Self>, text: &str) {
        self.message(&q(text));
    }

    fn player(&self) -> Option<&Player> {
        self.rust().player.as_ref()
    }

    // ---- lifecycle ----------------------------------------------------

    pub fn start(mut self: Pin<&mut Self>) -> QString {
        if let Err(e) = resonance_audio::player::preflight() {
            return q(e);
        }
        let thread = self.qt_thread();
        let player = Player::new(move |ev| {
            let _ = thread.queue(move |b| b.on_player_event(ev));
        });
        match player {
            Ok(p) => self.as_mut().st().player = Some(p),
            Err(e) => return q(e),
        }
        self.as_mut().apply_volume();
        let cache = library::load_cache(&self.c().paths.library_cache);
        self.as_mut().st().core.set_library(cache);
        if self.c().settings.music_dirs.is_empty()
            && let Some(music) = music_dir()
        {
            let st = self.as_mut().st();
            st.core.settings.music_dirs.push(music);
            st.core.save_settings();
        }
        self.as_mut().library_changed();
        if let Some(p) = self.player() {
            p.set_replaygain(self.c().settings.replaygain);
        }
        self.as_mut().restore_session();
        self.rescan();
        QString::default()
    }

    pub fn shutdown(mut self: Pin<&mut Self>) {
        self.c().save_settings();
        let at = self
            .rust()
            .pending_seek
            .or_else(|| self.player().and_then(|p| p.position_ms()))
            .unwrap_or(0);
        self.c().save_session(at);
        if let Some(p) = self.as_mut().st().player.take() {
            p.stop();
        }
    }

    pub fn open_paths(mut self: Pin<&mut Self>, paths: &QStringList) {
        let mut files: Vec<PathBuf> = Vec::new();
        for p in paths.iter() {
            let p = PathBuf::from(p.to_string());
            if p.is_dir() {
                for e in walkdir_audio(&p) {
                    files.push(e);
                }
            } else if library::is_audio_file(&p) {
                files.push(p);
            }
        }
        files.sort();
        if files.is_empty() {
            return;
        }
        let tracks: Vec<Arc<Track>> = files.iter().map(|f| Arc::new(library::read_track(f))).collect();
        self.as_mut().play_list(tracks, 0);
    }

    pub fn window_size(&self) -> QList<i32> {
        let s = &self.c().settings;
        list_i32(&[s.window_width, s.window_height])
    }

    pub fn save_window_size(mut self: Pin<&mut Self>, width: i32, height: i32) {
        let st = self.as_mut().st();
        st.core.settings.window_width = width;
        st.core.settings.window_height = height;
    }

    // ---- library --------------------------------------------------------

    pub fn songs_count(&self) -> i32 {
        self.c().songs.len() as i32
    }
    fn song_at(&self, r: i32) -> Option<&Arc<Track>> {
        row(r).and_then(|r| self.c().song(r))
    }
    pub fn song_title(&self, r: i32) -> QString {
        self.song_at(r).map(|t| q(&t.title)).unwrap_or_default()
    }
    pub fn song_artist(&self, r: i32) -> QString {
        self.song_at(r).map(|t| q(&t.artist)).unwrap_or_default()
    }
    pub fn song_album(&self, r: i32) -> QString {
        self.song_at(r).map(|t| q(&t.album)).unwrap_or_default()
    }
    pub fn song_path(&self, r: i32) -> QString {
        self.song_at(r).map(|t| q(t.path.to_string_lossy())).unwrap_or_default()
    }
    pub fn song_duration(&self, r: i32) -> i64 {
        self.song_at(r).map(|t| t.duration_ms as i64).unwrap_or(0)
    }
    pub fn library_size(&self) -> i32 {
        self.c().library.len() as i32
    }

    pub fn set_search(mut self: Pin<&mut Self>, text: &QString) {
        self.as_mut().st().core.set_search(&text.to_string());
        self.as_mut().library_changed();
    }

    pub fn sort_by(mut self: Pin<&mut Self>, column: i32) {
        self.as_mut().st().core.sort_by(column);
        self.as_mut().library_changed();
    }
    pub fn sort_column(&self) -> i32 {
        self.c().sort_col.unwrap_or(-1)
    }
    pub fn sort_ascending(&self) -> bool {
        self.c().sort_asc
    }

    pub fn play_song(mut self: Pin<&mut Self>, r: i32) {
        let tracks: Vec<Arc<Track>> = self.c().songs.iter().map(|&i| self.c().library[i].clone()).collect();
        if let Some(start) = row(r) {
            self.as_mut().play_list(tracks, start);
        }
    }

    pub fn play_song_next(mut self: Pin<&mut Self>, r: i32) {
        if let Some(t) = self.song_at(r).cloned() {
            self.as_mut().queue_edit(|q| q.play_next(vec![t]), "Will play next");
        }
    }

    pub fn play_song_after(mut self: Pin<&mut Self>, r: i32) {
        if let Some(t) = self.song_at(r).cloned() {
            self.as_mut()
                .queue_edit(|q| q.play_after(vec![t]), "Added to Play After");
        }
    }

    pub fn queue_song(mut self: Pin<&mut Self>, r: i32) {
        if let Some(t) = self.song_at(r).cloned() {
            self.as_mut().queue_edit(|q| q.append(vec![t]), "Added to the queue");
        }
    }

    pub fn albums_count(&self) -> i32 {
        self.c().album_view.len() as i32
    }
    fn album_at(&self, r: i32) -> Option<&resonance_core::library::Album> {
        row(r)
            .and_then(|r| self.c().album_view.get(r))
            .map(|&a| &self.c().albums[a])
    }
    pub fn album_title(&self, r: i32) -> QString {
        self.album_at(r).map(|a| q(&a.title)).unwrap_or_default()
    }
    pub fn album_artist(&self, r: i32) -> QString {
        self.album_at(r).map(|a| q(&a.artist)).unwrap_or_default()
    }
    pub fn album_track_count(&self, r: i32) -> i32 {
        self.album_at(r).map(|a| a.tracks.len() as i32).unwrap_or(0)
    }
    pub fn album_cover_path(&self, r: i32) -> QString {
        self.album_at(r)
            .and_then(|a| a.tracks.first())
            .map(|&i| q(self.c().library[i].path.to_string_lossy()))
            .unwrap_or_default()
    }
    pub fn play_album(mut self: Pin<&mut Self>, r: i32, shuffled: bool) {
        let tracks = row(r).map(|r| self.c().album_tracks(r)).unwrap_or_default();
        if tracks.is_empty() {
            return;
        }
        if shuffled {
            self.as_mut().play_list_shuffled(tracks);
        } else {
            self.as_mut().play_list(tracks, 0);
        }
    }
    pub fn play_album_next(mut self: Pin<&mut Self>, r: i32) {
        let tracks = row(r).map(|r| self.c().album_tracks(r)).unwrap_or_default();
        if !tracks.is_empty() {
            self.as_mut()
                .queue_edit(|q| q.play_next(tracks), "Album will play next");
        }
    }
    pub fn play_album_after(mut self: Pin<&mut Self>, r: i32) {
        let tracks = row(r).map(|r| self.c().album_tracks(r)).unwrap_or_default();
        if !tracks.is_empty() {
            self.as_mut()
                .queue_edit(|q| q.play_after(tracks), "Album added to Play After");
        }
    }
    pub fn queue_album(mut self: Pin<&mut Self>, r: i32) {
        let tracks = row(r).map(|r| self.c().album_tracks(r)).unwrap_or_default();
        if !tracks.is_empty() {
            self.as_mut()
                .queue_edit(|q| q.append(tracks), "Album added to the queue");
        }
    }

    pub fn music_folders(&self) -> QStringList {
        let mut l = QStringList::default();
        for d in &self.c().settings.music_dirs {
            l.append(q(d.to_string_lossy()));
        }
        l
    }
    pub fn add_music_folder(mut self: Pin<&mut Self>, path: &QString) {
        let p = PathBuf::from(path.to_string());
        if !p.is_dir() || self.c().settings.music_dirs.contains(&p) {
            return;
        }
        let st = self.as_mut().st();
        st.core.settings.music_dirs.push(p);
        st.core.save_settings();
        self.as_mut().settings_changed();
        self.rescan();
    }
    pub fn remove_music_folder(mut self: Pin<&mut Self>, path: &QString) {
        let p = PathBuf::from(path.to_string());
        let st = self.as_mut().st();
        st.core.settings.music_dirs.retain(|d| *d != p);
        st.core.save_settings();
        self.as_mut().settings_changed();
        self.rescan();
    }

    pub fn rescan(mut self: Pin<&mut Self>) {
        if self.c().scanning {
            return;
        }
        let cache: Vec<Track> = self.c().library.iter().map(|t| (**t).clone()).collect();
        let dirs = self.c().settings.music_dirs.clone();
        let cache_path = self.c().paths.library_cache.clone();
        self.as_mut().st().core.scanning = true;
        self.as_mut().scan_state_changed(true);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let tracks = library::scan(&dirs, &cache, |_| {});
            if let Err(e) = library::save_cache(&cache_path, &tracks) {
                eprintln!("resonance-qt: cannot save library cache: {e}");
            }
            let _ = thread.queue(move |b| b.finish_scan(tracks));
        });
    }

    fn finish_scan(mut self: Pin<&mut Self>, tracks: Vec<Track>) {
        self.as_mut().st().core.scanning = false;
        let changed = {
            let lib = &self.c().library;
            lib.len() != tracks.len() || lib.iter().zip(&tracks).any(|(a, b)| **a != *b)
        };
        if changed {
            self.as_mut().st().core.set_library(tracks);
            self.as_mut().library_changed();
        }
        self.scan_state_changed(false);
    }

    // ---- queue ----------------------------------------------------------

    pub fn queue_count(&self) -> i32 {
        self.c().queue.len() as i32
    }
    fn queue_at(&self, r: i32) -> Option<&Arc<Track>> {
        row(r).and_then(|r| self.c().queue.get(r))
    }
    pub fn queue_title(&self, r: i32) -> QString {
        self.queue_at(r).map(|t| q(&t.title)).unwrap_or_default()
    }
    pub fn queue_artist(&self, r: i32) -> QString {
        self.queue_at(r).map(|t| q(&t.artist)).unwrap_or_default()
    }
    pub fn queue_path(&self, r: i32) -> QString {
        self.queue_at(r)
            .map(|t| q(t.path.to_string_lossy()))
            .unwrap_or_default()
    }
    pub fn queue_duration(&self, r: i32) -> i64 {
        self.queue_at(r).map(|t| t.duration_ms as i64).unwrap_or(0)
    }
    pub fn queue_position(&self) -> i32 {
        self.c().queue.position().map(|p| p as i32).unwrap_or(-1)
    }

    pub fn queue_jump(mut self: Pin<&mut Self>, r: i32) {
        let t = row(r).and_then(|r| self.as_mut().st().core.queue.jump(r));
        if let Some(t) = t {
            self.start_track(t);
        }
    }

    pub fn queue_remove(mut self: Pin<&mut Self>, r: i32) {
        let Some(r) = row(r) else { return };
        let (was_current, next) = {
            let st = self.as_mut().st();
            let was = st.core.queue.remove(r);
            (was, st.core.queue.current().cloned())
        };
        if was_current {
            let playing = self.rust().play_state == PlayState::Playing;
            match next {
                Some(t) if playing => self.as_mut().start_track(t),
                Some(t) => {
                    // Paused or stopped: show the new current song, don't play it.
                    self.as_mut().stop();
                    self.as_mut().track_started(t);
                }
                None => {
                    self.as_mut().stop();
                    self.as_mut().reset_now_playing();
                }
            }
        }
        self.as_mut().update_next_uri();
        self.as_mut().queue_changed();
        self.state_changed();
    }

    pub fn queue_move(mut self: Pin<&mut Self>, from: i32, to: i32) {
        if let (Some(f), Some(t)) = (row(from), row(to)) {
            self.as_mut().st().core.queue.move_item(f, t);
            self.as_mut().update_next_uri();
            self.queue_changed();
        }
    }

    pub fn queue_clear(mut self: Pin<&mut Self>) {
        self.as_mut().st().core.queue.clear();
        self.as_mut().stop();
        self.as_mut().reset_now_playing();
        self.as_mut().queue_changed();
        self.state_changed();
    }

    /// Nothing is current any more: drop its lyrics and badge.
    fn reset_now_playing(mut self: Pin<&mut Self>) {
        {
            let c = &mut self.as_mut().st().core;
            c.duration_ms = 0;
            c.badge.clear();
            c.hires = false;
            c.lyrics_base = None;
            c.lyrics_final = None;
            c.lyrics_source.clear();
            c.lyrics_state = LyricsState::None;
            c.lyrics_token += 1;
            c.info_token += 1;
        }
        self.as_mut().track_changed();
        self.as_mut().badge_changed();
        self.lyrics_changed();
    }

    fn queue_edit(mut self: Pin<&mut Self>, f: impl FnOnce(&mut resonance_core::queue::Queue), msg: &str) {
        let was_empty = self.c().queue.is_empty();
        f(&mut self.as_mut().st().core.queue);
        if was_empty && let Some(t) = self.c().queue.current().cloned() {
            self.as_mut().start_track(t);
        }
        self.as_mut().update_next_uri();
        self.as_mut().queue_changed();
        self.as_mut().state_changed();
        self.toast(msg);
    }

    fn play_list(mut self: Pin<&mut Self>, tracks: Vec<Arc<Track>>, start: usize) {
        if tracks.is_empty() {
            return;
        }
        let first = {
            let q = &mut self.as_mut().st().core.queue;
            q.set_tracks(tracks, Some(start));
            q.current().cloned()
        };
        if let Some(t) = first {
            self.as_mut().start_track(t);
        }
        self.queue_changed();
    }

    fn play_list_shuffled(mut self: Pin<&mut Self>, tracks: Vec<Arc<Track>>) {
        let first = {
            let st = self.as_mut().st();
            st.core.settings.shuffle = true;
            st.core.queue.set_shuffle(true);
            st.core.queue.set_tracks(tracks, None);
            st.core.save_settings();
            st.core.queue.current().cloned()
        };
        if let Some(t) = first {
            self.as_mut().start_track(t);
        }
        self.as_mut().queue_changed();
        self.state_changed();
    }

    // ---- resume -----------------------------------------------------------

    /// Bring back the last queue, paused where it was left.
    fn restore_session(mut self: Pin<&mut Self>) {
        let Some(s) = session::load(&self.c().paths.session) else {
            return;
        };
        let tracks = self.c().tracks_for(&s.paths);
        if tracks.is_empty() {
            return;
        }
        // Missing files shift the rows, so find the saved song again.
        let saved = s.paths.get(s.position);
        let found = tracks.iter().position(|t| Some(&t.path) == saved);
        let pos = found.unwrap_or(s.position.min(tracks.len() - 1));
        self.as_mut().st().core.queue.restore(tracks, pos);
        let Some(t) = self.c().queue.current().cloned() else {
            return;
        };
        if let Some(p) = self.player() {
            p.load(&t.uri());
            p.pause();
        }
        self.as_mut().st().pending_seek = (found.is_some() && s.position_ms > 0).then_some(s.position_ms);
        self.track_started(t);
    }

    // ---- playlists --------------------------------------------------------

    pub fn playlist_names(&self) -> QStringList {
        let mut l = QStringList::default();
        for name in playlists::list(&self.c().paths.playlists) {
            l.append(q(name));
        }
        l
    }

    pub fn save_queue_as_playlist(self: Pin<&mut Self>, name: &QString) {
        let songs: Vec<PathBuf> = self.c().queue.iter().map(|t| t.path.clone()).collect();
        match playlists::save(&self.c().paths.playlists, &name.to_string(), &songs) {
            Ok(()) => self.toast("Playlist saved"),
            Err(e) => self.toast(&format!("Can't save the playlist: {e}")),
        }
    }

    pub fn add_to_playlist(self: Pin<&mut Self>, name: &QString, path: &QString) {
        let songs = [PathBuf::from(path.to_string())];
        match playlists::append(&self.c().paths.playlists, &name.to_string(), &songs) {
            Ok(()) => self.toast("Added to the playlist"),
            Err(e) => self.toast(&format!("Can't update the playlist: {e}")),
        }
    }

    pub fn album_paths(&self, r: i32) -> QStringList {
        let tracks = row(r).map(|r| self.c().album_tracks(r)).unwrap_or_default();
        let mut out = QList::<QString>::default();
        for t in tracks {
            out.append(QString::from(&*t.path.to_string_lossy()));
        }
        QStringList::from(&out)
    }

    /// Several songs at once. `how`: 0 play, 1 play next, 2 play after, 3 add to the queue.
    pub fn queue_paths(mut self: Pin<&mut Self>, paths: &QStringList, how: i32) {
        let tracks = self.c().tracks_for(&to_paths(paths));
        if tracks.is_empty() {
            return;
        }
        match how {
            0 => self.as_mut().play_list(tracks, 0),
            1 => self.queue_edit(|q| q.play_next(tracks), "Will play next"),
            2 => self.queue_edit(|q| q.play_after(tracks), "Added to Play After"),
            _ => self.queue_edit(|q| q.append(tracks), "Added to the queue"),
        }
    }

    pub fn add_paths_to_playlist(self: Pin<&mut Self>, name: &QString, paths: &QStringList) {
        let songs = to_paths(paths);
        match playlists::append(&self.c().paths.playlists, &name.to_string(), &songs) {
            Ok(()) => self.toast("Added to the playlist"),
            Err(e) => self.toast(&format!("Can't update the playlist: {e}")),
        }
    }

    fn playlist_files(&self, name: &QString) -> Vec<PathBuf> {
        playlists::load(&self.c().paths.playlists, &name.to_string()).unwrap_or_default()
    }

    pub fn playlist_paths(&self, name: &QString) -> QStringList {
        let mut out = QList::<QString>::default();
        for p in self.playlist_files(name) {
            out.append(QString::from(&*p.to_string_lossy()));
        }
        QStringList::from(&out)
    }

    /// One readable line per entry, in the same order as `playlist_paths`.
    pub fn playlist_labels(&self, name: &QString) -> QStringList {
        let paths = self.playlist_files(name);
        let tracks = self.c().tracks_for(&paths);
        let mut out = QList::<QString>::default();
        for p in &paths {
            let label = match tracks.iter().find(|t| &t.path == p) {
                Some(t) => format!("{}  —  {}", t.title, t.artist),
                None => format!(
                    "{}  (file missing)",
                    p.file_name().unwrap_or_default().to_string_lossy()
                ),
            };
            out.append(QString::from(&*label));
        }
        QStringList::from(&out)
    }

    pub fn playlist_write(self: Pin<&mut Self>, name: &QString, paths: &QStringList) -> bool {
        let songs = to_paths(paths);
        let result = playlists::save(&self.c().paths.playlists, &name.to_string(), &songs);
        if let Err(e) = &result {
            self.toast(&format!("Can't save the playlist: {e}"));
        }
        result.is_ok()
    }

    pub fn rename_playlist(self: Pin<&mut Self>, from: &QString, to: &QString) -> bool {
        let dir = &self.c().paths.playlists;
        let result = playlists::rename(dir, &from.to_string(), &to.to_string());
        if let Err(e) = &result {
            self.toast(&format!("Can't rename the playlist: {e}"));
        }
        result.is_ok()
    }

    fn playlist_tracks(&self, name: &QString) -> Vec<Arc<Track>> {
        playlists::load(&self.c().paths.playlists, &name.to_string())
            .map(|paths| self.c().tracks_for(&paths))
            .unwrap_or_default()
    }

    pub fn play_playlist(self: Pin<&mut Self>, name: &QString) {
        let tracks = self.playlist_tracks(name);
        if tracks.is_empty() {
            self.toast("That playlist has no playable songs");
        } else if self.c().queue.shuffle() {
            self.play_list_shuffled(tracks);
        } else {
            self.play_list(tracks, 0);
        }
    }

    pub fn queue_playlist(self: Pin<&mut Self>, name: &QString) {
        let tracks = self.playlist_tracks(name);
        if !tracks.is_empty() {
            self.queue_edit(|q| q.append(tracks), "Playlist added to the queue");
        }
    }

    pub fn delete_playlist(self: Pin<&mut Self>, name: &QString) {
        if playlists::delete(&self.c().paths.playlists, &name.to_string()).is_ok() {
            self.toast("Playlist deleted");
        }
    }

    pub fn set_replaygain(mut self: Pin<&mut Self>, on: bool) {
        let c = &mut self.as_mut().st().core;
        c.settings.replaygain = on;
        c.save_settings();
        if let Some(p) = self.player() {
            p.set_replaygain(on);
        }
        self.as_mut().settings_changed();
        self.toast("Volume levelling changes from the next song you start");
    }

    pub fn replaygain(&self) -> bool {
        self.c().settings.replaygain
    }

    // ---- transport ------------------------------------------------------

    /// Load and play `track` (which must be the queue's current track).
    fn start_track(mut self: Pin<&mut Self>, track: Arc<Track>) {
        self.as_mut().st().pending_seek = None;
        self.c().save_session(0);
        if let Some(p) = self.player() {
            p.load(&track.uri());
            p.play();
        }
        self.track_started(track);
    }

    fn track_started(mut self: Pin<&mut Self>, track: Arc<Track>) {
        {
            let c = &mut self.as_mut().st().core;
            c.duration_ms = track.duration_ms;
            c.badge.clear();
            c.hires = false;
            c.lyrics_base = None;
            c.lyrics_final = None;
            c.lyrics_source.clear();
            c.lyrics_state = LyricsState::Loading;
            c.lyrics_token += 1;
            c.info_token += 1;
        }
        self.as_mut().update_next_uri();
        self.as_mut().track_changed();
        self.as_mut().badge_changed();
        self.as_mut().lyrics_changed();
        self.as_mut().state_changed();
        self.as_mut().queue_changed();

        // Lyrics and audio info are read from disk off the UI thread.
        let (lt, it) = (self.c().lyrics_token, self.c().info_token);
        let thread = self.qt_thread();
        let path = track.path.clone();
        let t2 = thread.clone();
        let p2 = path.clone();
        std::thread::spawn(move || {
            let found = app::find_local_lyrics(&path);
            let _ = thread.queue(move |b| b.finish_lyrics(lt, found));
        });
        std::thread::spawn(move || {
            let info = audioinfo::read(&p2);
            let _ = t2.queue(move |b| b.finish_info(it, info.badge(), info.is_hires()));
        });
    }

    fn finish_lyrics(mut self: Pin<&mut Self>, token: u64, found: Option<(lyrics::Lyrics, String)>) {
        if self.c().lyrics_token != token {
            return;
        }
        {
            let c = &mut self.as_mut().st().core;
            match found {
                Some((l, source)) => {
                    c.lyrics_base = Some(l);
                    c.lyrics_source = source;
                    c.apply_lyrics();
                }
                None => c.lyrics_state = LyricsState::Missing,
            }
        }
        self.lyrics_changed();
    }

    fn finish_info(mut self: Pin<&mut Self>, token: u64, badge: String, hires: bool) {
        if self.c().info_token != token {
            return;
        }
        let c = &mut self.as_mut().st().core;
        c.badge = badge;
        c.hires = hires;
        self.badge_changed();
    }

    fn update_next_uri(self: Pin<&mut Self>) {
        let next = {
            let c = self.c();
            if c.settings.gapless {
                c.queue.peek_next().map(|t| t.uri())
            } else {
                None
            }
        };
        if let Some(p) = self.player() {
            p.set_next_uri(next);
        }
    }

    pub fn toggle_play(mut self: Pin<&mut Self>) {
        match self.rust().play_state {
            PlayState::Playing => {
                if let Some(p) = self.player() {
                    p.pause();
                }
            }
            PlayState::Paused if self.player().is_some_and(|p| p.has_media()) => {
                if let Some(p) = self.player() {
                    p.play();
                }
            }
            _ => {
                if let Some(t) = self.c().queue.current().cloned() {
                    self.as_mut().start_track(t);
                    return;
                }
                let lib = self.c().library.clone();
                if lib.is_empty() {
                    self.toast("Add a music folder to start listening");
                } else if self.c().queue.shuffle() {
                    self.play_list_shuffled(lib);
                } else {
                    self.play_list(lib, 0);
                }
            }
        }
    }

    fn stop(mut self: Pin<&mut Self>) {
        if let Some(p) = self.player() {
            p.stop();
        }
        let st = self.as_mut().st();
        st.play_state = PlayState::Stopped;
        st.pending_seek = None;
        self.state_changed();
    }

    pub fn next(mut self: Pin<&mut Self>) {
        let next = self.as_mut().st().core.queue.advance(false);
        match next {
            Some(t) => self.start_track(t),
            None => self.toast("End of queue"),
        }
    }

    pub fn previous(mut self: Pin<&mut Self>) {
        let pos = self.player().and_then(|p| p.position_ms()).unwrap_or(0);
        let at_start = self.c().queue.position() == Some(0) && self.c().queue.repeat() != RepeatMode::All;
        if pos > RESTART_THRESHOLD_MS || at_start {
            self.seek(0);
            return;
        }
        if let Some(t) = self.as_mut().st().core.queue.previous() {
            self.start_track(t);
        }
    }

    pub fn seek(self: Pin<&mut Self>, ms: i64) {
        if self.rust().play_state == PlayState::Stopped {
            return;
        }
        let dur = self.c().duration_ms;
        let ms = (ms.max(0) as u64).min(if dur > 0 { dur.saturating_sub(250) } else { u64::MAX });
        if let Some(p) = self.player() {
            p.seek(ms);
        }
    }

    pub fn seek_relative(self: Pin<&mut Self>, delta_ms: i64) {
        let pos = self.player().and_then(|p| p.position_ms()).unwrap_or(0) as i64;
        self.seek(pos + delta_ms);
    }

    fn apply_volume(self: Pin<&mut Self>) {
        let (v, m) = (self.c().settings.volume, self.c().settings.muted);
        if let Some(p) = self.player() {
            p.set_volume(v, m);
        }
    }

    pub fn set_volume(mut self: Pin<&mut Self>, volume: f64) {
        let c = &mut self.as_mut().st().core;
        c.settings.volume = volume.clamp(0.0, 1.0);
        if volume > 0.0 {
            c.settings.muted = false;
        }
        self.as_mut().apply_volume();
        self.settings_changed();
    }

    pub fn toggle_mute(mut self: Pin<&mut Self>) {
        let c = &mut self.as_mut().st().core;
        c.settings.muted = !c.settings.muted;
        self.as_mut().apply_volume();
        self.settings_changed();
    }

    pub fn toggle_shuffle(mut self: Pin<&mut Self>) {
        let on = !self.c().queue.shuffle();
        let c = &mut self.as_mut().st().core;
        c.queue.set_shuffle(on);
        c.settings.shuffle = on;
        c.save_settings();
        self.as_mut().update_next_uri();
        self.as_mut().queue_changed();
        self.state_changed();
    }

    pub fn set_shuffle_balanced(mut self: Pin<&mut Self>, balanced: bool) {
        let mode = if balanced {
            ShuffleMode::Balanced
        } else {
            ShuffleMode::Random
        };
        let c = &mut self.as_mut().st().core;
        c.queue.set_shuffle_mode(mode);
        c.settings.shuffle_mode = mode;
        c.save_settings();
        self.as_mut().update_next_uri();
        self.as_mut().queue_changed();
        self.settings_changed();
    }

    pub fn cycle_repeat(mut self: Pin<&mut Self>) {
        let r = self.c().queue.repeat().cycle();
        let c = &mut self.as_mut().st().core;
        c.queue.set_repeat(r);
        c.settings.repeat = r;
        c.save_settings();
        self.as_mut().update_next_uri();
        self.as_mut().state_changed();
        self.toast(match r {
            RepeatMode::Off => "Repeat off",
            RepeatMode::All => "Repeat all",
            RepeatMode::One => "Repeat one",
        });
    }

    pub fn set_gapless(mut self: Pin<&mut Self>, on: bool) {
        let c = &mut self.as_mut().st().core;
        c.settings.gapless = on;
        c.save_settings();
        self.as_mut().update_next_uri();
        self.settings_changed();
    }

    pub fn is_playing(&self) -> bool {
        self.rust().play_state == PlayState::Playing
    }
    pub fn has_track(&self) -> bool {
        self.c().queue.current().is_some()
    }
    pub fn position_ms(&self) -> i64 {
        self.player().and_then(|p| p.position_ms()).unwrap_or(0) as i64
    }
    pub fn duration_ms(&self) -> i64 {
        let d = self.c().duration_ms;
        if d > 0 {
            d as i64
        } else {
            self.player().and_then(|p| p.duration_ms()).unwrap_or(0) as i64
        }
    }
    pub fn volume(&self) -> f64 {
        self.c().settings.volume
    }
    pub fn muted(&self) -> bool {
        self.c().settings.muted
    }
    pub fn shuffle(&self) -> bool {
        self.c().queue.shuffle()
    }
    pub fn shuffle_balanced(&self) -> bool {
        self.c().queue.shuffle_mode() == ShuffleMode::Balanced
    }
    pub fn repeat_mode(&self) -> i32 {
        match self.c().queue.repeat() {
            RepeatMode::Off => 0,
            RepeatMode::All => 1,
            RepeatMode::One => 2,
        }
    }
    pub fn gapless(&self) -> bool {
        self.c().settings.gapless
    }

    fn on_player_event(mut self: Pin<&mut Self>, ev: PlayerEvent) {
        match ev {
            PlayerEvent::State(st) => {
                let changed = self.rust().play_state != st;
                self.as_mut().st().play_state = st;
                if st == PlayState::Playing {
                    self.as_mut().st().core.error_streak = 0;
                }
                // A restored song can only be sought once it is prerolled.
                if st == PlayState::Paused
                    && let Some(ms) = self.as_mut().st().pending_seek.take()
                    && let Some(p) = self.player()
                {
                    p.seek(ms);
                }
                if changed {
                    self.state_changed();
                }
            }
            PlayerEvent::Spectrum(_) => {}
            PlayerEvent::DurationChanged => {
                if let Some(d) = self.player().and_then(|p| p.duration_ms()) {
                    self.as_mut().st().core.duration_ms = d;
                    self.state_changed();
                }
            }
            PlayerEvent::GaplessAdvanced => {
                if let Some(t) = self.as_mut().st().core.queue.advance(true) {
                    self.c().save_session(0);
                    self.track_started(t);
                }
            }
            PlayerEvent::Eos => match self.as_mut().st().core.queue.advance(true) {
                Some(t) => self.start_track(t),
                None => {
                    let first = self.as_mut().st().core.queue.jump(0);
                    self.as_mut().stop();
                    match first {
                        Some(t) => self.track_started(t),
                        None => self.reset_now_playing(),
                    }
                }
            },
            PlayerEvent::Error(msg) => {
                let (name, streak, len) = {
                    let c = &mut self.as_mut().st().core;
                    c.error_streak += 1;
                    (
                        c.queue.current().map(|t| t.title.clone()).unwrap_or_default(),
                        c.error_streak,
                        c.queue.len(),
                    )
                };
                self.as_mut().st().play_state = PlayState::Stopped;
                self.as_mut().toast(&format!("Can't play “{name}”: {msg}"));
                if streak < len
                    && let Some(t) = self.as_mut().st().core.queue.advance(false)
                {
                    self.start_track(t);
                    return;
                }
                self.stop();
            }
        }
    }

    // ---- now playing ------------------------------------------------------

    fn current(&self) -> Option<&Arc<Track>> {
        self.c().queue.current()
    }
    pub fn now_title(&self) -> QString {
        self.current().map(|t| q(&t.title)).unwrap_or_default()
    }
    pub fn now_artist(&self) -> QString {
        self.current().map(|t| q(&t.artist)).unwrap_or_default()
    }
    pub fn now_album(&self) -> QString {
        self.current().map(|t| q(&t.album)).unwrap_or_default()
    }
    pub fn now_path(&self) -> QString {
        self.current().map(|t| q(t.path.to_string_lossy())).unwrap_or_default()
    }
    pub fn now_badge(&self) -> QString {
        q(&self.c().badge)
    }
    pub fn now_is_hires(&self) -> bool {
        self.c().hires
    }

    pub fn audio_info_json(&self) -> QString {
        let Some(t) = self.current() else { return q("{}") };
        let i = audioinfo::read(&t.path);
        let opt = |v: Option<String>| v.unwrap_or_else(|| "—".into());
        let v = json!({
            "File": i.file_name,
            "Format": i.codec,
            "Container": i.container,
            "Quality": i.badge(),
            "Bitrate": opt(i.bitrate_kbps.map(|b| format!("{b} kbps"))),
            "Sample rate": opt(i.sample_rate.map(audioinfo::format_khz)),
            "Bit depth": opt(i.bit_depth.map(|b| format!("{b}-bit"))),
            "Channels": opt(i.channels.map(|c| c.to_string())),
            "Duration": format_time(i.duration_ms),
            "Size": audioinfo::format_size(i.size_bytes),
            "Title": i.title,
            "Artist": i.artist,
            "Album": i.album,
            "Year": opt(i.year.map(|y| y.to_string())),
            "Path": i.path.to_string_lossy(),
        });
        q(v.to_string())
    }

    pub fn format_time(&self, ms: i64) -> QString {
        q(format_time(ms.max(0) as u64))
    }

    // ---- lyrics ---------------------------------------------------------------

    pub fn lyrics_state(&self) -> QString {
        q(match self.c().lyrics_state {
            LyricsState::None => "none",
            LyricsState::Loading => "loading",
            LyricsState::Ready => "ready",
            LyricsState::Missing => "missing",
        })
    }
    pub fn lyrics_json(&self) -> QString {
        q(self.c().lyrics_json())
    }
    pub fn lyrics_description(&self) -> QString {
        q(self.c().lyrics_description())
    }
    pub fn lyrics_active_lines(&self, pos_ms: i64) -> QList<i32> {
        let v: Vec<i32> = self
            .c()
            .lyrics_final
            .as_ref()
            .map(|l| {
                l.active_lines(pos_ms.max(0) as u64)
                    .into_iter()
                    .map(|i| i as i32)
                    .collect()
            })
            .unwrap_or_default();
        list_i32(&v)
    }
    pub fn lyrics_offset_ms(&self) -> i64 {
        self.c().lyrics_offset()
    }
    pub fn lyrics_synced(&self) -> bool {
        self.c().lyrics_final.as_ref().is_some_and(|l| l.synced)
    }
    pub fn shift_lyrics(mut self: Pin<&mut Self>, delta_ms: i64, reset: bool) {
        let Some(key) = self.current().map(|t| t.path.to_string_lossy().into_owned()) else {
            return;
        };
        if !self.lyrics_synced() {
            return;
        }
        {
            let c = &mut self.as_mut().st().core;
            let cur = c.settings.lyrics_offsets.get(&key).copied().unwrap_or(0);
            let new = if reset { 0 } else { cur + delta_ms };
            if new == 0 {
                c.settings.lyrics_offsets.remove(&key);
            } else {
                c.settings.lyrics_offsets.insert(key, new);
            }
            c.apply_lyrics();
            c.save_settings();
        }
        self.lyrics_changed();
    }
    pub fn show_translation(&self) -> bool {
        self.c().settings.show_translation
    }
    pub fn show_romanization(&self) -> bool {
        self.c().settings.show_romanization
    }
    pub fn set_lyrics_display(mut self: Pin<&mut Self>, translation: bool, romanization: bool) {
        let c = &mut self.as_mut().st().core;
        c.settings.show_translation = translation;
        c.settings.show_romanization = romanization;
        c.save_settings();
        self.settings_changed();
    }

    // ---- cover colors ----------------------------------------------------------

    pub fn set_cover_pixels(self: Pin<&mut Self>, rgb: &QByteArray, width: i32, height: i32) {
        let (accent, text, glow) =
            app::colors_for_pixels(rgb.as_slice(), width.max(0) as usize, height.max(0) as usize);
        self.accent_changed(&q(accent), &q(text), &q(glow.join(",")));
    }

    pub fn clear_cover(self: Pin<&mut Self>) {
        let (accent, text, glow) = app::colors_for_palette(&resonance_core::palette::Palette::default());
        self.accent_changed(&q(accent), &q(text), &q(glow.join(",")));
    }
}

fn music_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let p = home.join("Music");
    p.is_dir().then_some(p)
}

fn walkdir_audio(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if library::is_audio_file(&p) {
                out.push(p);
            }
        }
    }
    out
}

fn to_paths(list: &QStringList) -> Vec<PathBuf> {
    QList::<QString>::from(list)
        .iter()
        .map(|p| PathBuf::from(p.to_string()))
        .collect()
}
