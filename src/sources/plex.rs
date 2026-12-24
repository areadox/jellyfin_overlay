//! Plex Media Server (Musikbibliothek) inkl. Anmeldung über plex.tv/link (PIN).

use crate::sprache::tr;
use crate::trf;
use anyhow::{anyhow, bail, Context, Result};
use axum::http::{header, HeaderValue};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;

use super::{enc, subtitle_album, BrowseItem, Track, BROWSER_FORMATS};
use crate::config::PlexConfig;

const PRODUCT: &str = "Jellyfin Stream Music";
const SRC: &str = "plex";

#[derive(Clone, Debug)]
pub struct Session {
    pub base: String,
    pub token: String,
    pub client_id: String,
    pub section: String,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Part {
    key: String,
    container: Option<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
struct Media {
    #[serde(rename = "Part")]
    part: Vec<Part>,
    container: Option<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Meta {
    rating_key: String,
    #[serde(rename = "type")]
    kind: String,
    title: String,
    parent_title: Option<String>,
    grandparent_title: Option<String>,
    original_title: Option<String>,
    parent_rating_key: Option<String>,
    year: Option<i64>,
    thumb: Option<String>,
    parent_thumb: Option<String>,
    composite: Option<String>,
    duration: Option<i64>,
    leaf_count: Option<i64>,
    #[serde(rename = "Media")]
    media: Vec<Media>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct Directory {
    key: String,
    #[serde(rename = "type")]
    kind: String,
    title: String,
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct Hub {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "Metadata")]
    metadata: Vec<Meta>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
struct Container {
    #[serde(rename = "Metadata")]
    metadata: Vec<Meta>,
    #[serde(rename = "Directory")]
    directory: Vec<Directory>,
    #[serde(rename = "Hub")]
    hub: Vec<Hub>,
    total_size: Option<i64>,
    size: Option<i64>,
}

#[derive(Deserialize)]
struct Resp {
    #[serde(rename = "MediaContainer")]
    mc: Container,
}

fn plex_headers(rb: RequestBuilder, client_id: &str, token: Option<&str>) -> RequestBuilder {
    let rb = rb
        .header("Accept", "application/json")
        .header("X-Plex-Product", PRODUCT)
        .header("X-Plex-Version", env!("CARGO_PKG_VERSION"))
        .header("X-Plex-Client-Identifier", client_id)
        .header("X-Plex-Platform", "Chrome")
        .header("X-Plex-Device-Name", "Stream-PC");
    match token {
        Some(t) => rb.header("X-Plex-Token", t),
        None => rb,
    }
}

pub async fn connect(http: &Client, cfg: &PlexConfig, client_id: &str) -> Result<Session> {
    let base = cfg.url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        bail!("{}", trf!("Keine Plex-Adresse eingetragen.", "No Plex address entered."));
    }
    if cfg.token.trim().is_empty() {
        bail!("{}", trf!("Kein Plex-Token – bitte „Mit Plex anmelden“ verwenden.", "No Plex token – please use “Sign in with Plex”."));
    }
    let token = cfg.token.trim().to_string();
    let resp = plex_headers(http.get(format!("{base}/library/sections")), client_id, Some(&token))
        .send()
        .await
        .context(tr("Plex nicht erreichbar", "Plex not reachable"))?;
    if resp.status().as_u16() == 401 {
        bail!("{}", trf!("Plex-Token wurde abgelehnt – bitte neu anmelden.", "The Plex token was rejected – please sign in again."));
    }
    let r: Resp = resp.error_for_status()?.json().await?;
    let wanted = cfg.library.trim();
    let section = r
        .mc
        .directory
        .iter()
        .filter(|d| d.kind == "artist")
        .find(|d| wanted.is_empty() || d.title.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            if wanted.is_empty() {
                anyhow!("{}", trf!("Keine Musikbibliothek auf dem Plex-Server gefunden.", "No music library found on the Plex server."))
            } else {
                anyhow!("{}", trf!("Musikbibliothek „{wanted}“ nicht gefunden.", "Music library “{wanted}” not found."))
            }
        })?;
    Ok(Session { base, token, client_id: client_id.into(), section: section.key.clone() })
}

impl Session {
    fn get(&self, http: &Client, path: &str) -> RequestBuilder {
        plex_headers(http.get(format!("{}{}", self.base, path)), &self.client_id, Some(&self.token))
    }

    async fn fetch(&self, http: &Client, path: &str, query: &[(&str, String)]) -> Result<Container> {
        let r: Resp = self.get(http, path).query(query).send().await?.error_for_status()?.json().await?;
        Ok(r.mc)
    }

    fn track(&self, m: &Meta) -> Track {
        let artist = m.original_title.clone().filter(|s| !s.is_empty()).or_else(|| m.grandparent_title.clone()).unwrap_or_default();
        let image = if m.thumb.is_some() { Some(m.rating_key.clone()) } else { m.parent_rating_key.clone() };
        Track::new(
            SRC,
            &m.rating_key,
            m.title.clone(),
            artist,
            m.parent_title.clone().unwrap_or_default(),
            m.duration.unwrap_or(0) as f64 / 1000.0,
            image,
        )
    }

    fn browse_item(&self, m: &Meta) -> Option<BrowseItem> {
        let img = if m.thumb.is_some() || m.composite.is_some() { Some(m.rating_key.clone()) } else { None };
        Some(match m.kind.as_str() {
            "track" => BrowseItem::from_track(&self.track(m)),
            "album" => BrowseItem::new(
                SRC,
                &m.rating_key,
                "MusicAlbum",
                m.title.clone(),
                subtitle_album(m.parent_title.as_deref().unwrap_or(""), m.year),
                img,
                0.0,
            ),
            "artist" => BrowseItem::new(SRC, &m.rating_key, "MusicArtist", m.title.clone(), tr("Künstler", "Artist").into(), img, 0.0),
            "playlist" => BrowseItem::new(
                SRC,
                &m.rating_key,
                "Playlist",
                m.title.clone(),
                m.leaf_count.map(|c| trf!("{c} Titel", "{c} tracks")).unwrap_or_else(|| "Playlist".into()),
                img,
                0.0,
            ),
            _ => return None,
        })
    }

    pub async fn browse(&self, http: &Client, view: &str, q: &str, start: u32) -> Result<(Vec<BrowseItem>, i64)> {
        let sec = format!("/library/sections/{}/all", self.section);
        let paging = |t: &str, sort: &str| -> Vec<(&'static str, String)> {
            vec![
                ("type", t.to_string()),
                ("sort", sort.to_string()),
                ("X-Plex-Container-Start", start.to_string()),
                ("X-Plex-Container-Size", "100".into()),
            ]
        };
        let c = match view {
            "albums" => self.fetch(http, &sec, &paging("9", "titleSort")).await?,
            "recent" => self.fetch(http, &sec, &paging("9", "addedAt:desc")).await?,
            "artists" => self.fetch(http, &sec, &paging("8", "titleSort")).await?,
            "playlists" => {
                self.fetch(
                    http,
                    "/playlists",
                    &[
                        ("playlistType", "audio".into()),
                        ("X-Plex-Container-Start", start.to_string()),
                        ("X-Plex-Container-Size", "100".into()),
                    ],
                )
                .await?
            }
            "search" => {
                let c = self
                    .fetch(http, "/hubs/search", &[("query", q.trim().to_string()), ("limit", "30".into()), ("sectionId", self.section.clone())])
                    .await?;
                let mut list = vec![];
                for hub in c.hub.iter().filter(|h| matches!(h.kind.as_str(), "artist" | "album" | "track" | "playlist")) {
                    list.extend(hub.metadata.iter().filter_map(|m| self.browse_item(m)));
                }
                let n = list.len() as i64;
                return Ok((list, n));
            }
            _ => bail!("{}", trf!("unbekannte Ansicht", "unknown view")),
        };
        let list: Vec<BrowseItem> = c.metadata.iter().filter_map(|m| self.browse_item(m)).collect();
        let total = c.total_size.or(c.size).unwrap_or(list.len() as i64);
        Ok((list, total))
    }

    pub async fn resolve(&self, http: &Client, kind: &str, id: &str) -> Result<Vec<Track>> {
        let c = match kind {
            "Audio" => self.fetch(http, &format!("/library/metadata/{id}"), &[]).await?,
            "MusicAlbum" => self.fetch(http, &format!("/library/metadata/{id}/children"), &[]).await?,
            "MusicArtist" => self.fetch(http, &format!("/library/metadata/{id}/allLeaves"), &[]).await?,
            "Playlist" => self.fetch(http, &format!("/playlists/{id}/items"), &[]).await?,
            "random" => {
                self.fetch(
                    http,
                    &format!("/library/sections/{}/all", self.section),
                    &[("type", "10".into()), ("sort", "random".into()), ("X-Plex-Container-Size", "200".into())],
                )
                .await?
            }
            "mix" => bail!("{}", trf!("Instant-Mix wird bei Plex nicht unterstützt", "Instant mix is not supported with Plex")),
            _ => bail!("{}", trf!("unbekannter Typ", "unknown type")),
        };
        Ok(c.metadata.iter().filter(|m| m.kind == "track").map(|m| self.track(m)).collect())
    }

    pub async fn search_tracks(&self, http: &Client, q: &str) -> Result<Vec<Track>> {
        let c = self
            .fetch(
                http,
                &format!("/library/sections/{}/search", self.section),
                &[("type", "10".into()), ("query", q.trim().to_string()), ("limit", "40".into())],
            )
            .await;
        let mut tracks: Vec<Track> = match c {
            Ok(c) => c.metadata.iter().filter(|m| m.kind == "track").map(|m| self.track(m)).collect(),
            Err(_) => vec![],
        };
        if tracks.is_empty() {
            // Fallback: Hub-Suche (findet auch „Interpret Titel“)
            let c = self
                .fetch(http, "/hubs/search", &[("query", q.trim().to_string()), ("limit", "40".into()), ("sectionId", self.section.clone())])
                .await?;
            for hub in c.hub.iter().filter(|h| h.kind == "track") {
                tracks.extend(hub.metadata.iter().map(|m| self.track(m)));
            }
        }
        Ok(tracks)
    }

    pub async fn stream(&self, http: &Client, id: &str, range: Option<HeaderValue>, bitrate_kbps: u32) -> Result<reqwest::Response> {
        let c = self.fetch(http, &format!("/library/metadata/{id}"), &[]).await?;
        let m = c.metadata.first().ok_or_else(|| anyhow!("{}", trf!("Titel nicht gefunden", "Track not found")))?;
        let media = m.media.first().ok_or_else(|| anyhow!("{}", trf!("Keine Mediendatei", "No media file")))?;
        let part = media.part.first().ok_or_else(|| anyhow!("{}", trf!("Keine Mediendatei", "No media file")))?;
        let container = part.container.clone().or_else(|| media.container.clone()).unwrap_or_default().to_lowercase();
        let mut req = if BROWSER_FORMATS.contains(&container.as_str()) {
            self.get(http, &part.key).query(&[("X-Plex-Token", self.token.as_str())])
        } else {
            // Nicht direkt abspielbar (z. B. ALAC/WMA) → von Plex zu MP3 transkodieren lassen
            let session = uuid::Uuid::new_v4().simple().to_string();
            self.get(http, "/music/:/transcode/universal/start.mp3").query(&[
                ("path", format!("/library/metadata/{id}")),
                ("mediaIndex", "0".into()),
                ("partIndex", "0".into()),
                ("protocol", "http".into()),
                ("directPlay", "0".into()),
                ("directStream", "0".into()),
                ("hasMDE", "1".into()),
                ("maxAudioBitrate", bitrate_kbps.to_string()),
                ("session", session),
                ("X-Plex-Token", self.token.clone()),
            ])
        };
        if let Some(r) = range {
            req = req.header(header::RANGE, r);
        }
        Ok(req.send().await?)
    }

    pub async fn image(&self, http: &Client, id: &str) -> Result<reqwest::Response> {
        let url = format!("/library/metadata/{id}/thumb");
        let r = self
            .get(http, "/photo/:/transcode")
            .query(&[
                ("width", "500"),
                ("height", "500"),
                ("minSize", "1"),
                ("upscale", "1"),
                ("url", url.as_str()),
                ("X-Plex-Token", self.token.as_str()),
            ])
            .send()
            .await?;
        if r.status().is_success() {
            return Ok(r);
        }
        Ok(self.get(http, &url).query(&[("X-Plex-Token", self.token.as_str())]).send().await?)
    }
}

// ---------------------------------------------------------------- Anmeldung über plex.tv

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub id: i64,
    pub code: String,
    #[serde(default)]
    pub auth_token: Option<String>,
}

pub async fn create_pin(http: &Client, client_id: &str) -> Result<(Pin, String)> {
    let pin: Pin = plex_headers(http.post("https://plex.tv/api/v2/pins?strong=true"), client_id, None)
        .send()
        .await
        .context(tr("plex.tv nicht erreichbar", "plex.tv not reachable"))?
        .error_for_status()?
        .json()
        .await?;
    let url = format!(
        "https://app.plex.tv/auth#?clientID={}&code={}&context%5Bdevice%5D%5Bproduct%5D={}",
        enc(client_id),
        enc(&pin.code),
        enc(PRODUCT)
    );
    Ok((pin, url))
}

pub async fn check_pin(http: &Client, client_id: &str, id: i64) -> Result<Option<String>> {
    let pin: Pin = plex_headers(http.get(format!("https://plex.tv/api/v2/pins/{id}")), client_id, None)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(pin.auth_token.filter(|t| !t.is_empty()))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Connection {
    uri: String,
    local: bool,
    relay: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Resource {
    name: String,
    provides: String,
    connections: Vec<Connection>,
}

/// Ersten eigenen Plex-Server mit lokaler Adresse finden (Name, URL)
pub async fn find_server(http: &Client, client_id: &str, token: &str) -> Result<Option<(String, String)>> {
    let res: Vec<Resource> = plex_headers(http.get("https://plex.tv/api/v2/resources?includeHttps=1"), client_id, Some(token))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    for r in res.iter().filter(|r| r.provides.contains("server")) {
        let best = r
            .connections
            .iter()
            .filter(|c| !c.relay)
            .find(|c| c.local)
            .or_else(|| r.connections.iter().find(|c| !c.relay))
            .or_else(|| r.connections.first());
        if let Some(c) = best {
            return Ok(Some((r.name.clone(), c.uri.clone())));
        }
    }
    Ok(None)
}
