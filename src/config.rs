//! Persistent storage: profiles, settings and service credentials.
//!
//! Differences to ConsoleDeck:
//! * Data lives in `%APPDATA%\RustDeck` instead of next to the executable
//!   (the exe folder is not writable for every install location).
//! * Profile names are validated, so a name like `a/b` or `CON` can no longer
//!   escape the profile folder or produce an unusable file.
//! * Writes are atomic (temp file + rename) – a crash can't leave a half
//!   written profile behind.
//! * A corrupt profile is backed up and replaced instead of crashing the app.
//! * Secrets (Discord client secret / tokens, HA token) are encrypted with
//!   Windows DPAPI instead of being stored in plain text.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context as _, Result, anyhow, bail};

use crate::model::{AppSettings, BUTTON_COUNT, ButtonAction, DiscordAuth, HaAuth, Profile};
use crate::secure;

pub const DEFAULT_PROFILE: &str = "Standard";

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn open() -> Result<Self> {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok()?.parent().map(Path::to_path_buf))
            .ok_or_else(|| anyhow!("kein Datenverzeichnis gefunden"))?;
        let dir = base.join("RustDeck");
        let first_run = !dir.exists();
        fs::create_dir_all(dir.join("profiles"))?;
        let store = Store { dir };
        if first_run {
            store.import_consoledeck();
        }
        if store.list_profiles().is_empty() {
            store.save_profile(DEFAULT_PROFILE, &Profile::default())?;
        }
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn profiles_dir(&self) -> PathBuf {
        self.dir.join("profiles")
    }

    fn profile_path(&self, name: &str) -> PathBuf {
        self.profiles_dir().join(format!("{name}.json"))
    }

    // ── Import ──────────────────────────────────────────────────────────────

    /// One-time import of an existing ConsoleDeck installation.
    fn import_consoledeck(&self) {
        let mut candidates = Vec::new();
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join("ConsoleDeck"));
        }
        let Some(src) = candidates.into_iter().find(|p| p.join("profiles").is_dir()) else {
            return;
        };
        if let Ok(entries) = fs::read_dir(src.join("profiles")) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
                if path.extension().is_some_and(|e| e == "json") && validate_profile_name(stem).is_ok() {
                    let _ = fs::copy(&path, self.profile_path(stem));
                }
            }
        }
        if let Ok(text) = fs::read_to_string(src.join("discord_auth.json")) {
            if let Ok(auth) = serde_json::from_str::<DiscordAuth>(&text) {
                let _ = self.save_discord(&auth);
            }
        }
        if let Ok(text) = fs::read_to_string(src.join("ha_auth.json")) {
            if let Ok(auth) = serde_json::from_str::<HaAuth>(&text) {
                let _ = self.save_ha(&auth);
            }
        }
        if let Ok(active) = fs::read_to_string(src.join("active_profile.txt")) {
            let mut s = self.load_settings();
            s.active_profile = active.trim().to_string();
            let _ = self.save_settings(&s);
        }
        log::info!("ConsoleDeck-Daten aus {} importiert", src.display());
    }

    // ── Profiles ────────────────────────────────────────────────────────────

    pub fn list_profiles(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.profiles_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                (p.extension()? == "json").then(|| p.file_stem()?.to_str().map(str::to_string))?
            })
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names
    }

    pub fn profile_exists(&self, name: &str) -> bool {
        self.profile_path(name).is_file()
    }

    pub fn load_profile(&self, name: &str) -> Profile {
        let path = self.profile_path(name);
        let Ok(text) = fs::read_to_string(&path) else {
            return Profile::default();
        };
        match serde_json::from_str::<BTreeMap<String, ButtonAction>>(&text) {
            Ok(map) => {
                let mut profile = Profile::default();
                for (i, slot) in profile.iter_mut().enumerate() {
                    if let Some(a) = map.get(&button_key(i)) {
                        *slot = a.clone();
                    }
                }
                profile
            }
            Err(err) => {
                log::warn!("Profil {name} ist beschädigt ({err}), lege Sicherung an");
                let _ = fs::rename(&path, path.with_extension("json.broken"));
                let profile = Profile::default();
                let _ = self.save_profile(name, &profile);
                profile
            }
        }
    }

    pub fn save_profile(&self, name: &str, profile: &Profile) -> Result<()> {
        let map: BTreeMap<String, &ButtonAction> =
            profile.iter().enumerate().map(|(i, a)| (button_key(i), a)).collect();
        write_atomic(&self.profile_path(name), &serde_json::to_vec_pretty(&map)?)
    }

    pub fn profile_mtime(&self, name: &str) -> Option<SystemTime> {
        fs::metadata(self.profile_path(name)).and_then(|m| m.modified()).ok()
    }

    pub fn create_profile(&self, name: &str) -> Result<String> {
        let name = validate_profile_name(name).map_err(|e| anyhow!(e))?;
        if self.name_taken(&name, None) {
            bail!("Ein Profil namens „{name}“ existiert bereits");
        }
        self.save_profile(&name, &Profile::default())?;
        Ok(name)
    }

    pub fn rename_profile(&self, old: &str, new: &str) -> Result<String> {
        let new = validate_profile_name(new).map_err(|e| anyhow!(e))?;
        if new == old {
            return Ok(new);
        }
        if self.name_taken(&new, Some(old)) {
            bail!("Ein Profil namens „{new}“ existiert bereits");
        }
        fs::rename(self.profile_path(old), self.profile_path(&new))
            .context("Profil konnte nicht umbenannt werden")?;
        Ok(new)
    }

    pub fn delete_profile(&self, name: &str) -> Result<()> {
        if self.list_profiles().len() <= 1 {
            bail!("Das letzte Profil kann nicht gelöscht werden");
        }
        fs::remove_file(self.profile_path(name)).context("Profil konnte nicht gelöscht werden")
    }

    /// Windows file names are case-insensitive; compare accordingly.
    fn name_taken(&self, name: &str, except: Option<&str>) -> bool {
        self.list_profiles().iter().any(|p| {
            p.eq_ignore_ascii_case(name) && except.is_none_or(|e| !p.eq_ignore_ascii_case(e))
        })
    }

    // ── Settings ────────────────────────────────────────────────────────────

    pub fn load_settings(&self) -> AppSettings {
        read_json(&self.dir.join("settings.json")).unwrap_or_default()
    }

    pub fn save_settings(&self, s: &AppSettings) -> Result<()> {
        write_atomic(&self.dir.join("settings.json"), &serde_json::to_vec_pretty(s)?)
    }

    // ── Credentials ─────────────────────────────────────────────────────────

    pub fn load_discord(&self) -> DiscordAuth {
        let mut a: DiscordAuth = read_json(&self.dir.join("discord_auth.json")).unwrap_or_default();
        a.client_secret = secure::reveal(&a.client_secret);
        a.access_token = a.access_token.map(|t| secure::reveal(&t)).filter(|t| !t.is_empty());
        a.refresh_token = a.refresh_token.map(|t| secure::reveal(&t)).filter(|t| !t.is_empty());
        a
    }

    pub fn save_discord(&self, a: &DiscordAuth) -> Result<()> {
        let stored = DiscordAuth {
            client_id: a.client_id.clone(),
            client_secret: secure::protect(&a.client_secret),
            access_token: a.access_token.as_deref().map(secure::protect),
            refresh_token: a.refresh_token.as_deref().map(secure::protect),
        };
        write_atomic(&self.dir.join("discord_auth.json"), &serde_json::to_vec_pretty(&stored)?)
    }

    pub fn load_ha(&self) -> HaAuth {
        let mut a: HaAuth = read_json(&self.dir.join("ha_auth.json")).unwrap_or_default();
        a.token = secure::reveal(&a.token);
        a
    }

    pub fn save_ha(&self, a: &HaAuth) -> Result<()> {
        let stored = HaAuth { url: a.url.clone(), token: secure::protect(&a.token) };
        write_atomic(&self.dir.join("ha_auth.json"), &serde_json::to_vec_pretty(&stored)?)
    }
}

