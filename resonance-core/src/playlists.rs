//! Playlists stored as plain `.m3u8` files, one absolute path per line.
use std::io;
use std::path::{Path, PathBuf};

fn file(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\0']) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid playlist name"));
    }
    Ok(dir.join(format!("{name}.m3u8")))
}

/// Playlist names, sorted without regard to case.
pub fn list(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "m3u8"))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

pub fn load(dir: &Path, name: &str) -> io::Result<Vec<PathBuf>> {
    let text = std::fs::read_to_string(file(dir, name)?)?;
    Ok(text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(PathBuf::from)
        .collect())
}

pub fn save(dir: &Path, name: &str, songs: &[PathBuf]) -> io::Result<()> {
    let target = file(dir, name)?;
    std::fs::create_dir_all(dir)?;
    let mut text = String::from("#EXTM3U\n");
    for song in songs {
        text.push_str(&song.to_string_lossy());
        text.push('\n');
    }
    std::fs::write(target, text)
}

/// Add songs that are not in the playlist yet, creating it if needed.
pub fn append(dir: &Path, name: &str, songs: &[PathBuf]) -> io::Result<()> {
    let mut all = match load(dir, name) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    for song in songs {
        if !all.contains(song) {
            all.push(song.clone());
        }
    }
    save(dir, name, &all)
}

/// Rename a playlist. Never overwrites another one.
pub fn rename(dir: &Path, old: &str, new: &str) -> io::Result<()> {
    let (from, to) = (file(dir, old)?, file(dir, new)?);
    if to.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a playlist with that name exists",
        ));
    }
    std::fs::rename(from, to)
}

pub fn delete(dir: &Path, name: &str) -> io::Result<()> {
    std::fs::remove_file(file(dir, name)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_keeps_songs_and_never_overwrites() {
        let d = tempfile::tempdir().unwrap();
        let a = PathBuf::from("/a.flac");
        save(d.path(), "One", std::slice::from_ref(&a)).unwrap();
        save(d.path(), "Two", &[]).unwrap();
        assert!(rename(d.path(), "One", "Two").is_err());
        assert!(rename(d.path(), "One", "../x").is_err());
        rename(d.path(), "One", "Three").unwrap();
        assert_eq!(load(d.path(), "Three").unwrap(), vec![a]);
    }

    #[test]
    fn save_append_delete() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (PathBuf::from("/a.flac"), PathBuf::from("/b.flac"));
        save(d.path(), "Mix", std::slice::from_ref(&a)).unwrap();
        append(d.path(), "Mix", &[a.clone(), b.clone()]).unwrap();
        assert_eq!(load(d.path(), "Mix").unwrap(), vec![a, b]);
        assert_eq!(list(d.path()), vec!["Mix".to_string()]);
        assert!(save(d.path(), "../x", &[]).is_err());
        delete(d.path(), "Mix").unwrap();
        assert!(list(d.path()).is_empty());
    }
}
