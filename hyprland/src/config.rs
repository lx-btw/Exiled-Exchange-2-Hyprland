//! XDG paths and config loading.
//!
//! Reads/writes the same `config.json` the upstream renderer edits via
//! `CLIENT->MAIN::save-config` (`~/.config/exiled-exchange-2/apt-data/config.json`
//! — Electron's `app.getPath("userData")` resolves to `$XDG_CONFIG_HOME` or
//! `~/.config`, joined with `package.json`'s `name: "exiled-exchange-2"`),
//! so a rebind in-app takes effect without restarting this process. Ported
//! directly from upstream's `main/src/host-files/ConfigStore.ts` — same
//! path, same `isTemporary` behavior (see `save()`).
//!
use std::io;
use std::path::PathBuf;

/// The `apt-data` folder itself (not `config.json`'s full path) — also
/// what `tray.rs`'s "Open Config Folder" opens, same target upstream's
/// `AppTray.ts` uses (`path.join(app.getPath("userData"), "apt-data")`).
pub fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").expect("HOME must be set");
            PathBuf::from(home).join(".config")
        });
    base.join("exiled-exchange-2").join("apt-data")
}

/// `overlayKey` from the saved config (renderer default: "Shift + Space").
pub async fn overlay_key() -> String {
    ConfigStore::new()
        .load()
        .await
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
        .and_then(|v| v.get("overlayKey")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "Shift + Space".to_string())
}

/// Tracks the same one quirk upstream's `ConfigStore` has: once a temporary
/// save happens, every subsequent save (temporary or not) goes to a
/// `.tmp`-suffixed sibling path instead of the real config file, for the
/// rest of the process's life. This is how upstream avoids clobbering a
/// user's real config when it decides to save a temporary repaired-default
/// config (e.g. after a parse failure) — once that's happened, nothing
/// this process does should touch the original file again.
pub struct ConfigStore {
    path: PathBuf,
    is_tmp: bool,
}

impl ConfigStore {
    pub fn new() -> Self {
        Self {
            path: config_dir().join("config.json"),
            is_tmp: false,
        }
    }

    /// Async via `spawn_blocking`, not a plain sync call — this is invoked
    /// while holding `state::Overlay`'s shared lock (from `server.rs`'s
    /// `/config` handler, which the renderer's bootstrap blocks on and
    /// re-fires on every reload), so a blocking disk read here would tie up
    /// a tokio worker thread — and everything else sharing that lock —
    /// for the syscall's duration.
    pub async fn load(&self) -> Option<String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || std::fs::read_to_string(path).ok())
            .await
            .unwrap_or(None)
    }

    pub async fn save(&mut self, contents: &str, is_temporary: bool) -> io::Result<()> {
        if is_temporary && !self.is_tmp {
            let mut path = self.path.clone().into_os_string();
            path.push(".tmp");
            self.path = path.into();
            self.is_tmp = true;
        }

        let path = self.path.clone();
        let contents = contents.to_string();
        tokio::task::spawn_blocking(move || {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, contents)
        })
        .await
        .unwrap_or_else(|join_err| Err(io::Error::other(join_err)))
    }
}

impl Default for ConfigStore {
    fn default() -> Self {
        Self::new()
    }
}
