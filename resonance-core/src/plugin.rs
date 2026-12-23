//! Plugin manifest, discovery, installation and wire protocol.
//!
//! A plugin is a directory containing `plugin.toml` and an executable. The
//! host runs the executable as a child process and talks newline-delimited
//! JSON-RPC 2.0 over its stdin/stdout. See `PLUGINS.md` for the full spec.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const API_VERSION: u32 = 1;
pub const MANIFEST_FILE: &str = "plugin.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Receive `lyrics.fetch` requests and provide lyrics.
    Lyrics,
    /// Receive track/playback notifications.
    PlaybackEvents,
    /// Control playback (play/pause/next/seek/volume).
    PlaybackControl,
    /// Show in-app notifications.
    Notifications,
    /// Receive live frequency-band levels (`audio.spectrum`) for visualizers.
    AudioSpectrum,
}

impl Permission {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Lyrics => "Provide lyrics",
            Self::PlaybackEvents => "See what you are playing",
            Self::PlaybackControl => "Control playback",
            Self::Notifications => "Show notifications",
            Self::AudioSpectrum => "See live audio levels (visualizers)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginAction {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Executable path relative to the plugin directory.
    pub exec: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_api")]
    pub api_version: u32,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    /// Buttons shown in the plugin manager that send `action.invoke`.
    #[serde(default)]
    pub actions: Vec<PluginAction>,
}

fn default_api() -> u32 {
    API_VERSION
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("cannot read {0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("invalid plugin.toml: {0}")]
    Manifest(String),
    #[error("{0}")]
    Invalid(String),
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, PluginError> {
        let m: Manifest = toml::from_str(text).map_err(|e| PluginError::Manifest(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    pub fn validate(&self) -> Result<(), PluginError> {
        let bad = |m: &str| Err(PluginError::Invalid(m.to_string()));
        if self.id.is_empty()
            || self.id.len() > 128
            || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            || self.id.starts_with('.')
        {
            return bad("plugin id must be non-empty and use only letters, digits, '.', '_' or '-'");
        }
        if self.name.trim().is_empty() {
            return bad("plugin name is empty");
        }
        if self.api_version != API_VERSION {
            return Err(PluginError::Invalid(format!(
                "plugin targets API v{}, this player supports v{API_VERSION}",
                self.api_version
            )));
        }
        let exec = Path::new(&self.exec);
        if self.exec.is_empty()
            || exec.is_absolute()
            || exec
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return bad("exec must be a relative path inside the plugin folder");
        }
        Ok(())
    }

    pub fn has(&self, p: Permission) -> bool {
        self.permissions.contains(&p)
    }
}

#[derive(Debug, Clone)]
pub struct InstalledPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
}

impl InstalledPlugin {
    pub fn load(dir: &Path) -> Result<Self, PluginError> {
        let path = dir.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&path).map_err(|e| PluginError::Io(path.clone(), e))?;
        let manifest = Manifest::parse(&text)?;
        Ok(Self {
            manifest,
            dir: dir.to_path_buf(),
        })
    }

    pub fn exec_path(&self) -> PathBuf {
        self.dir.join(&self.manifest.exec)
    }
}

/// Load every plugin directory under `root`. Broken plugins are returned as
/// errors so the UI can show them.
pub fn discover(root: &Path) -> Vec<Result<InstalledPlugin, (PathBuf, PluginError)>> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|d| InstalledPlugin::load(&d).map_err(|e| (d, e)))
        .collect()
}

/// Find the directory holding `plugin.toml`: `dir` itself or its single
/// sub-directory (archives often wrap content in a folder).
pub fn locate_manifest_dir(dir: &Path) -> Option<PathBuf> {
    if dir.join(MANIFEST_FILE).is_file() {
        return Some(dir.to_path_buf());
    }
    let subs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    match subs.as_slice() {
        [only] if only.join(MANIFEST_FILE).is_file() => Some(only.clone()),
        _ => None,
    }
}

/// Copy a plugin folder into `root/<id>`, replacing an older install.
pub fn install_from_dir(src: &Path, root: &Path) -> Result<InstalledPlugin, PluginError> {
    let src = locate_manifest_dir(src)
        .ok_or_else(|| PluginError::Invalid(format!("no {MANIFEST_FILE} found in {}", src.display())))?;
    let plugin = InstalledPlugin::load(&src)?;
    let dest = root.join(&plugin.manifest.id);
    let io = |p: &Path| {
        let p = p.to_path_buf();
        move |e| PluginError::Io(p, e)
    };
    std::fs::create_dir_all(root).map_err(io(root))?;
    if dest.canonicalize().ok() == src.canonicalize().ok() {
        return Ok(plugin); // already installed in place
    }
    let staging = root.join(format!(".installing-{}", plugin.manifest.id));
    let _ = std::fs::remove_dir_all(&staging);
    copy_dir(&src, &staging).map_err(io(&staging))?;
    if dest.exists() {
        std::fs::remove_dir_all(&dest).map_err(io(&dest))?;
    }
    std::fs::rename(&staging, &dest).map_err(io(&dest))?;
    InstalledPlugin::load(&dest)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &to)?; // keeps permission bits (exec flag)
        }
        // Symlinks are skipped on purpose: they could point outside the folder.
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Wire protocol
// ---------------------------------------------------------------------------

