//! Verbindung zum Simulat-Streamer (areadox/simulat-streamer), freiwillig: Ohne Server läuft alles wie bisher.
//!
//! Das Programm verbindet sich über den Streamer.bot-kompatiblen WebSocket des Servers und
//! - meldet sich als Tool an (`ToolAnmelden`, Karte im Tab „Dienste“),
//! - schickt den laufenden Titel mit Cover (`MusikStand`),
//! - nimmt Songwünsche und Steuerbefehle an (`General.Custom` mit `{"musik": …}`) und beantwortet
//!   Wünsche mit `MusikAntwort`. Limits und Sperrliste gelten dabei wie bei `/sb/request`,
//! - zeigt dort seine Einstellungen und nimmt Änderungen an (`ToolEinstellungen`, siehe `remote_settings`).

use crate::sprache::tr;
use crate::{change_settings, remote_settings, run_command, song_request, trf, CmdIn, Shared};
use anyhow::{anyhow, bail, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use tokio::{net::TcpStream, sync::mpsc};
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};

use crate::config::ServerConfig;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Der Server schickt alle 30 Sekunden ein Lebenszeichen
const STILLE: Duration = Duration::from_secs(90);
const MAX_COVER: usize = 700 * 1024;
const LAUTER: f64 = 0.05;

#[derive(Clone, Default)]
pub struct ServerStatus {
    pub connected: bool,
    pub message: String,
}

/// Adresse vervollständigen (`192.168.0.49:8080/u/name` → `ws://192.168.0.49:8080/u/name`)
pub fn normalize_url(url: &str) -> Result<String, String> {
    let u = url.trim();
    let (scheme, rest) = match u.split_once("://") {
        Some(("ws" | "http", r)) => ("ws", r),
        Some(("wss" | "https", r)) => ("wss", r),
        Some(_) => return Err(trf!("Ungültige Adresse: {u}", "Invalid address: {u}")),
        None => ("ws", u),
    };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || rest.contains(char::is_whitespace) {
        return Err(if u.is_empty() {
            tr("Die Adresse des Servers fehlt", "The server address is missing").into()
        } else {
            trf!("Ungültige Adresse: {u}", "Invalid address: {u}")
        });
    }
    Ok(format!("{scheme}://{rest}{}", if rest.contains('/') { "" } else { "/" }))
}

/// base64(sha256(base64(sha256(passwort + salt)) + challenge)), wie bei Streamer.bot
fn auth_answer(password: &str, salt: &str, challenge: &str) -> String {
    let secret = B64.encode(Sha256::digest(format!("{password}{salt}")));
    B64.encode(Sha256::digest(format!("{secret}{challenge}")))
}

/// Läuft im Hintergrund, bis das Programm endet.
pub async fn run(app: Shared) {
    let mut wait = Duration::from_secs(2);
    loop {
        let cfg = app.cfg.read().await.server.clone();
        if !cfg.enabled {
            set_status(&app, false, String::new());
            app.server_changed.notified().await;
            continue;
        }
        let mut was_connected = false;
        let result = tokio::select! {
            r = session(&app, &cfg, &mut was_connected) => r,
            _ = app.server_changed.notified() => {
                wait = Duration::from_secs(2);
                continue;
            }
        };
        let msg = match result {
            Ok(()) => tr("Verbindung geschlossen", "Connection closed").to_string(),
            Err(e) => format!("{e:#}"),
        };
        set_status(&app, false, msg);
        if was_connected {
            wait = Duration::from_secs(2);
        }
        tokio::select! {
            _ = tokio::time::sleep(wait) => wait = (wait * 2).min(Duration::from_secs(30)),
            _ = app.server_changed.notified() => wait = Duration::from_secs(2),
        }
    }
}

fn set_status(app: &Shared, connected: bool, message: String) {
    *app.server_status.lock().unwrap() = ServerStatus { connected, message: message.clone() };
    let _ = app.tx.send(("server", json!({ "connected": connected, "message": message }).to_string()));
}

async fn send(ws: &mut Ws, v: Value) -> Result<()> {
    Ok(ws.send(Message::text(v.to_string())).await?)
}

/// Nächste JSON-Nachricht; `None`, wenn der Server die Verbindung beendet.
async fn recv(ws: &mut Ws, limit: Duration) -> Result<Option<Value>> {
    let silent = || anyhow!("{}", tr("Der Server antwortet nicht", "The server is not responding"));
    loop {
        match tokio::time::timeout(limit, ws.next()).await.map_err(|_| silent())? {
            Some(Ok(Message::Text(t))) => return Ok(serde_json::from_str(t.as_str()).ok()),
            Some(Ok(Message::Close(_))) | None => return Ok(None),
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
        }
    }
}

