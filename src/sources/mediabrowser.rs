//! Jellyfin und Emby (gemeinsame „MediaBrowser“-API).

use crate::sprache::tr;
use crate::trf;
use anyhow::{anyhow, bail, Context, Result};
use axum::http::{header, HeaderValue};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

use super::{subtitle_album, BrowseItem, Track};
use crate::config::MbConfig;

pub const CLIENT_NAME: &str = "Jellyfin Stream Music";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flavor {
    Jellyfin,
    Emby,
}

impl Flavor {
    fn key(self) -> &'static str {
        match self {
            Flavor::Jellyfin => "jellyfin",
            Flavor::Emby => "emby",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Flavor::Jellyfin => "Jellyfin",
            Flavor::Emby => "Emby",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    pub flavor: Flavor,
    pub base: String,
    pub token: String,
    pub user_id: String,
    pub device_id: String,
}

fn auth_value(device_id: &str, token: Option<&str>) -> String {
    let mut h = format!(
        r#"MediaBrowser Client="{}", Device="Stream-PC", DeviceId="{}", Version="{}""#,
        CLIENT_NAME,
        device_id,
        env!("CARGO_PKG_VERSION")
    );
    if let Some(t) = token {
        h.push_str(&format!(r#", Token="{}""#, t));
    }
    h
}

fn with_auth(rb: RequestBuilder, device_id: &str, token: Option<&str>) -> RequestBuilder {
    let v = auth_value(device_id, token);
    let rb = rb.header("Authorization", &v).header("X-Emby-Authorization", &v);
    match token {
        Some(t) => rb.header("X-Emby-Token", t),
        None => rb,
    }
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "PascalCase", default)]
struct Item {
    id: String,
    name: Option<String>,
    #[serde(rename = "Type")]
    kind: Option<String>,
    album: Option<String>,
    album_id: Option<String>,
    album_artist: Option<String>,
    artists: Option<Vec<String>>,
    run_time_ticks: Option<i64>,
    image_tags: Option<HashMap<String, String>>,
    album_primary_image_tag: Option<String>,
    production_year: Option<i64>,
    child_count: Option<i64>,
}

impl Item {
    fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or("")
    }
    fn name(&self) -> String {
        self.name.clone().unwrap_or_else(|| tr("Unbekannt", "Unknown").into())
    }
    fn artist(&self) -> String {
        match &self.artists {
            Some(a) if !a.is_empty() => a.join(", "),
            _ => self.album_artist.clone().unwrap_or_default(),
        }
    }
    fn duration(&self) -> f64 {
        self.run_time_ticks.map(|t| t as f64 / 10_000_000.0).unwrap_or(0.0)
    }
    fn image_id(&self) -> Option<String> {
        if self.image_tags.as_ref().is_some_and(|t| t.contains_key("Primary")) {
            return Some(self.id.clone());
        }
        if self.album_primary_image_tag.is_some() {
            return self.album_id.clone();
        }
        None
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ItemsResp {
    #[serde(default)]
    items: Vec<Item>,
    #[serde(default)]
    total_record_count: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct User {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AuthResp {
    access_token: String,
    user: User,
}

pub async fn connect(http: &Client, cfg: &MbConfig, flavor: Flavor, device_id: &str) -> Result<Session> {
    let label = flavor.label();
    let base = cfg.url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        bail!("{}", trf!("Keine {label}-Adresse eingetragen.", "No {label} address entered."));
    }
    let device_id = device_id.to_string();

    // Variante 1: API-Schlüssel + Benutzername
    if !cfg.api_key.trim().is_empty() {
        let token = cfg.api_key.trim().to_string();
        let users: Vec<User> = with_auth(http.get(format!("{base}/Users")), &device_id, Some(&token))
            .send()
            .await
            .with_context(|| trf!("{label} nicht erreichbar", "{label} not reachable"))?
            .error_for_status()
            .context(tr("API-Schlüssel wurde abgelehnt", "The API key was rejected"))?
            .json()
            .await?;
        let wanted = cfg.username.trim();
        let user = users
            .into_iter()
            .find(|u| wanted.is_empty() || u.name.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| anyhow!("{}", trf!("Benutzer „{wanted}“ nicht gefunden", "User “{wanted}” not found")))?;
        return Ok(Session { flavor, base, token, user_id: user.id, device_id });
    }

    // Variante 2: Benutzername + Passwort
    if cfg.username.trim().is_empty() {
        bail!("{}", trf!("Bitte Benutzername (und Passwort) oder einen API-Schlüssel eintragen.", "Please enter a username (and password) or an API key."));
    }
    let resp = with_auth(http.post(format!("{base}/Users/AuthenticateByName")), &device_id, None)
        .json(&json!({ "Username": cfg.username.trim(), "Pw": cfg.password }))
        .send()
        .await
        .with_context(|| trf!("{label} nicht erreichbar", "{label} not reachable"))?;
    if resp.status().as_u16() == 401 {
        bail!("{}", trf!("Anmeldung fehlgeschlagen – Benutzername oder Passwort falsch.", "Sign-in failed – wrong username or password."));
    }
    let auth: AuthResp = resp.error_for_status()?.json().await?;
    Ok(Session { flavor, base, token: auth.access_token, user_id: auth.user.id, device_id })
}

impl Session {
    fn get(&self, http: &Client, path: &str) -> RequestBuilder {
        with_auth(http.get(format!("{}{}", self.base, path)), &self.device_id, Some(&self.token))
    }

    /// Emby nutzt /Users/{id}/Items, Jellyfin /Items?userId=
    fn items_path(&self) -> String {
        match self.flavor {
            Flavor::Jellyfin => "/Items".into(),
            Flavor::Emby => format!("/Users/{}/Items", self.user_id),
        }
    }

    async fn items(&self, http: &Client, path: &str, query: &[(&str, String)]) -> Result<(Vec<Item>, i64)> {
        let mut q: Vec<(&str, String)> = vec![("userId", self.user_id.clone())];
        q.extend(query.iter().cloned());
        let r: ItemsResp = self.get(http, path).query(&q).send().await?.error_for_status()?.json().await?;
        let total = if r.total_record_count > 0 { r.total_record_count } else { r.items.len() as i64 };
        Ok((r.items, total))
    }

    fn track(&self, i: &Item) -> Track {
        Track::new(self.flavor.key(), &i.id, i.name(), i.artist(), i.album.clone().unwrap_or_default(), i.duration(), i.image_id())
    }

    fn browse_item(&self, i: &Item) -> BrowseItem {
        let src = self.flavor.key();
        match i.kind() {
            "Audio" => BrowseItem::from_track(&self.track(i)),
            "MusicAlbum" => BrowseItem::new(src, &i.id, "MusicAlbum", i.name(), subtitle_album(&i.artist(), i.production_year), i.image_id(), 0.0),
            "Playlist" => BrowseItem::new(
                src,
                &i.id,
                "Playlist",
                i.name(),
                i.child_count.map(|c| trf!("{c} Titel", "{c} tracks")).unwrap_or_else(|| "Playlist".into()),
                i.image_id(),
                0.0,
            ),
            k => BrowseItem::new(src, &i.id, if k == "MusicArtist" { "MusicArtist" } else { k }, i.name(), tr("Künstler", "Artist").into(), i.image_id(), 0.0),
        }
    }

    pub async fn browse(&self, http: &Client, view: &str, q: &str, start: u32) -> Result<(Vec<BrowseItem>, i64)> {
        let start = start.to_string();
        let page = "100".to_string();
        let items_path = self.items_path();
        let (path, params): (&str, Vec<(&str, String)>) = match view {
            "albums" => (
                &items_path,
                vec![
                    ("includeItemTypes", "MusicAlbum".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "SortName".into()),
                    ("startIndex", start),
                    ("limit", page),
                ],
            ),
            "recent" => (
                &items_path,
                vec![
                    ("includeItemTypes", "MusicAlbum".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "DateCreated".into()),
                    ("sortOrder", "Descending".into()),
                    ("startIndex", start),
                    ("limit", page),
                ],
            ),
            "artists" => ("/Artists/AlbumArtists", vec![("sortBy", "SortName".into()), ("startIndex", start), ("limit", page)]),
            "playlists" => (
                &items_path,
                vec![
                    ("includeItemTypes", "Playlist".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "SortName".into()),
                    ("fields", "ChildCount".into()),
                    ("startIndex", start),
                    ("limit", page),
                ],
            ),
            "search" => (
                &items_path,
                vec![
                    ("searchTerm", q.trim().to_string()),
                    ("includeItemTypes", "MusicArtist,MusicAlbum,Playlist,Audio".into()),
                    ("recursive", "true".into()),
                    ("limit", "80".into()),
                ],
            ),
            _ => bail!("{}", trf!("unbekannte Ansicht", "unknown view")),
        };
        let (items, total) = self.items(http, path, &params).await?;
        Ok((items.iter().map(|i| self.browse_item(i)).collect(), total))
    }

    pub async fn resolve(&self, http: &Client, kind: &str, id: &str) -> Result<Vec<Track>> {
        let id = id.to_string();
        let ip = self.items_path();
        let (items, _) = match kind {
            "Audio" => self.items(http, &ip, &[("ids", id)]).await?,
            "MusicAlbum" => {
                self.items(
                    http,
                    &ip,
                    &[
                        ("parentId", id),
                        ("includeItemTypes", "Audio".into()),
                        ("recursive", "true".into()),
                        ("sortBy", "ParentIndexNumber,IndexNumber,SortName".into()),
                    ],
                )
                .await?
            }
            "MusicArtist" => {
                self.items(
                    http,
                    &ip,
                    &[
                        ("artistIds", id),
                        ("includeItemTypes", "Audio".into()),
                        ("recursive", "true".into()),
                        ("sortBy", "ProductionYear,Album,ParentIndexNumber,IndexNumber,SortName".into()),
                    ],
                )
                .await?
            }
            "Playlist" => self.items(http, &format!("/Playlists/{id}/Items"), &[]).await?,
            "mix" => self.items(http, &format!("/Items/{id}/InstantMix"), &[("limit", "100".into())]).await?,
            "random" => {
                self.items(
                    http,
                    &ip,
                    &[
                        ("includeItemTypes", "Audio".into()),
                        ("recursive", "true".into()),
                        ("sortBy", "Random".into()),
                        ("limit", "200".into()),
                    ],
                )
                .await?
            }
            _ => bail!("{}", trf!("unbekannter Typ", "unknown type")),
        };
        Ok(items.iter().filter(|i| i.kind() == "Audio").map(|i| self.track(i)).collect())
    }

    pub async fn search_tracks(&self, http: &Client, q: &str) -> Result<Vec<Track>> {
        let (items, _) = self
            .items(
                http,
                &self.items_path(),
                &[
                    ("searchTerm", q.trim().to_string()),
                    ("includeItemTypes", "Audio".into()),
                    ("recursive", "true".into()),
                    ("limit", "40".into()),
                ],
            )
            .await?;
        Ok(items.iter().filter(|i| i.kind() == "Audio").map(|i| self.track(i)).collect())
    }

    pub async fn stream(&self, http: &Client, id: &str, range: Option<HeaderValue>, bitrate_kbps: u32) -> Result<reqwest::Response> {
        let bitrate = (bitrate_kbps as u64 * 1000).to_string();
        let mut req = self.get(http, &format!("/Audio/{id}/universal")).query(&[
            ("userId", self.user_id.as_str()),
            ("deviceId", self.device_id.as_str()),
            ("api_key", self.token.as_str()),
            ("container", "mp3,flac,ogg,oga,opus,webm,wav"),
            ("audioCodec", "mp3"),
            ("transcodingContainer", "mp3"),
            ("transcodingProtocol", "http"),
            ("maxStreamingBitrate", bitrate.as_str()),
        ]);
        if let Some(r) = range {
            req = req.header(header::RANGE, r);
        }
        Ok(req.send().await?)
    }

    pub async fn image(&self, http: &Client, id: &str) -> Result<reqwest::Response> {
        Ok(self
            .get(http, &format!("/Items/{id}/Images/Primary"))
            .query(&[("maxHeight", "500"), ("quality", "90")])
            .send()
            .await?)
    }
}