/// Track info sent to plugins.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrackInfo {
    pub path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
}

impl From<&crate::library::Track> for TrackInfo {
    fn from(t: &crate::library::Track) -> Self {
        Self {
            path: t.path.to_string_lossy().into_owned(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            duration_ms: t.duration_ms,
        }
    }
}

pub fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

pub fn notification(method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

pub fn response_ok(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

pub fn response_err(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_PERMISSION: i64 = -32001;

/// A message received from a plugin.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// Reply to one of our requests.
    Response { id: u64, result: Result<Value, String> },
    /// Request (with id) or notification (id = None) from the plugin.
    Call {
        id: Option<Value>,
        method: String,
        params: Value,
    },
}

pub fn parse_incoming(line: &str) -> Result<Incoming, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| format!("invalid JSON: {e}"))?;
    let obj = v.as_object().ok_or("message must be a JSON object")?;
    if let Some(method) = obj.get("method").and_then(Value::as_str) {
        return Ok(Incoming::Call {
            id: obj.get("id").cloned().filter(|v| !v.is_null()),
            method: method.to_string(),
            params: obj.get("params").cloned().unwrap_or(Value::Null),
        });
    }
    let id = obj
        .get("id")
        .and_then(Value::as_u64)
        .ok_or("response without numeric id")?;
    let result = match obj.get("error") {
        Some(err) if !err.is_null() => Err(err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error")
            .to_string()),
        _ => Ok(obj.get("result").cloned().unwrap_or(Value::Null)),
    };
    Ok(Incoming::Response { id, result })
}

/// Calls a plugin can make into the player.
#[derive(Debug, Clone, PartialEq)]
pub enum HostCall {
    PlayPause,
    Play,
    Pause,
    Next,
    Previous,
    Seek { position_ms: u64 },
    SetVolume { volume: f64 },
    Notify { message: String },
    Log { level: String, message: String },
    GetCurrentTrack,
}

impl HostCall {
    pub fn parse(method: &str, params: &Value) -> Result<Self, (i64, String)> {
        let invalid = |m: &str| (ERR_INVALID_PARAMS, m.to_string());
        Ok(match method {
            "player.play_pause" => Self::PlayPause,
            "player.play" => Self::Play,
            "player.pause" => Self::Pause,
            "player.next" => Self::Next,
            "player.previous" => Self::Previous,
            "player.seek" => Self::Seek {
                position_ms: params
                    .get("position_ms")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("position_ms required"))?,
            },
            "player.set_volume" => {
                let v = params
                    .get("volume")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| invalid("volume required"))?;
                Self::SetVolume {
                    volume: v.clamp(0.0, 1.0),
                }
            }
            "player.current_track" => Self::GetCurrentTrack,
            "ui.notify" => Self::Notify {
                message: params
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("message required"))?
                    .chars()
                    .take(300)
                    .collect(),
            },
            "log" => Self::Log {
                level: params
                    .get("level")
                    .and_then(Value::as_str)
                    .unwrap_or("info")
                    .to_string(),
                message: params
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            },
            other => return Err((ERR_METHOD_NOT_FOUND, format!("unknown method {other}"))),
        })
    }

    pub fn required_permission(&self) -> Option<Permission> {
        match self {
            Self::PlayPause
            | Self::Play
            | Self::Pause
            | Self::Next
            | Self::Previous
            | Self::Seek { .. }
            | Self::SetVolume { .. } => Some(Permission::PlaybackControl),
            Self::GetCurrentTrack => Some(Permission::PlaybackEvents),
            Self::Notify { .. } => Some(Permission::Notifications),
            Self::Log { .. } => None,
        }
    }
}