async fn session(app: &Shared, cfg: &ServerConfig, connected: &mut bool) -> Result<()> {
    let url = normalize_url(&cfg.url).map_err(|e| anyhow!("{e}"))?;
    let limit = Duration::from_secs(8);
    let (mut ws, _) = tokio::time::timeout(limit, tokio_tungstenite::connect_async(url.as_str()))
        .await
        .map_err(|_| anyhow!("{}", tr("Server nicht erreichbar", "Server not reachable")))?
        .map_err(|e| anyhow!("{}", trf!("Server nicht erreichbar ({e})", "Server not reachable ({e})")))?;

    let no_hello = || anyhow!("{}", tr("Das ist kein Simulat-Streamer", "This is not a Simulat-Streamer"));
    let hello = recv(&mut ws, limit).await?.ok_or_else(no_hello)?;
    if hello["status"] == "error" {
        bail!("{}", hello["error"].as_str().unwrap_or("?"));
    }
    if hello["request"] != "Hello" {
        return Err(no_hello());
    }
    if let Some(auth) = hello.get("authentication").filter(|a| a.is_object()) {
        if cfg.password.is_empty() {
            bail!("{}", tr("Der Server verlangt das Overlay-Passwort", "The server requires the overlay password"));
        }
        let t = |k: &str| auth[k].as_str().unwrap_or_default();
        let answer = auth_answer(&cfg.password, t("salt"), t("challenge"));
        send(&mut ws, json!({ "request": "Authenticate", "id": "auth", "authentication": answer })).await?;
        let r = recv(&mut ws, limit).await?.unwrap_or_default();
        if r["status"] != "ok" {
            bail!("{}", tr("Anmeldung abgelehnt – stimmt das Overlay-Passwort?", "Sign-in rejected – is the overlay password correct?"));
        }
    }
    // Erst zuhören, dann den Stand lesen, damit dazwischen nichts verloren geht
    let mut changes = app.tx.subscribe();
    send(&mut ws, json!({ "request": "Subscribe", "id": "sub", "events": { "General": ["Custom"] } })).await?;
    send(
        &mut ws,
        json!({ "request": "ToolAnmelden", "id": "tool", "tool": "jellyfin_overlay", "name": "Jellyfin Stream Music", "version": env!("CARGO_PKG_VERSION") }),
    )
    .await?;
    // Ältere Server antworten mit einem Fehler, das stört nicht
    let mut settings = settings_message(app, None).await;
    send(&mut ws, settings.clone()).await?;
    let mut reporter = Reporter::default();
    if let Some(m) = reporter.next(&app.state_json()) {
        send(&mut ws, m).await?;
    }

    // Antworten auf Wünsche und Cover kommen aus eigenen Aufgaben
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    load_cover(app, &reporter, &tx);
    let mut heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(heard + STILLE) => bail!("{}", tr("Der Server antwortet nicht", "The server is not responding")),
            msg = ws.next() => {
                heard = tokio::time::Instant::now();
                let v: Value = match msg {
                    Some(Ok(Message::Text(t))) => serde_json::from_str(t.as_str()).unwrap_or_default(),
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                };
                if v["id"] == "stand" {
                    if v["status"] != "ok" {
                        bail!("{}", tr("Der Server kennt die Musik noch nicht, bitte dort aktualisieren", "The server does not know the music feature yet, please update it"));
                    }
                    if !*connected {
                        *connected = true;
                        set_status(app, true, tr("Verbunden", "Connected").into());
                    }
                } else if v["event"]["source"] == "Tools" && v["event"]["type"] == "EinstellungenAendern" {
                    if let (Some(nr), Some(values)) = (v["data"]["nr"].as_u64(), v["data"]["werte"].as_object()) {
                        let error = change_settings(app, values).await.err();
                        send(&mut ws, settings_message(app, Some((nr, error))).await).await?;
                    }
                } else if v["event"]["source"] == "General" && v["data"]["musik"].is_object() {
                    handle(app, v["data"]["musik"].clone(), &tx);
                }
            }
            Some(v) = rx.recv() => {
                // ein Cover, das erst nach dem Titelwechsel fertig wurde, gehört nicht mehr dazu
                if v.get("bild").is_none() || v["titelId"] == reporter.track {
                    let v = if v.get("bild").is_some() { reporter.with_cover(&app.state_json(), &v) } else { v };
                    send(&mut ws, v).await?;
                }
            }
            change = changes.recv() => match change {
                Ok(("state", _)) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let before = reporter.track.clone();
                    if let Some(m) = reporter.next(&app.state_json()) {
                        send(&mut ws, m).await?;
                    }
                    if reporter.track != before {
                        load_cover(app, &reporter, &tx);
                    }
                    let now = settings_message(app, None).await;
                    if now != settings {
                        settings = now.clone();
                        send(&mut ws, now).await?;
                    }
                }
                Ok(_) => {}
                Err(_) => return Ok(()),
            }
        }
    }
}

