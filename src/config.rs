use crate::sprache::{setzen, tr, Sprache};
use crate::trf;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Jellyfin oder Emby (gleiche API-Familie)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct MbConfig {
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub password: String,
    /// Optional statt Passwort: API-Schlüssel aus dem Dashboard
    pub api_key: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PlexConfig {
    pub enabled: bool,
    /// z. B. http://192.168.1.10:32400
    pub url: String,
    pub token: String,
    /// Name der Musikbibliothek (leer = erste Musikbibliothek)
    pub library: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SubsonicConfig {
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub password: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct SystemConfig {
    pub enabled: bool,
    /// Nur diese App verwenden (Teil der App-ID, z. B. "spotify"); leer = was Windows als aktuell meldet
    pub app_filter: String,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self { enabled: cfg!(windows), app_filter: String::new() }
    }
}

/// Automatisches Stummschalten in OBS über obs-websocket (OBS 28+)
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct ObsConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub password: String,
    /// OBS-Quellen, die bei Musikserver-Wiedergabe hörbar sind (die Player-Browserquelle)
    pub server_sources: Vec<String>,
    /// OBS-Quellen, die bei Windows-Medien hörbar sind (Anwendungsaudioaufnahmen)
    pub app_sources: Vec<String>,
    /// Audioüberwachung (Monitoring) mit umschalten: aktive Quellen „Überwachen und ausgeben“, inaktive „Überwachung aus“
    pub switch_monitoring: bool,
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self { enabled: false, host: "127.0.0.1".into(), port: 4455, password: String::new(), server_sources: vec![], app_sources: vec![], switch_monitoring: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct RequestConfig {
    pub enabled: bool,
    /// Max. offene Wünsche pro Zuschauer in der Warteschlange (0 = unbegrenzt)
    pub max_per_user: u32,
    /// Max. Länge eines Wunschtitels in Minuten (0 = unbegrenzt)
    pub max_minutes: u32,
    /// Max. offene Wünsche insgesamt (0 = unbegrenzt)
    pub max_total: u32,
    /// Gesperrte Begriffe (Titel, Künstler oder Album enthält …)
    pub blocklist: Vec<String>,
    /// Optionaler Schlüssel, der in der URL mitgeschickt werden muss (&token=…)
    pub token: String,
}

impl Default for RequestConfig {
    fn default() -> Self {
        Self { enabled: true, max_per_user: 2, max_minutes: 8, max_total: 0, blocklist: vec![], token: String::new() }
    }
}

/// Verbindung zum Simulat-Streamer (freiwillig)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ServerConfig {
    pub enabled: bool,
    /// z. B. ws://192.168.1.20:8080/u/name
    pub url: String,
    /// Overlay-Passwort des Servers
    pub password: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// Adresse, an die der lokale Server gebunden wird ("0.0.0.0" = auch vom Handy im WLAN erreichbar)
    pub bind: String,
    pub port: u16,
    /// Aktive Quelle: jellyfin | emby | plex | subsonic | system
    pub active_source: String,
    /// Sprache von Programm, Steuerung, Overlay und Chat-Antworten: auto | de | en
    pub language: Sprache,
    pub volume: f64,
    /// Maximale Bitrate (kbit/s) – höhere Dateien werden zu MP3 transkodiert
    pub max_bitrate_kbps: u32,
    /// Datei mit „Interpret – Titel“ für eine OBS-Textquelle (leer = aus)
    pub nowplaying_file: String,
    pub device_id: String,

    // Alte Felder aus v0.0.1/0.0.2 (nur lesen, werden nach [jellyfin] übernommen)
    #[serde(skip_serializing)]
    pub jellyfin_url: Option<String>,
    #[serde(skip_serializing)]
    pub username: Option<String>,
    #[serde(skip_serializing)]
    pub password: Option<String>,
    #[serde(skip_serializing)]
    pub api_key: Option<String>,

    pub jellyfin: MbConfig,
    pub emby: MbConfig,
    pub plex: PlexConfig,
    pub subsonic: SubsonicConfig,
    pub system: SystemConfig,
    pub requests: RequestConfig,
    pub obs: ObsConfig,
    pub server: ServerConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1".into(),
            port: 8787,
            active_source: "jellyfin".into(),
            language: Sprache::Auto,
            volume: 0.5,
            max_bitrate_kbps: 320,
            nowplaying_file: "nowplaying.txt".into(),
            device_id: uuid::Uuid::new_v4().simple().to_string(),
            jellyfin_url: None,
            username: None,
            password: None,
            api_key: None,
            jellyfin: MbConfig { enabled: true, ..Default::default() },
            emby: MbConfig::default(),
            plex: PlexConfig::default(),
            subsonic: SubsonicConfig::default(),
            system: SystemConfig::default(),
            requests: RequestConfig::default(),
            obs: ObsConfig::default(),
            server: ServerConfig::default(),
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

pub const SOURCES: [(&str, &str); 5] = [
    ("jellyfin", "Jellyfin"),
    ("emby", "Emby"),
    ("plex", "Plex"),
    ("subsonic", "Navidrome / Subsonic"),
    ("system", "Windows-Medien"),
];

pub fn source_name(key: &str) -> &'static str {
    SOURCES.iter().find(|(k, _)| *k == key).map(|(k, n)| if *k == "system" { tr("Windows-Medien", "Windows media") } else { n }).unwrap_or(tr("Unbekannt", "Unknown"))
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        let mut cfg = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| match toml::from_str::<Config>(&s) {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("{}", trf!("config.toml fehlerhaft ({e}) – verwende Standardwerte", "config.toml is invalid ({e}) – using default values"));
                    None
                }
            })
            .unwrap_or_default();
        cfg.migrate();
        setzen(cfg.language);
        cfg.save(); // legt Datei an bzw. ergänzt neue Felder
        cfg
    }

    fn migrate(&mut self) {
        if let Some(url) = self.jellyfin_url.take() {
            if self.jellyfin.url.is_empty() && !url.is_empty() {
                self.jellyfin.url = url;
                self.jellyfin.enabled = true;
                self.jellyfin.username = self.username.take().unwrap_or_default();
                self.jellyfin.password = self.password.take().unwrap_or_default();
                self.jellyfin.api_key = self.api_key.take().unwrap_or_default();
            }
        }
        self.username = None;
        self.password = None;
        self.api_key = None;
        if !SOURCES.iter().any(|(k, _)| *k == self.active_source) {
            self.active_source = "jellyfin".into();
        }
    }

    pub fn save(&self) {
        let text = format!(
            "# Jellyfin Stream Music – Einstellungen (auch über die Steuerseite änderbar)\n{}",
            toml::to_string_pretty(self).unwrap_or_default()
        );
        if let Err(e) = std::fs::write(config_path(), text) {
            eprintln!("{}", trf!("Konnte config.toml nicht speichern: {e}", "Could not save config.toml: {e}"));
        }
    }

    /// Ist die Quelle aktiviert und ausreichend ausgefüllt?
    pub fn source_ready(&self, key: &str) -> bool {
        match key {
            "jellyfin" => mb_ready(&self.jellyfin),
            "emby" => mb_ready(&self.emby),
            "plex" => self.plex.enabled && !self.plex.url.trim().is_empty() && !self.plex.token.trim().is_empty(),
            "subsonic" => {
                self.subsonic.enabled && !self.subsonic.url.trim().is_empty() && !self.subsonic.username.trim().is_empty()
            }
            "system" => self.system.enabled && cfg!(windows),
            _ => false,
        }
    }

    pub fn source_enabled(&self, key: &str) -> bool {
        match key {
            "jellyfin" => self.jellyfin.enabled,
            "emby" => self.emby.enabled,
            "plex" => self.plex.enabled,
            "subsonic" => self.subsonic.enabled,
            "system" => self.system.enabled && cfg!(windows),
            _ => false,
        }
    }

    pub fn is_configured(&self) -> bool {
        SOURCES.iter().any(|(k, _)| *k != "system" && self.source_ready(k))
    }
}

fn mb_ready(c: &MbConfig) -> bool {
    c.enabled && !c.url.trim().is_empty() && (!c.api_key.trim().is_empty() || !c.username.trim().is_empty())
}