/// Parse a `lyrics.fetch` result: `null` or `{"content": "...", "format": "lrc"}`.
pub fn parse_lyrics_result(v: &Value) -> Option<(String, Option<String>)> {
    let content = v.get("content")?.as_str()?.to_string();
    if content.trim().is_empty() {
        return None;
    }
    let format = v.get("format").and_then(Value::as_str).map(str::to_string);
    Some((content, format))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "com.example.hello"
name = "Hello"
version = "1.0.0"
exec = "bin/hello.py"
permissions = ["lyrics", "playback_events"]
[[actions]]
id = "greet"
label = "Say hello"
"#;

    #[test]
    fn manifest_parses() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.id, "com.example.hello");
        assert!(m.has(Permission::Lyrics));
        assert!(!m.has(Permission::PlaybackControl));
        assert_eq!(m.actions[0].label, "Say hello");
        assert_eq!(m.api_version, API_VERSION);
    }

    #[test]
    fn manifest_rejects_unsafe_exec_and_ids() {
        for (k, v) in [
            ("exec", "../evil"),
            ("exec", "/bin/sh"),
            ("id", "../x"),
            ("id", "a b"),
            ("id", ".hidden"),
        ] {
            let doc = GOOD.replace(
                &format!(
                    "{k} = \"{}\"",
                    if k == "exec" {
                        "bin/hello.py"
                    } else {
                        "com.example.hello"
                    }
                ),
                &format!("{k} = \"{v}\""),
            );
            assert!(Manifest::parse(&doc).is_err(), "{k}={v} should be rejected");
        }
        assert!(Manifest::parse(&format!("api_version = 99\n{GOOD}")).is_err());
        assert!(Manifest::parse("name = 1").is_err());
        assert!(
            Manifest::parse(&GOOD.replace(
                "permissions = [\"lyrics\", \"playback_events\"]",
                "permissions = [\"root\"]"
            ))
            .is_err()
        );
    }

    #[test]
    fn discover_and_install() {
        let src = tempfile::tempdir().unwrap();
        let wrapped = src.path().join("hello-1.0");
        std::fs::create_dir_all(wrapped.join("bin")).unwrap();
        std::fs::write(wrapped.join(MANIFEST_FILE), GOOD).unwrap();
        std::fs::write(wrapped.join("bin/hello.py"), "#!/bin/sh\n").unwrap();

        let root = tempfile::tempdir().unwrap();
        let p = install_from_dir(src.path(), root.path()).unwrap();
        assert_eq!(p.dir, root.path().join("com.example.hello"));
        assert!(p.exec_path().is_file());
        // Reinstall (upgrade) replaces in place.
        install_from_dir(src.path(), root.path()).unwrap();

        std::fs::create_dir_all(root.path().join("broken")).unwrap();
        let found = discover(root.path());
        assert_eq!(found.len(), 2);
        assert_eq!(found.iter().filter(|r| r.is_ok()).count(), 1);
    }

    #[test]
    fn protocol_roundtrip() {
        let r: Value = serde_json::from_str(&request(3, "lyrics.fetch", json!({"a": 1}))).unwrap();
        assert_eq!(r["id"], 3);
        assert_eq!(r["method"], "lyrics.fetch");

        assert_eq!(
            parse_incoming(r#"{"jsonrpc":"2.0","id":3,"result":{"content":"[00:01.00]x","format":"lrc"}}"#).unwrap(),
            Incoming::Response {
                id: 3,
                result: Ok(json!({"content":"[00:01.00]x","format":"lrc"}))
            }
        );
        assert_eq!(
            parse_incoming(r#"{"jsonrpc":"2.0","id":4,"error":{"code":1,"message":"nope"}}"#).unwrap(),
            Incoming::Response {
                id: 4,
                result: Err("nope".into())
            }
        );
        match parse_incoming(r#"{"jsonrpc":"2.0","method":"player.seek","params":{"position_ms":5000}}"#).unwrap() {
            Incoming::Call {
                id: None,
                method,
                params,
            } => {
                let call = HostCall::parse(&method, &params).unwrap();
                assert_eq!(call, HostCall::Seek { position_ms: 5000 });
                assert_eq!(call.required_permission(), Some(Permission::PlaybackControl));
            }
            other => panic!("{other:?}"),
        }
        assert!(parse_incoming("not json").is_err());
        assert_eq!(
            HostCall::parse("rm -rf", &Value::Null).unwrap_err().0,
            ERR_METHOD_NOT_FOUND
        );
        assert_eq!(
            HostCall::parse("player.seek", &json!({})).unwrap_err().0,
            ERR_INVALID_PARAMS
        );
    }

    #[test]
    fn lyrics_result_parsing() {
        assert_eq!(
            parse_lyrics_result(&json!({"content": "x", "format": "ttml"})),
            Some(("x".to_string(), Some("ttml".to_string())))
        );
        assert_eq!(parse_lyrics_result(&Value::Null), None);
        assert_eq!(parse_lyrics_result(&json!({"content": "  "})), None);
    }
}
