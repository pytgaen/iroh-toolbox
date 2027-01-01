//! Persistent non-secret GUI preferences (`gui.toml` next to the machine identity).
//!
//! Stores only the last destination folder and window size. Damaged or missing
//! files are silently ignored. Toolkit-free (no Rune imports).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub const SETTINGS_FILE_NAME: &str = "gui.toml";
const MIN_WIDTH: f32 = 480.0;
const MIN_HEIGHT: f32 = 420.0;
const MAX_DIMENSION: f32 = 16_384.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GuiSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_destination: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
}

impl GuiSettings {
    /// Returns a sanitized copy with invalid dimensions or empty paths stripped.
    pub fn sanitized(mut self) -> Self {
        if self
            .last_destination
            .as_ref()
            .is_some_and(|p| p.as_os_str().is_empty())
        {
            self.last_destination = None;
        }
        self.window_size = self.window_size.and_then(|[w, h]| {
            if w.is_finite() && h.is_finite() && w >= MIN_WIDTH && h >= MIN_HEIGHT {
                Some([w.min(MAX_DIMENSION), h.min(MAX_DIMENSION)])
            } else {
                None
            }
        });
        self
    }
}

/// Returns `config_dir/gui.toml`.
pub fn settings_path(config_dir: &Path) -> PathBuf {
    config_dir.join(SETTINGS_FILE_NAME)
}

/// Reads `gui.toml` from `path`; silently falls back to defaults if missing or damaged.
pub fn load_from(path: &Path) -> GuiSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return GuiSettings::default();
    };
    let Ok(parsed) = toml::from_str::<GuiSettings>(&raw) else {
        return GuiSettings::default();
    };
    parsed.sanitized()
}

/// Best-effort atomic write of `gui.toml` (never stores secrets; ignores I/O failures).
pub fn save_to(path: &Path, settings: &GuiSettings) {
    let clean = settings.clone().sanitized();
    let Ok(encoded) = toml::to_string_pretty(&clean) else {
        return;
    };
    if let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return;
    }
    let mut created = None;
    for _ in 0..8 {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!("{SETTINGS_FILE_NAME}.tmp.{}.{seq}", std::process::id());
        let tmp_path = path.with_file_name(tmp_name);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        if let Ok(file) = opts.open(&tmp_path) {
            created = Some((tmp_path, file));
            break;
        }
    }
    let Some((tmp_path, mut file)) = created else {
        return;
    };
    if file.write_all(encoded.as_bytes()).is_err() || file.sync_all().is_err() {
        let _ = fs::remove_file(&tmp_path);
        return;
    }
    drop(file);
    if fs::rename(&tmp_path, path).is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
}

/// Returns the user's `Downloads` folder if it exists and is a directory; otherwise `None`.
pub fn default_downloads_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DOWNLOAD_DIR")
        && !xdg.is_empty()
    {
        let path = PathBuf::from(xdg);
        if path.is_dir() {
            return Some(path);
        }
    }
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE")
    } else {
        std::env::var_os("HOME")
    };
    let home = PathBuf::from(home?);
    // Linux desktops translate the folder name (`~/Téléchargements`) and record it here.
    if cfg!(all(unix, not(target_os = "macos"))) {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        if let Ok(text) = fs::read_to_string(config.join("user-dirs.dirs"))
            && let Some(path) = parse_user_dirs_download(&text, &home)
            && path.is_dir()
        {
            return Some(path);
        }
    }
    let candidate = home.join("Downloads");
    candidate.is_dir().then_some(candidate)
}

/// Reads `XDG_DOWNLOAD_DIR` from the text of `user-dirs.dirs`, whose values are
/// `"$HOME/relative"` or `"/absolute"` in shell quoting. The home folder itself
/// means the entry is disabled.
fn parse_user_dirs_download(text: &str, home: &Path) -> Option<PathBuf> {
    let value = text.lines().rev().find_map(|line| {
        line.trim()
            .strip_prefix("XDG_DOWNLOAD_DIR=")?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')
    })?;
    let mut plain = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        plain.push(if c == '\\' { chars.next()? } else { c });
    }
    let path = match plain.strip_prefix("$HOME/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(plain),
    };
    (path.is_absolute() && path != home).then_some(path)
}

/// Picks the initial proposed destination folder: saved `last_destination` if it still exists,
/// otherwise the user's `Downloads` folder if it exists, otherwise `None` (prompt the user).
pub fn initial_destination(settings: &GuiSettings) -> Option<PathBuf> {
    if let Some(saved) = &settings.last_destination
        && saved.is_dir()
    {
        return Some(saved.clone());
    }
    default_downloads_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_save_and_load_sanitizes_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_path(dir.path());
        assert_eq!(load_from(&path), GuiSettings::default());

        let dest = dir.path().join("out");
        fs::create_dir(&dest).unwrap();
        let settings = GuiSettings {
            last_destination: Some(dest.clone()),
            window_size: Some([800.0, 620.0]),
        };
        save_to(&path, &settings);
        assert_eq!(load_from(&path), settings);
        assert_eq!(initial_destination(&settings), Some(dest));
    }

    // XDG user-dirs.dirs is Linux-only and stores POSIX absolute paths.
    #[cfg(unix)]
    #[test]
    fn translated_download_folder_is_read_from_user_dirs() {
        let home = Path::new("/home/me");
        let parse = |text: &str| parse_user_dirs_download(text, home);
        assert_eq!(
            parse(
                "# comment\nXDG_DESKTOP_DIR=\"$HOME/Bureau\"\nXDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\n"
            ),
            Some(home.join("Téléchargements"))
        );
        assert_eq!(
            parse("XDG_DOWNLOAD_DIR=\"/data/My \\\"dl\\\"\""),
            Some(PathBuf::from("/data/My \"dl\""))
        );
        // Disabled, relative, unquoted or commented-out entries are ignored.
        assert_eq!(parse("XDG_DOWNLOAD_DIR=\"$HOME/\""), None);
        assert_eq!(parse("XDG_DOWNLOAD_DIR=\"downloads\""), None);
        assert_eq!(parse("XDG_DOWNLOAD_DIR=$HOME/dl"), None);
        assert_eq!(parse("#XDG_DOWNLOAD_DIR=\"$HOME/dl\""), None);
    }

    #[test]
    fn damaged_or_invalid_gui_toml_is_ignored_silently() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_path(dir.path());
        fs::write(&path, "not valid [[[ toml = ").unwrap();
        assert_eq!(load_from(&path), GuiSettings::default());

        fs::write(
            &path,
            "window_size = [100.0, 100.0]\nlast_destination = \"\"\n",
        )
        .unwrap();
        assert_eq!(load_from(&path), GuiSettings::default());
    }

    #[test]
    fn concurrent_saves_use_unique_temp_files_without_corrupting_gui_toml() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_path(dir.path());
        std::thread::scope(|s| {
            for i in 0..8 {
                let p = path.clone();
                s.spawn(move || {
                    let settings = GuiSettings {
                        last_destination: None,
                        window_size: Some([600.0 + i as f32 * 10.0, 500.0]),
                    };
                    save_to(&p, &settings);
                });
            }
        });
        let loaded = load_from(&path);
        assert!(loaded.window_size.is_some());
        let leftover_temps = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp."))
            .count();
        assert_eq!(leftover_temps, 0);
    }
}
