//! Schlanker Jellyfin-API-Client (nur das, was für Musik gebraucht wird).

use anyhow::{anyhow, bail, Context, Result};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;

use crate::config::Config;

pub const CLIENT_NAME: &str = "Jellyfin Stream Music";

#[derive(Clone, Debug)]
pub struct Session {
    pub base: String,
    pub token: String,
    pub user_id: String,
    pub device_id: String,
}

pub fn auth_header(device_id: &str, token: Option<&str>) -> String {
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

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct Item {
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "Type")]
    pub kind: Option<String>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub album_artist: Option<String>,
    pub artists: Option<Vec<String>>,
    pub run_time_ticks: Option<i64>,
    pub image_tags: Option<HashMap<String, String>>,
    pub album_primary_image_tag: Option<String>,
    pub production_year: Option<i32>,
    pub child_count: Option<i32>,
}

impl Item {
    pub fn kind(&self) -> &str {
        self.kind.as_deref().unwrap_or("")
    }
    pub fn name(&self) -> String {
        self.name.clone().unwrap_or_else(|| "Unbekannt".into())
    }
    pub fn artist(&self) -> String {
        match &self.artists {
            Some(a) if !a.is_empty() => a.join(", "),
            _ => self.album_artist.clone().unwrap_or_default(),
        }
    }
    pub fn duration_secs(&self) -> f64 {
        self.run_time_ticks.map(|t| t as f64 / 10_000_000.0).unwrap_or(0.0)
    }
    /// ID des Elements, dessen Primary-Bild angezeigt werden soll.
    pub fn image_id(&self) -> Option<String> {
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

pub async fn connect(http: &Client, cfg: &Config) -> Result<Session> {
    let base = cfg.jellyfin_url.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        bail!("Keine Jellyfin-Adresse eingetragen – bitte in den Einstellungen ausfüllen.");
    }
    let device_id = cfg.device_id.clone();

    // Variante 1: API-Schlüssel (Dashboard → API-Schlüssel) + Benutzername
    if !cfg.api_key.trim().is_empty() {
        let token = cfg.api_key.trim().to_string();
        let users: Vec<User> = http
            .get(format!("{base}/Users"))
            .header("Authorization", auth_header(&device_id, Some(&token)))
            .send()
            .await
            .context("Jellyfin nicht erreichbar")?
            .error_for_status()
            .context("API-Schlüssel wurde abgelehnt")?
            .json()
            .await?;
        let wanted = cfg.username.trim();
        let user = users
            .into_iter()
            .find(|u| wanted.is_empty() || u.name.eq_ignore_ascii_case(wanted))
            .ok_or_else(|| anyhow!("Benutzer „{wanted}“ nicht gefunden"))?;
        return Ok(Session { base, token, user_id: user.id, device_id });
    }

    // Variante 2: Benutzername + Passwort
    if cfg.username.trim().is_empty() {
        bail!("Bitte Benutzername (und Passwort) oder einen API-Schlüssel eintragen.");
    }
    let resp = http
        .post(format!("{base}/Users/AuthenticateByName"))
        .header("Authorization", auth_header(&device_id, None))
        .json(&json!({ "Username": cfg.username.trim(), "Pw": cfg.password }))
        .send()
        .await
        .context("Jellyfin nicht erreichbar")?;
    if resp.status().as_u16() == 401 {
        bail!("Anmeldung fehlgeschlagen – Benutzername oder Passwort falsch.");
    }
    let auth: AuthResp = resp.error_for_status()?.json().await?;
    Ok(Session { base, token: auth.access_token, user_id: auth.user.id, device_id })
}

impl Session {
    pub fn get(&self, http: &Client, path: &str) -> RequestBuilder {
        http.get(format!("{}{}", self.base, path))
            .header("Authorization", auth_header(&self.device_id, Some(&self.token)))
    }

    pub async fn items(
        &self,
        http: &Client,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<(Vec<Item>, i64)> {
        let mut q: Vec<(&str, String)> = vec![("userId", self.user_id.clone())];
        q.extend(query.iter().cloned());
        let r: ItemsResp = self
            .get(http, path)
            .query(&q)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let total = if r.total_record_count > 0 { r.total_record_count } else { r.items.len() as i64 };
        Ok((r.items, total))
    }
}
