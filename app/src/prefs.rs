//! Small durable preferences: the active theme and other one-line settings.
//!
//! Kept separate from the workspace file: workspace state is per-directory
//! (sitting next to the exe), while preferences are per-user and live under
//! %APPDATA%\Zero, matching where the theme packs folder lives. A preference
//! that fails to load or save is never fatal; the app just falls back to the
//! default.
//!
//! Portable mode (the --portable flag, or a zero-portable.txt next to the exe)
//! moves that per-user folder next to the executable instead, so a copy on a
//! USB stick carries its own settings, theme packs, presets, snapshots and
//! replays, and leaves nothing behind in the user profile.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    /// Active theme id; empty means the built-in default.
    #[serde(default)]
    pub theme: String,
    /// Version the user chose to skip. Empty means nothing was skipped.
    #[serde(default)]
    pub skipped_version: String,
    /// Whether to look for updates on startup. Defaults to on, so an older
    /// prefs.json that predates this field keeps the original behaviour.
    #[serde(default = "yes")]
    pub auto_update: bool,
    /// Whether the first-run guide has been finished or dismissed. Defaults to
    /// off, so a fresh install sees the guide once and never again after that.
    #[serde(default)]
    pub guide_done: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: String::new(),
            skipped_version: String::new(),
            auto_update: true,
            guide_done: false,
        }
    }
}

/// The folder a portable copy keeps its data in, next to the executable.
pub const PORTABLE_DIR: &str = "zero-data";

/// The marker file that turns portable mode on without a command-line flag.
/// Shipping an empty file with this name next to the exe is friendlier than
/// asking a player to remember a flag.
pub const PORTABLE_MARKER: &str = "zero-portable.txt";

/// Where the durable data lives, and which rule decided it. Kept as a value
/// so the settings page, the MCP layer and a verification run all report the
/// same answer instead of recomputing it three different ways.
#[derive(Clone, Debug)]
pub struct DataLocation {
    /// "环境变量指定" / "便携模式" / "用户目录".
    pub mode: &'static str,
    /// The directory itself, created on first write (not here).
    pub dir: PathBuf,
}

impl DataLocation {
    /// True when the portable marker or the `--portable` flag decided it.
    pub fn portable(&self) -> bool {
        self.mode == "便携模式"
    }
}

/// The per-user data folder. The theme packs directory is created lazily by
/// the theme engine, so preferences must not depend on that folder existing.
///
/// Resolution order, first hit wins:
/// 1. `ZERO_DATA_DIR` - overrides the location outright, which lets the
///    self-test exercise the real read/write path without touching the
///    user's own settings.
/// 2. Portable mode - the `--portable` flag, or a `zero-portable.txt` next to
///    the exe - puts everything in `<exe dir>/zero-data`.
/// 3. `%APPDATA%\Zero`, the normal per-user location.
///
/// This is the pure half of `data_dir`: the inputs are handed in, so the
/// self-test can drive each branch without touching the real environment or
/// the executable. `location()` is the process-real wrapper.
pub fn resolve_data_dir(
    exe_dir: &std::path::Path,
    args: &[String],
    env_override: Option<&str>,
    appdata: Option<&std::path::Path>,
) -> DataLocation {
    if let Some(custom) = env_override {
        if !custom.trim().is_empty() {
            return DataLocation {
                mode: "环境变量指定",
                dir: PathBuf::from(custom),
            };
        }
    }
    if is_portable(exe_dir, args) {
        return DataLocation {
            mode: "便携模式",
            dir: exe_dir.join(PORTABLE_DIR),
        };
    }
    let base = match appdata {
        Some(base) => base.to_path_buf(),
        None => std::env::temp_dir(),
    };
    DataLocation {
        mode: "用户目录",
        dir: base.join("Zero"),
    }
}

/// Whether this process was started in portable mode: the flag wins, and the
/// marker file next to the exe is the no-flag equivalent.
///
/// Pure over its inputs, so the self-test can check both triggers.
pub fn is_portable(exe_dir: &std::path::Path, args: &[String]) -> bool {
    args.iter().any(|a| a == "--portable") || exe_dir.join(PORTABLE_MARKER).is_file()
}