/// Einstellungen für den Server, dazu Nummer und Fehler, wenn es die Antwort auf eine Änderung ist
async fn settings_message(app: &Shared, reply: Option<(u64, Option<String>)>) -> Value {
    let groups = remote_settings::describe(&*app.cfg.read().await);
    let mut v = json!({ "request": "ToolEinstellungen", "id": "einstellungen", "aenderbar": true, "gruppen": groups });
    if let Some((nr, error)) = reply {
        v["antwort"] = json!(nr);
        if let Some(e) = error {
            v["fehler"] = json!(e);
        }
    }
    v
}

/// Merkt sich, was der Server schon weiß. Der Player meldet jede Sekunde die Position; der Server
/// rechnet selbst weiter und braucht sie nur nach einem Sprung.
#[derive(Default)]
struct Reporter {
    track: String,
    image: String,
    last: Option<(Value, f64, Instant)>,
}

/// Zustand des Programms → `MusikStand` ohne Position, dazu Position und Adresse des Covers
fn stand(state: &str) -> (Value, f64, String) {
    let s: Value = serde_json::from_str(state).unwrap_or_default();
    let c = &s["current"];
    let t = |v: &Value| v.as_str().unwrap_or("").to_string();
    let next = &s["next"];
    let next = match (t(&next["artist"]), t(&next["title"])) {
        (a, n) if a.is_empty() || n.is_empty() => n,
        (a, n) => format!("{a} – {n}"),
    };
    let duration = s["duration"].as_f64().filter(|d| *d > 0.0).or(c["duration"].as_f64()).unwrap_or(0.0);
    let v = json!({
        "request": "MusikStand", "id": "stand",
        "titelId": if c.is_null() { String::new() } else { format!("{}:{}:{}", t(&c["source"]), t(&c["id"]), s["load_seq"]) },
        "titel": t(&c["title"]), "interpret": t(&c["artist"]), "album": t(&c["album"]), "wunschVon": t(&c["requested_by"]),
        "dauer": duration.round(),
        "spielt": s["playing"] == true,
        "naechster": next,
        "wuensche": s["requests_enabled"] == true && s["mode"] != "system",
    });
    (v, s["position"].as_f64().unwrap_or(0.0), t(&c["image"]))
}

impl Reporter {
    /// Neue Meldung, falls sich für den Server etwas geändert hat
    fn next(&mut self, state: &str) -> Option<Value> {
        let (mut v, position, image) = stand(state);
        if let Some((old, pos, at)) = &self.last {
            let expected = pos + if v["spielt"] == true { at.elapsed().as_secs_f64() } else { 0.0 };
            if *old == v && (position - expected).abs() < 3.0 {
                return None;
            }
        }
        self.last = Some((v.clone(), position, Instant::now()));
        self.track = v["titelId"].as_str().unwrap_or("").to_string();
        self.image = image;
        v["position"] = json!(position);
        Some(v)
    }

    fn with_cover(&mut self, state: &str, cover: &Value) -> Value {
        let (mut v, position, _) = stand(state);
        self.last = Some((v.clone(), position, Instant::now()));
        v["position"] = json!(position);
        if v["titelId"] == cover["titelId"] {
            v["bild"] = cover["bild"].clone();
        }
        v
    }
}

/// Cover im Hintergrund holen. Der Musikserver ist für den Simulat-Streamer oft nicht erreichbar,
/// darum geht das Bild selbst hinüber.
fn load_cover(app: &Shared, r: &Reporter, tx: &mpsc::UnboundedSender<Value>) {
    let (app, tx, track, image) = (app.clone(), tx.clone(), r.track.clone(), r.image.clone());
    if track.is_empty() || image.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let Some((kind, bytes)) = cover(&app, &image).await else { return };
        let kind = kind.split(';').next().unwrap_or("").trim().to_lowercase();
        if !["image/png", "image/jpeg", "image/webp", "image/gif"].contains(&kind.as_str()) || bytes.len() > MAX_COVER {
            return;
        }
        let _ = tx.send(json!({ "titelId": track, "bild": format!("data:{kind};base64,{}", B64.encode(&bytes)) }));
    });
}

