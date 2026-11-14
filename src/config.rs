use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Adresse, an die der lokale Server gebunden wird ("0.0.0.0" = auch vom Handy im WLAN erreichbar)
    pub bind: String,
    pub port: u16,
    pub jellyfin_url: String,
    pub username: String,
    pub password: String,
    /// Optional statt Passwort: API-Schlüssel aus dem Jellyfin-Dashboard
    pub api_key: String,
    pub volume: f64,
    /// Maximale Bitrate (kbit/s) – höhere Dateien transkodiert Jellyfin auf MP3
    pub max_bitrate_kbps: u32,
    /// Datei mit „Interpret – Titel“ für eine OBS-Textquelle (leer = aus)
    pub nowplaying_file: String,
    pub device_id: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            port: 8787,
            jellyfin_url: String::new(),
            username: String::new(),
            password: String::new(),
            api_key: String::new(),
            volume: 0.5,
            max_bitrate_kbps: 320,
            nowplaying_file: "nowplaying.txt".into(),
            device_id: uuid::Uuid::new_v4().simple().to_string(),
        }
    }
}

pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let cfg = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| match toml::from_str::<Config>(&s) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("config.toml fehlerhaft ({e}) – verwende Standardwerte");
                    None
                }
            })
            .unwrap_or_default();
        cfg.save(); // legt Datei an bzw. ergänzt neue Felder
        cfg
    }

    pub fn save(&self) {
        let text = format!(
            "# Jellyfin Stream Music – Einstellungen (auch über die Steuerseite änderbar)\n{}",
            toml::to_string_pretty(self).unwrap_or_default()
        );
        if let Err(e) = std::fs::write(config_path(), text) {
            eprintln!("Konnte config.toml nicht speichern: {e}");
        }
    }

    pub fn is_configured(&self) -> bool {
        !self.jellyfin_url.trim().is_empty()
            && (!self.api_key.trim().is_empty() || !self.username.trim().is_empty())
    }
}