/// The executable's own directory, or the temp dir when it cannot be found
/// (a build that has not been linked yet).
fn current_exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .unwrap_or_else(|| std::env::temp_dir())
}

/// The resolved location for this process. Reads the environment and the
/// real executable, but never creates anything on disk.
pub fn location() -> DataLocation {
    let args: Vec<String> = std::env::args().collect();
    let appdata = std::env::var("APPDATA").ok().map(PathBuf::from);
    resolve_data_dir(
        &current_exe_dir(),
        &args,
        std::env::var("ZERO_DATA_DIR").ok().as_deref(),
        appdata.as_deref(),
    )
}

/// The per-user data folder for this process, creating it on first use.
pub fn data_dir() -> PathBuf {
    let dir = location().dir;
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Where portable mode keeps its data, or `None` when portable mode is off.
///
/// Only callers that need to know which mode is active should ask this;
/// everything else just uses `data_dir`.
pub fn portable_root() -> Option<PathBuf> {
    let loc = location();
    if loc.portable() {
        Some(loc.dir)
    } else {
        None
    }
}

/// A one-line description of where data is going, for the settings page and
/// for verification runs.
pub fn data_dir_label() -> String {
    let loc = location();
    format!("{}：{}", loc.mode, loc.dir.to_string_lossy())
}

fn prefs_path() -> PathBuf {
    data_dir().join("prefs.json")
}

/// Load preferences. Any failure (missing file, corrupt JSON, unreadable
/// path) yields the defaults; the user must never be blocked by a settings
/// file.
pub fn load() -> Prefs {
    let path = prefs_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => Prefs::default(),
    }
}

fn persist(prefs: &Prefs) {
    let path = prefs_path();
    if let Ok(text) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(path, text);
    }
}

/// Remember the active theme. Silently ignored on write failure: the theme
/// still applies for this session, it just may not survive a restart.
pub fn set_theme(id: &str) {
    let mut prefs = load();
    prefs.theme = id.to_string();
    persist(&prefs);
}

/// Remember (or clear, with an empty string) the version the user skipped.
pub fn set_skipped_version(version: &str) {
    let mut prefs = load();
    prefs.skipped_version = version.to_string();
    persist(&prefs);
}

/// Remember whether updates should be checked automatically on startup.
pub fn set_auto_update(enabled: bool) {
    let mut prefs = load();
    prefs.auto_update = enabled;
    persist(&prefs);
}
/// Remember that the first-run guide has been seen. Written once, on finish
/// or dismiss, so the guide never comes back on its own.
pub fn set_guide_done(done: bool) {
    let mut prefs = load();
    prefs.guide_done = done;
    persist(&prefs);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_prefs_keep_auto_update_on() {
        let old: Prefs = serde_json::from_str(r#"{"theme":"neon"}"#).unwrap();
        assert_eq!(old.theme, "neon");
        assert!(old.auto_update, "缺失字段必须默认为开启");
        assert!(old.skipped_version.is_empty());
        assert!(!old.guide_done, "老设置里没有向导字段，应当当作没看过");
    }

    #[test]
    fn guide_done_survives_round_trip() {
        let text = serde_json::to_string(&Prefs {
            theme: String::new(),
            skipped_version: String::new(),
            auto_update: true,
            guide_done: true,
        })
        .unwrap();
        let back: Prefs = serde_json::from_str(&text).unwrap();
        assert!(back.guide_done);
    }

    #[test]
    fn skipped_version_survives_round_trip() {
        let text = serde_json::to_string(&Prefs {
            theme: "ice".into(),
            skipped_version: "1.3.0".into(),
            auto_update: false,
            guide_done: true,
        })
        .unwrap();
        let back: Prefs = serde_json::from_str(&text).unwrap();
        assert_eq!(back.skipped_version, "1.3.0");
        assert!(!back.auto_update);
    }
}