/// Gegenstück zu `sources::enc`
fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        let hex = s.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `image` ist die Adresse der eigenen Bildweiterleitung (`/img/<quelle>/<id>?…`).
async fn cover(app: &Shared, image: &str) -> Option<(String, Vec<u8>)> {
    let path = image.strip_prefix("/img/")?.split('?').next()?;
    let (source, id) = path.split_once('/')?;
    if source == "system" {
        return app.sys.thumb.lock().unwrap().clone().map(|(ct, b)| (ct, b.to_vec()));
    }
    let b = app.backend(source).await.ok()?;
    let r = b.image(&app.http, &decode(id)).await.ok().filter(|r| r.status().is_success())?;
    let kind = r.headers().get("content-type")?.to_str().ok()?.to_string();
    if r.content_length().is_some_and(|n| n > MAX_COVER as u64) {
        return None;
    }
    Some((kind, r.bytes().await.ok()?.to_vec()))
}

/// Befehl vom Server: `{"aktion": "weiter"}` oder `{"aktion": "wunsch", "id", "text", "user"}`
fn handle(app: &Shared, m: Value, tx: &mpsc::UnboundedSender<Value>) {
    let (app, tx) = (app.clone(), tx.clone());
    tokio::spawn(async move {
        let t = |k: &str| m[k].as_str().unwrap_or("");
        let volume = app.player.lock().unwrap().volume;
        let (action, value) = match t("aktion") {
            "wunsch" => {
                let r = song_request(&app, t("text"), t("user")).await;
                let ok = r.is_ok();
                let text = r.unwrap_or_else(|e| e);
                let _ = tx.send(json!({ "request": "MusikAntwort", "id": "antwort", "wunsch": t("id"), "ok": ok, "text": text }));
                return;
            }
            "wuenscheAn" => return app.set_requests(true).await,
            "wuenscheAus" => return app.set_requests(false).await,
            "umschalten" => ("toggle", None),
            "start" => ("play", None),
            "pause" => ("pause", None),
            "weiter" => ("next", None),
            "zurueck" => ("prev", None),
            "lauter" => ("volume", Some(volume + LAUTER)),
            "leiser" => ("volume", Some(volume - LAUTER)),
            _ => return,
        };
        run_command(&app, CmdIn { action: action.into(), value }).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(normalize_url(" 192.168.0.49:8080 ").unwrap(), "ws://192.168.0.49:8080/");
        assert_eq!(normalize_url("ws://192.168.0.49:8080/u/anna").unwrap(), "ws://192.168.0.49:8080/u/anna");
        assert_eq!(normalize_url("https://bot.example.org/u/anna").unwrap(), "wss://bot.example.org/u/anna");
        assert!(normalize_url("").is_err());
        assert!(normalize_url("ftp://x").is_err());
        assert!(normalize_url("ws:///u/anna").is_err());
    }

    #[test]
    fn decodes_image_ids() {
        for id in ["al-123", "a b/ü?%", "100%"] {
            assert_eq!(decode(&crate::sources::enc(id)), id);
        }
    }

    fn state(position: f64, playing: bool, seq: u64) -> String {
        json!({ "mode": "library", "current": { "source": "jellyfin", "id": "x", "title": "Africa", "artist": "Toto", "album": "IV", "duration": 295.4,
                "image": "/img/jellyfin/x", "requested_by": "Anna" }, "next": { "title": "Rosanna", "artist": "Toto" },
            "playing": playing, "position": position, "duration": 0.0, "load_seq": seq, "requests_enabled": true })
        .to_string()
    }

    #[test]
    fn reports_only_changes() {
        let mut r = Reporter::default();
        let v = r.next(&state(10.0, true, 1)).unwrap();
        assert_eq!((v["titel"].as_str(), v["wunschVon"].as_str(), v["dauer"].as_f64()), (Some("Africa"), Some("Anna"), Some(295.0)));
        assert_eq!(v["naechster"], "Toto – Rosanna");
        assert_eq!(v["position"], 10.0);
        // die Position läuft normal weiter
        assert!(r.next(&state(11.0, true, 1)).is_none());
        // gespult, angehalten, noch einmal von vorn
        assert!(r.next(&state(100.0, true, 1)).is_some());
        assert!(r.next(&state(100.0, false, 1)).is_some());
        assert!(r.next(&state(100.0, false, 1)).is_none());
        let track = r.track.clone();
        assert!(r.next(&state(0.0, true, 2)).is_some());
        assert_ne!(r.track, track);
        let v = r.with_cover(&state(1.0, true, 2), &json!({ "titelId": r.track.clone(), "bild": "data:x" }));
        assert_eq!(v["bild"], "data:x");
        // nichts ausgewählt
        let v = r.next(r#"{"current":null,"playing":false}"#).unwrap();
        assert_eq!((v["titelId"].as_str(), v["titel"].as_str()), (Some(""), Some("")));
    }
}
