//! Navidrome und andere Subsonic-kompatible Server (Gonic, Airsonic, Ampache …).

use crate::sprache::tr;
use crate::trf;
use anyhow::{anyhow, bail, Context, Result};
use axum::http::{header, HeaderValue};
use rand::Rng;
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::Value;

use super::{subtitle_album, BrowseItem, Track, BROWSER_FORMATS};
use crate::config::SubsonicConfig;

const SRC: &str = "subsonic";

#[derive(Clone, Debug)]
pub struct Session {
    base: String,
    user: String,
    password: String,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Song {
    id: String,
    title: String,
    artist: Option<String>,
    album: Option<String>,
    duration: Option<f64>,
    cover_art: Option<String>,
    suffix: Option<String>,
    is_dir: bool,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Album {
    id: String,
    name: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    year: Option<i64>,
    cover_art: Option<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Artist {
    id: String,
    name: String,
    cover_art: Option<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Playlist {
    id: String,
    name: String,
    song_count: Option<i64>,
    cover_art: Option<String>,
}

pub async fn connect(http: &Client, cfg: &SubsonicConfig) -> Result<Session> {
    let base = cfg.url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        bail!("{}", trf!("Keine Server-Adresse eingetragen.", "No server address entered."));
    }
    let s = Session { base, user: cfg.username.trim().to_string(), password: cfg.password.clone() };
    s.call(http, "ping", &[]).await.context(tr("Anmeldung fehlgeschlagen", "Sign-in failed"))?;
    Ok(s)
}

fn list<T: for<'de> Deserialize<'de>>(v: &Value) -> Vec<T> {
    match v {
        Value::Array(a) => a.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect(),
        Value::Object(_) => serde_json::from_value(v.clone()).map(|x| vec![x]).unwrap_or_default(),
        _ => vec![],
    }
}

impl Session {
    fn req(&self, http: &Client, method: &str) -> RequestBuilder {
        let salt: String = rand::thread_rng().sample_iter(&rand::distributions::Alphanumeric).take(12).map(char::from).collect();
        let token = format!("{:x}", md5::compute(format!("{}{}", self.password, salt)));
        http.get(format!("{}/rest/{method}", self.base)).query(&[
            ("u", self.user.as_str()),
            ("t", token.as_str()),
            ("s", salt.as_str()),
            ("v", "1.16.1"),
            ("c", "JellyfinStreamMusic"),
            ("f", "json"),
        ])
    }

    async fn call(&self, http: &Client, method: &str, q: &[(&str, String)]) -> Result<Value> {
        let v: Value = self.req(http, method).query(q).send().await?.error_for_status()?.json().await?;
        let r = v.get("subsonic-response").cloned().ok_or_else(|| anyhow!("{}", trf!("Kein Subsonic-Server", "Not a Subsonic server")))?;
        if r.get("status").and_then(Value::as_str) != Some("ok") {
            let msg = r.pointer("/error/message").and_then(Value::as_str).unwrap_or(tr("unbekannter Fehler", "unknown error"));
            bail!("{msg}");
        }
        Ok(r)
    }

    fn track(&self, s: &Song) -> Track {
        Track::new(
            SRC,
            &s.id,
            s.title.clone(),
            s.artist.clone().unwrap_or_default(),
            s.album.clone().unwrap_or_default(),
            s.duration.unwrap_or(0.0),
            s.cover_art.clone(),
        )
    }

    fn songs(&self, v: &Value) -> Vec<Track> {
        list::<Song>(v).iter().filter(|s| !s.is_dir).map(|s| self.track(s)).collect()
    }

    fn album_item(a: &Album) -> BrowseItem {
        BrowseItem::new(
            SRC,
            &a.id,
            "MusicAlbum",
            a.name.clone().or_else(|| a.title.clone()).unwrap_or_default(),
            subtitle_album(a.artist.as_deref().unwrap_or(""), a.year),
            a.cover_art.clone(),
            0.0,
        )
    }

    pub async fn browse(&self, http: &Client, view: &str, q: &str, start: u32) -> Result<(Vec<BrowseItem>, i64)> {
        let page = 100u32;
        let more = |n: usize| -> i64 { (start as i64) + n as i64 + if n as u32 == page { 1 } else { 0 } };
        match view {
            "albums" | "recent" => {
                let t = if view == "albums" { "alphabeticalByName" } else { "newest" };
                let r = self
                    .call(http, "getAlbumList2", &[("type", t.into()), ("size", page.to_string()), ("offset", start.to_string())])
                    .await?;
                let items: Vec<BrowseItem> = list::<Album>(&r["albumList2"]["album"]).iter().map(Self::album_item).collect();
                let n = items.len();
                Ok((items, more(n)))
            }
            "artists" => {
                if start > 0 {
                    return Ok((vec![], start as i64));
                }
                let r = self.call(http, "getArtists", &[]).await?;
                let mut items = vec![];
                for idx in list::<Value>(&r["artists"]["index"]) {
                    for a in list::<Artist>(&idx["artist"]) {
                        items.push(BrowseItem::new(SRC, &a.id, "MusicArtist", a.name.clone(), tr("Künstler", "Artist").into(), a.cover_art.clone(), 0.0));
                    }
                }
                let n = items.len() as i64;
                Ok((items, n))
            }
            "playlists" => {
                if start > 0 {
                    return Ok((vec![], start as i64));
                }
                let r = self.call(http, "getPlaylists", &[]).await?;
                let items: Vec<BrowseItem> = list::<Playlist>(&r["playlists"]["playlist"])
                    .iter()
                    .map(|p| {
                        BrowseItem::new(
                            SRC,
                            &p.id,
                            "Playlist",
                            p.name.clone(),
                            p.song_count.map(|c| trf!("{c} Titel", "{c} tracks")).unwrap_or_else(|| "Playlist".into()),
                            p.cover_art.clone(),
                            0.0,
                        )
                    })
                    .collect();
                let n = items.len() as i64;
                Ok((items, n))
            }
            "search" => {
                let r = self
                    .call(
                        http,
                        "search3",
                        &[
                            ("query", q.trim().to_string()),
                            ("artistCount", "10".into()),
                            ("albumCount", "20".into()),
                            ("songCount", "50".into()),
                        ],
                    )
                    .await?;
                let sr = &r["searchResult3"];
                let mut items: Vec<BrowseItem> = list::<Artist>(&sr["artist"])
                    .iter()
                    .map(|a| BrowseItem::new(SRC, &a.id, "MusicArtist", a.name.clone(), tr("Künstler", "Artist").into(), a.cover_art.clone(), 0.0))
                    .collect();
                items.extend(list::<Album>(&sr["album"]).iter().map(Self::album_item));
                items.extend(self.songs(&sr["song"]).iter().map(BrowseItem::from_track));
                let n = items.len() as i64;
                Ok((items, n))
            }
            _ => bail!("{}", trf!("unbekannte Ansicht", "unknown view")),
        }
    }

    pub async fn resolve(&self, http: &Client, kind: &str, id: &str) -> Result<Vec<Track>> {
        let id = id.to_string();
        Ok(match kind {
            "Audio" => self.songs(&self.call(http, "getSong", &[("id", id)]).await?["song"]),
            "MusicAlbum" => self.songs(&self.call(http, "getAlbum", &[("id", id)]).await?["album"]["song"]),
            "MusicArtist" => {
                let r = self.call(http, "getArtist", &[("id", id)]).await?;
                let mut out = vec![];
                for a in list::<Album>(&r["artist"]["album"]) {
                    if let Ok(al) = self.call(http, "getAlbum", &[("id", a.id.clone())]).await {
                        out.extend(self.songs(&al["album"]["song"]));
                    }
                }
                out
            }
            "Playlist" => self.songs(&self.call(http, "getPlaylist", &[("id", id)]).await?["playlist"]["entry"]),
            "mix" => self.songs(&self.call(http, "getSimilarSongs", &[("id", id), ("count", "100".into())]).await?["similarSongs"]["song"]),
            "random" => self.songs(&self.call(http, "getRandomSongs", &[("size", "200".into())]).await?["randomSongs"]["song"]),
            _ => bail!("{}", trf!("unbekannter Typ", "unknown type")),
        })
    }

    pub async fn search_tracks(&self, http: &Client, q: &str) -> Result<Vec<Track>> {
        let r = self
            .call(
                http,
                "search3",
                &[("query", q.trim().to_string()), ("artistCount", "0".into()), ("albumCount", "0".into()), ("songCount", "40".into())],
            )
            .await?;
        Ok(self.songs(&r["searchResult3"]["song"]))
    }

    pub async fn stream(&self, http: &Client, id: &str, range: Option<HeaderValue>, bitrate_kbps: u32) -> Result<reqwest::Response> {
        // Dateiformat prüfen: was der Browser nicht kann, transkodiert der Server zu MP3
        let suffix = self
            .call(http, "getSong", &[("id", id.to_string())])
            .await
            .ok()
            .and_then(|r| r["song"]["suffix"].as_str().map(str::to_lowercase))
            .unwrap_or_default();
        let mut q = vec![("id", id.to_string()), ("maxBitRate", bitrate_kbps.to_string())];
        if !BROWSER_FORMATS.contains(&suffix.as_str()) {
            q.push(("format", "mp3".into()));
        }
        let mut req = self.req(http, "stream").query(&q);
        if let Some(r) = range {
            req = req.header(header::RANGE, r);
        }
        Ok(req.send().await?)
    }

    pub async fn image(&self, http: &Client, id: &str) -> Result<reqwest::Response> {
        Ok(self.req(http, "getCoverArt").query(&[("id", id), ("size", "500")]).send().await?)
    }
}
