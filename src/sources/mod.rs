//! Musikquellen mit Bibliothek: Jellyfin, Emby, Plex, Navidrome/Subsonic.
//! Alle liefern dieselben Datentypen, damit Steuerung, Warteschlange und Overlay quellenunabhängig sind.

pub mod mediabrowser;
pub mod plex;
pub mod subsonic;

use crate::trf;
use anyhow::{bail, Result};
use axum::http::HeaderValue;
use serde::Serialize;

use crate::config::Config;

/// Titel in der Warteschlange
#[derive(Serialize, Clone, Debug)]
pub struct Track {
    pub source: String,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    /// URL-Pfad zum Cover (z. B. /img/plex/123)
    pub image: Option<String>,
    /// URL-Pfad zum Audio (z. B. /stream/plex/123)
    pub stream: String,
    /// Twitch-Name bei Songwünschen
    pub requested_by: Option<String>,
}

impl Track {
    pub fn new(
        source: &str,
        id: &str,
        title: String,
        artist: String,
        album: String,
        duration: f64,
        image_id: Option<String>,
    ) -> Self {
        Track {
            source: source.into(),
            id: id.into(),
            title,
            artist,
            album,
            duration,
            image: image_id.filter(|i| !i.is_empty()).map(|i| format!("/img/{source}/{}", enc(&i))),
            stream: format!("/stream/{source}/{}", enc(id)),
            requested_by: None,
        }
    }
}

/// Eintrag in Such- und Bibliothekslisten
#[derive(Serialize, Clone, Debug)]
pub struct BrowseItem {
    pub id: String,
    /// Audio | MusicAlbum | MusicArtist | Playlist
    pub kind: String,
    pub name: String,
    pub subtitle: String,
    pub image: Option<String>,
    pub duration: f64,
}

impl BrowseItem {
    pub fn new(source: &str, id: &str, kind: &str, name: String, subtitle: String, image_id: Option<String>, duration: f64) -> Self {
        BrowseItem {
            id: id.into(),
            kind: kind.into(),
            name,
            subtitle,
            image: image_id.filter(|i| !i.is_empty()).map(|i| format!("/img/{source}/{}", enc(&i))),
            duration,
        }
    }

    pub fn from_track(t: &Track) -> Self {
        let subtitle = if t.album.is_empty() { t.artist.clone() } else { format!("{} · {}", t.artist, t.album) };
        BrowseItem {
            id: t.id.clone(),
            kind: "Audio".into(),
            name: t.title.clone(),
            subtitle,
            image: t.image.clone(),
            duration: t.duration,
        }
    }
}

pub fn subtitle_album(artist: &str, year: Option<i64>) -> String {
    match year {
        Some(y) if y > 0 && !artist.is_empty() => format!("{artist} · {y}"),
        Some(y) if y > 0 => y.to_string(),
        _ => artist.to_string(),
    }
}

/// Prozent-Kodierung für Pfadsegmente und Query-Werte
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Container, die der Chromium in OBS sicher direkt abspielt
pub const BROWSER_FORMATS: [&str; 8] = ["mp3", "flac", "ogg", "oga", "opus", "webm", "wav", "mpeg"];

pub struct Caps {
    pub mix: bool,
}

#[derive(Clone)]
pub enum Backend {
    MediaBrowser(mediabrowser::Session),
    Plex(plex::Session),
    Subsonic(subsonic::Session),
}

pub async fn connect(http: &reqwest::Client, cfg: &Config, key: &str) -> Result<Backend> {
    Ok(match key {
        "jellyfin" => Backend::MediaBrowser(mediabrowser::connect(http, &cfg.jellyfin, mediabrowser::Flavor::Jellyfin, &cfg.device_id).await?),
        "emby" => Backend::MediaBrowser(mediabrowser::connect(http, &cfg.emby, mediabrowser::Flavor::Emby, &cfg.device_id).await?),
        "plex" => Backend::Plex(plex::connect(http, &cfg.plex, &cfg.device_id).await?),
        "subsonic" => Backend::Subsonic(subsonic::connect(http, &cfg.subsonic).await?),
        "system" => bail!("{}", trf!("Windows-Medien hat keine Bibliothek", "Windows media has no library")),
        _ => bail!("{}", trf!("Unbekannte Quelle „{key}“", "Unknown source “{key}”")),
    })
}

impl Backend {
    pub fn caps(&self) -> Caps {
        match self {
            Backend::MediaBrowser(_) => Caps { mix: true },
            Backend::Plex(_) => Caps { mix: false },
            Backend::Subsonic(_) => Caps { mix: true },
        }
    }

    /// view: albums | recent | artists | playlists | search
    pub async fn browse(&self, http: &reqwest::Client, view: &str, q: &str, start: u32) -> Result<(Vec<BrowseItem>, i64)> {
        match self {
            Backend::MediaBrowser(s) => s.browse(http, view, q, start).await,
            Backend::Plex(s) => s.browse(http, view, q, start).await,
            Backend::Subsonic(s) => s.browse(http, view, q, start).await,
        }
    }

    /// kind: Audio | MusicAlbum | MusicArtist | Playlist | mix | random
    pub async fn resolve(&self, http: &reqwest::Client, kind: &str, id: &str) -> Result<Vec<Track>> {
        match self {
            Backend::MediaBrowser(s) => s.resolve(http, kind, id).await,
            Backend::Plex(s) => s.resolve(http, kind, id).await,
            Backend::Subsonic(s) => s.resolve(http, kind, id).await,
        }
    }

    /// Nur Titel suchen (für Songwünsche)
    pub async fn search_tracks(&self, http: &reqwest::Client, q: &str) -> Result<Vec<Track>> {
        match self {
            Backend::MediaBrowser(s) => s.search_tracks(http, q).await,
            Backend::Plex(s) => s.search_tracks(http, q).await,
            Backend::Subsonic(s) => s.search_tracks(http, q).await,
        }
    }

    pub async fn stream(&self, http: &reqwest::Client, id: &str, range: Option<HeaderValue>, bitrate_kbps: u32) -> Result<reqwest::Response> {
        match self {
            Backend::MediaBrowser(s) => s.stream(http, id, range, bitrate_kbps).await,
            Backend::Plex(s) => s.stream(http, id, range, bitrate_kbps).await,
            Backend::Subsonic(s) => s.stream(http, id, range, bitrate_kbps).await,
        }
    }

    pub async fn image(&self, http: &reqwest::Client, id: &str) -> Result<reqwest::Response> {
        match self {
            Backend::MediaBrowser(s) => s.image(http, id).await,
            Backend::Plex(s) => s.image(http, id).await,
            Backend::Subsonic(s) => s.image(http, id).await,
        }
    }
}