pub fn button_key(index: usize) -> String {
    debug_assert!(index < BUTTON_COUNT);
    format!("BUTTON_{}", index + 1)
}

/// Returns the cleaned name or a user facing error message.
pub fn validate_profile_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Der Name darf nicht leer sein".into());
    }
    if name.chars().count() > 40 {
        return Err("Der Name ist zu lang (max. 40 Zeichen)".into());
    }
    if let Some(c) = name.chars().find(|c| r#"<>:"/\|?*"#.contains(*c) || c.is_control()) {
        return Err(format!("Das Zeichen „{c}“ ist nicht erlaubt"));
    }
    if name.ends_with('.') {
        return Err("Der Name darf nicht mit einem Punkt enden".into());
    }
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name)) {
        return Err("Dieser Name ist unter Windows reserviert".into());
    }
    Ok(name.to_string())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    match serde_json::from_str(&text) {
        Ok(v) => Some(v),
        Err(err) => {
            log::warn!("{} konnte nicht gelesen werden: {err}", path.display());
            None
        }
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data).with_context(|| format!("{} schreiben", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("{} ersetzen", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names() {
        assert!(validate_profile_name("Gaming").is_ok());
        assert_eq!(validate_profile_name("  Work ").unwrap(), "Work");
        assert!(validate_profile_name("").is_err());
        assert!(validate_profile_name("a/b").is_err());
        assert!(validate_profile_name("..\\x").is_err());
        assert!(validate_profile_name("con").is_err());
        assert!(validate_profile_name("name.").is_err());
    }
}
