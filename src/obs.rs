//! Steuerung von OBS über die eingebaute WebSocket-Schnittstelle (obs-websocket v5, ab OBS 28):
//! schaltet je nach aktiver Quelle die passenden Audioquellen stumm bzw. hörbar.

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};

use crate::config::ObsConfig;

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Serialize, Clone, Debug)]
pub struct Input {
    pub name: String,
    pub kind: String,
    /// Freundliche Bezeichnung des Quellentyps
    pub kind_label: String,
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "browser_source" => "Browserquelle",
        "wasapi_process_output_capture" => "Anwendungsaudioaufnahme",
        "wasapi_output_capture" => "Audioausgabe (Desktop-Audio)",
        "wasapi_input_capture" => "Audioeingabe (Mikrofon)",
        "ffmpeg_source" => "Medienquelle",
        "vlc_source" => "VLC-Videoquelle",
        "game_capture" => "Spielaufnahme",
        "window_capture" => "Fensteraufnahme",
        "dshow_input" => "Videoaufnahmegerät",
        _ => "Quelle",
    }
}

async fn recv_json(ws: &mut Ws) -> Result<Value> {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .map_err(|_| anyhow!("OBS antwortet nicht"))?
            .ok_or_else(|| anyhow!("Verbindung zu OBS getrennt"))??;
        match msg {
            Message::Text(t) => return Ok(serde_json::from_str(t.as_str())?),
            Message::Close(_) => bail!("OBS hat die Verbindung abgelehnt – stimmt das Passwort?"),
            _ => continue,
        }
    }
}

async fn connect(cfg: &ObsConfig) -> Result<Ws> {
    let url = format!("ws://{}:{}", cfg.host.trim(), cfg.port);
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(4), tokio_tungstenite::connect_async(url.as_str()))
        .await
        .map_err(|_| anyhow!("OBS nicht erreichbar ({url})"))?
        .with_context(|| format!("OBS nicht erreichbar ({url}) – läuft OBS und ist der WebSocket-Server eingeschaltet?"))?;

    // Hello (op 0) → Identify (op 1) → Identified (op 2)
    let hello = recv_json(&mut ws).await?;
    let mut identify = json!({ "rpcVersion": 1, "eventSubscriptions": 0 });
    if let Some(auth) = hello.pointer("/d/authentication") {
        if cfg.password.is_empty() {
            bail!("OBS verlangt ein Passwort (OBS → Werkzeuge → WebSocket-Servereinstellungen).");
        }
        let salt = auth["salt"].as_str().unwrap_or_default();
        let challenge = auth["challenge"].as_str().unwrap_or_default();
        let secret = B64.encode(Sha256::digest(format!("{}{}", cfg.password, salt)));
        let response = B64.encode(Sha256::digest(format!("{secret}{challenge}")));
        identify["authentication"] = json!(response);
    }
    ws.send(Message::text(json!({ "op": 1, "d": identify }).to_string())).await?;
    let ident = recv_json(&mut ws).await?;
    if ident["op"].as_i64() != Some(2) {
        bail!("Anmeldung bei OBS fehlgeschlagen – stimmt das Passwort?");
    }
    Ok(ws)
}

async fn request(ws: &mut Ws, kind: &str, data: Value) -> Result<Value> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    ws.send(Message::text(json!({ "op": 6, "d": { "requestType": kind, "requestId": id, "requestData": data } }).to_string()))
        .await?;
    loop {
        let v = recv_json(ws).await?;
        if v["op"].as_i64() == Some(7) && v["d"]["requestId"].as_str() == Some(id.as_str()) {
            let st = &v["d"]["requestStatus"];
            if st["result"].as_bool() != Some(true) {
                bail!("{}", st["comment"].as_str().unwrap_or("OBS-Fehler"));
            }
            return Ok(v["d"]["responseData"].clone());
        }
    }
}

/// Alle Quellen (Inputs) aus OBS holen
pub async fn list_inputs(cfg: &ObsConfig) -> Result<Vec<Input>> {
    let mut ws = connect(cfg).await?;
    let data = request(&mut ws, "GetInputList", json!({})).await?;
    let _ = ws.close(None).await;
    let mut out: Vec<Input> = data["inputs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|i| {
            let kind = i["inputKind"].as_str().unwrap_or("").to_string();
            Input { name: i["inputName"].as_str().unwrap_or("").to_string(), kind_label: kind_label(&kind).into(), kind }
        })
        .filter(|i| !i.name.is_empty())
        .collect();
    // Audio-relevante Quellen zuerst
    let rank = |k: &str| match k {
        "browser_source" | "wasapi_process_output_capture" => 0,
        "wasapi_output_capture" | "ffmpeg_source" | "vlc_source" => 1,
        _ => 2,
    };
    out.sort_by(|a, b| rank(&a.kind).cmp(&rank(&b.kind)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

/// Quellen passend zum Modus stumm/hörbar schalten. `system` = Windows-Medien aktiv.
/// Gibt eine kurze Zusammenfassung zurück.
pub async fn apply(cfg: &ObsConfig, system: bool) -> Result<String> {
    if cfg.server_sources.is_empty() && cfg.app_sources.is_empty() {
        bail!("Keine OBS-Quellen zugeordnet.");
    }
    let mut ws = connect(cfg).await?;
    // Vorhandene Quellen holen: umbenannte/gelöschte überspringen statt alles abzubrechen
    let existing: Vec<String> = request(&mut ws, "GetInputList", json!({}))
        .await
        .ok()
        .and_then(|d| d["inputs"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|i| i["inputName"].as_str().map(String::from))
        .collect();
    let mut errors = vec![];
    let mut missing = vec![];
    let mut done = 0;
    for (name, muted) in cfg
        .server_sources
        .iter()
        .map(|n| (n, system))
        .chain(cfg.app_sources.iter().map(|n| (n, !system)))
    {
        if !existing.is_empty() && !existing.contains(name) {
            missing.push(format!("„{name}“"));
            continue;
        }
        let mut res = request(&mut ws, "SetInputMute", json!({ "inputName": name, "inputMuted": muted })).await;
        if res.is_ok() && cfg.switch_monitoring {
            // aktive Quelle: „Überwachen und ausgeben“, inaktive: „Überwachung aus“
            let monitor = if muted { "OBS_MONITORING_TYPE_NONE" } else { "OBS_MONITORING_TYPE_MONITOR_AND_OUTPUT" };
            res = request(&mut ws, "SetInputAudioMonitorType", json!({ "inputName": name, "monitorType": monitor })).await;
        }
        match res {
            Ok(_) => done += 1,
            Err(e) => errors.push(format!("„{name}“: {e}")),
        }
    }
    let _ = ws.close(None).await;
    if !missing.is_empty() {
        errors.push(format!(
            "{} gibt es in OBS nicht (mehr) – bitte unter Einstellungen → OBS-Ton neu zuordnen",
            missing.join(", ")
        ));
    }
    if !errors.is_empty() {
        if done > 0 {
            bail!("{done} Quelle(n) umgeschaltet, aber: {}", errors.join("; "));
        }
        bail!("{}", errors.join("; "));
    }
    Ok(format!(
        "OBS: {}{} – {done} Quelle{} umgeschaltet",
        if system { "App-Ton an, Player stumm" } else { "Player an, App-Ton stumm" },
        if cfg.switch_monitoring { " (inkl. Überwachung)" } else { "" },
        if done == 1 { "" } else { "n" }
    ))
}
