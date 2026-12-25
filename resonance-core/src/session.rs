//! The queue and playback position, saved so the app can resume.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub paths: Vec<PathBuf>,
    pub position: usize,
    pub position_ms: u64,
}

pub fn load(file: &Path) -> Option<Session> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

pub fn save(file: &Path, session: &Session) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(session)?)?;
    std::fs::rename(tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("s.json");
        assert!(load(&f).is_none());
        let s = Session { paths: vec!["/a.flac".into()], position: 0, position_ms: 42 };
        save(&f, &s).unwrap();
        assert_eq!(load(&f), Some(s));
    }
}
