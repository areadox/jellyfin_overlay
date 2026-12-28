//! Jellyfin Stream Music
//! Lokaler Server: Steuerseite (/), Audio-Player für OBS (/player), Now-Playing-Overlay (/overlay),
//! Songwünsche für Streamer.bot (/sb/request).

// Unter Windows ohne Konsolenfenster starten (nur im Release-Build, damit Debug-Ausgaben sichtbar bleiben)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod obs;
mod player;
mod remote_settings;
mod requests;
mod server;
mod sources;
mod sprache;
mod system_media;
#[cfg(windows)]
mod tray;

use crate::sprache::{self as lang, seite, tr, Sprache};
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use config::{source_name, Config, SOURCES};
use futures_util::{stream, Stream, StreamExt};
use player::{now_ms, Player, Repeat};
use rand::seq::SliceRandom;
use serde::Deserialize;
use serde_json::{json, Value};
use sources::{Backend, BrowseItem, Track};
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{atomic::Ordering, Arc, Mutex},
};
use system_media::{Cmd as SysCmd, SystemMedia};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::wrappers::BroadcastStream;

const CONTROL_HTML: &str = include_str!("web/control.html");
const PLAYER_HTML: &str = include_str!("web/player.html");
const OVERLAY_HTML: &str = include_str!("web/overlay.html");
const WEB_EN: &str = include_str!("web/en.txt");

// ---------------------------------------------------------------- App-Zustand

#[derive(Clone, Default)]
struct SourceStatus {
    connected: bool,
    message: String,
}

pub struct App {
    cfg: RwLock<Config>,
    backends: RwLock<HashMap<String, Backend>>,
    status: Mutex<HashMap<String, SourceStatus>>,
    player: Mutex<Player>,
    tx: broadcast::Sender<(&'static str, String)>,
    http: reqwest::Client,
    last_np: Mutex<String>,
    sys: Arc<SystemMedia>,
    /// Kopie der wichtigsten Einstellungen für synchrone Zugriffe (Tray, broadcast)
    quick: Mutex<Quick>,
    /// Lief der Musikserver-Player, bevor auf Windows-Medien gewechselt wurde?
    resume_server: Mutex<bool>,
    /// Verbindung zum Simulat-Streamer
    server_status: Mutex<server::ServerStatus>,
    /// Einstellungen dafür geändert: neu verbinden
    server_changed: tokio::sync::Notify,
}

#[derive(Clone)]
struct Quick {
    active: String,
    requests_enabled: bool,
    nowplaying_file: String,
    enabled: Vec<(String, bool)>,
}

impl Quick {
    fn from(c: &Config) -> Self {
        Quick {
            active: c.active_source.clone(),
            requests_enabled: c.requests.enabled,
            nowplaying_file: c.nowplaying_file.clone(),
            enabled: SOURCES.iter().map(|(k, _)| (k.to_string(), c.source_enabled(k))).collect(),
        }
    }
}

type Shared = Arc<App>;

impl App {
    fn active(&self) -> String {
        self.quick.lock().unwrap().active.clone()
    }

    fn is_system(&self) -> bool {
        self.active() == "system"
    }

    async fn refresh_quick(&self) {
        let c = self.cfg.read().await;
        *self.quick.lock().unwrap() = Quick::from(&c);
        *self.sys.filter.lock().unwrap() = c.system.app_filter.clone();
    }

    /// Verbindung zu einer Bibliotheksquelle holen (aus dem Cache oder neu verbinden)
    async fn backend(&self, key: &str) -> Result<Backend, String> {
        if let Some(b) = self.backends.read().await.get(key).cloned() {
            return Ok(b);
        }
        self.reconnect(key).await
    }

    async fn reconnect(&self, key: &str) -> Result<Backend, String> {
        let cfg = self.cfg.read().await.clone();
        let res = if !cfg.source_enabled(key) {
            Err(trf!("{} ist in den Einstellungen nicht aktiviert.", "{} is not enabled in the settings.", source_name(key)))
        } else {
            sources::connect(&self.http, &cfg, key).await.map_err(|e| format!("{e:#}"))
        };
        let status = match &res {
            Ok(_) => SourceStatus { connected: true, message: tr("Verbunden", "Connected").into() },
            Err(e) => SourceStatus { connected: false, message: e.clone() },
        };
        match &res {
            Ok(b) => {
                self.backends.write().await.insert(key.to_string(), b.clone());
            }
            Err(_) => {
                self.backends.write().await.remove(key);
            }
        }
        self.status.lock().unwrap().insert(key.to_string(), status);
        self.broadcast(false);
        let _ = self.tx.send(("sources", "{}".into()));
        res
    }

    /// Bei Fehlern (z. B. abgelaufene Anmeldung) Cache leeren, damit neu verbunden wird
    async fn forget(&self, key: &str) {
        self.backends.write().await.remove(key);
    }

    async fn set_source(&self, key: &str) -> Result<(), String> {
        if !SOURCES.iter().any(|(k, _)| *k == key) {
            return Err(tr("Unbekannte Quelle", "Unknown source").into());
        }
        {
            let mut c = self.cfg.write().await;
            if !c.source_enabled(key) {
                return Err(trf!("{} ist nicht aktiviert.", "{} is not enabled.", source_name(key)));
            }
            c.active_source = key.to_string();
            c.save();
        }
        let was_system = self.is_system();
        self.refresh_quick().await;
        let system = key == "system";
        self.sys.active.store(system, Ordering::Relaxed);
        if system && !was_system {
            // Musikserver-Player anhalten und merken, ob er lief
            let was_playing = self.with_player(|p| std::mem::replace(&mut p.playing, false));
            *self.resume_server.lock().unwrap() = was_playing;
        } else if !system && was_system {
            // Zurück zum Musikserver: weiterspielen, wenn er vorher lief
            if std::mem::take(&mut *self.resume_server.lock().unwrap()) {
                self.with_player(|p| {
                    if p.index.is_some() {
                        p.playing = true;
                    }
                });
            }
        }
        self.broadcast(true);
        let _ = self.tx.send(("sources", "{}".into()));
        self.obs_sync().await;
        if !system {
            let _ = self.backend(key).await;
        }
        Ok(())
    }

    /// OBS-Audioquellen passend zur aktiven Quelle stumm/hörbar schalten (falls eingerichtet)
    async fn obs_sync(&self) {
        let oc = self.cfg.read().await.obs.clone();
        if !oc.enabled || (oc.server_sources.is_empty() && oc.app_sources.is_empty()) {
            return;
        }
        let system = self.is_system();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let msg = match obs::apply(&oc, system).await {
                Ok(m) => m,
                Err(e) => format!("⚠ OBS: {e:#}"),
            };
            let _ = tx.send(("toast", json!(msg).to_string()));
        });
    }

    async fn set_requests(&self, on: bool) {
        {
            let mut c = self.cfg.write().await;
            c.requests.enabled = on;
            c.save();
        }
        self.refresh_quick().await;
        self.broadcast(false);
    }

    fn with_player<R>(&self, f: impl FnOnce(&mut Player) -> R) -> R {
        let mut p = self.player.lock().unwrap();
        let r = f(&mut p);
        p.updated = now_ms();
        r
    }

    fn state_json(&self) -> String {
        let q = self.quick.lock().unwrap().clone();
        let st = self.status.lock().unwrap().get(&q.active).cloned().unwrap_or_default();
        let p = self.player.lock().unwrap();
        let mut v = json!({
            "mode": if q.active == "system" { "system" } else { "library" },
            "version": env!("CARGO_PKG_VERSION"),
            "source": q.active,
            "source_name": source_name(&q.active),
            "connected": st.connected,
            "status": st.message,
            "configured": q.enabled.iter().any(|(k, e)| *e && k != "system"),
            "requests_enabled": q.requests_enabled,
            "current": p.current(),
            "next": p.next_track(),
            "index": p.index,
            "queue_len": p.queue.len(),
            "playing": p.playing,
            "position": p.position,
            "duration": p.duration,
            "volume": p.volume,
            "shuffle": p.shuffle,
            "repeat": p.repeat,
            "seek_seq": p.seek_seq,
            "seek_to": p.seek_to,
            "load_seq": p.load_seq,
            "updated": p.updated as u64,
            "app": Value::Null,
        });
        drop(p);
        if q.active == "system" {
            let snap = self.sys.snapshot.lock().unwrap().clone();
            let available = SystemMedia::available();
            v["connected"] = json!(available);
            v["status"] = json!(match (&snap, available) {
                (_, false) => tr("Windows-Medien gibt es nur unter Windows.", "Windows media is only available on Windows.").to_string(),
                (Some(s), _) => trf!("Liest Wiedergabe von {}", "Reading playback from {}", s.app),
                (None, _) => tr("Keine Wiedergabe gefunden – starte Musik in Spotify, Amazon Music, dem Browser …", "No playback found – start some music in Spotify, Amazon Music, the browser …").to_string(),
            });
            v["next"] = Value::Null;
            v["queue_len"] = json!(0);
            v["index"] = Value::Null;
            match snap {
                Some(s) => {
                    v["current"] = json!({
                        "source": "system",
                        "id": format!("sys{}", s.track_seq),
                        "title": s.title,
                        "artist": s.artist,
                        "album": s.album,
                        "duration": s.duration,
                        "image": if s.has_thumb { Some(format!("/img/system/current?v={}", s.track_seq)) } else { None },
                        "stream": "",
                        "requested_by": Value::Null,
                    });
                    v["playing"] = json!(s.playing);
                    v["position"] = json!(s.position);
                    v["duration"] = json!(s.duration);
                    v["load_seq"] = json!(s.track_seq);
                    v["updated"] = json!(now_ms() as u64);
                    v["app"] = json!(s.app);
                }
                None => {
                    v["current"] = Value::Null;
                    v["playing"] = json!(false);
                }
            }
        }
        v.to_string()
    }

    fn broadcast(&self, with_queue: bool) {
        let state = self.state_json();
        let np = serde_json::from_str::<Value>(&state)
            .ok()
            .and_then(|v| {
                let c = v.get("current")?;
                let t = c.get("title")?.as_str()?.to_string();
                let a = c.get("artist").and_then(Value::as_str).unwrap_or("").to_string();
                Some(if a.is_empty() { t } else { format!("{a} – {t}") })
            })
            .unwrap_or_default();
        let _ = self.tx.send(("state", state));
        if with_queue {
            let q = serde_json::to_string(&self.player.lock().unwrap().queue).unwrap_or_else(|_| "[]".into());
            let _ = self.tx.send(("queue", q));
        }
        self.write_nowplaying(np);
    }

    fn write_nowplaying(&self, np: String) {
        let mut last = self.last_np.lock().unwrap();
        if *last == np {
            return;
        }
        *last = np.clone();
        let file = self.quick.lock().unwrap().nowplaying_file.clone();
        if file.trim().is_empty() {
            return;
        }
        let _ = std::fs::write(config::app_dir().join(file.trim()), np);
    }
}

// ---------------------------------------------------------------- Main

fn main() {
    let rt = tokio::runtime::Runtime::new().expect("Tokio-Runtime");
    let cfg = Config::load();
    let host = if cfg.bind == "0.0.0.0" { "localhost".to_string() } else { cfg.bind.clone() };
    let base = format!("http://{host}:{}", cfg.port);

    let addr = format!("{}:{}", cfg.bind, cfg.port);
    let listener = match rt.block_on(tokio::net::TcpListener::bind(&addr)) {
        Ok(l) => l,
        Err(e) => {
            // Meist läuft das Programm schon (im Tray) – dann einfach die Steuerung öffnen.
            eprintln!("{}", trf!("Port {addr} kann nicht geöffnet werden: {e}", "Cannot open port {addr}: {e}"));
            open_browser(&format!("{base}/"));
            return;
        }
    };

    let (tx, _) = broadcast::channel(256);
    let http = reqwest::Client::builder()
        .user_agent(format!("{}/{}", sources::mediabrowser::CLIENT_NAME, env!("CARGO_PKG_VERSION")))
        .build()
        .expect("HTTP-Client");

    // Windows-Medien meldet Änderungen über diesen Rückruf; die App wird erst danach angelegt.
    let app_cell: Arc<std::sync::OnceLock<Shared>> = Arc::new(std::sync::OnceLock::new());
    let cell = app_cell.clone();
    let sys = system_media::start(
        cfg.system.app_filter.clone(),
        Arc::new(move || {
            if let Some(a) = cell.get() {
                a.broadcast(false);
            }
        }),
    );
    sys.active.store(cfg.active_source == "system", Ordering::Relaxed);

    let app: Shared = Arc::new(App {
        player: Mutex::new(Player::new(cfg.volume.clamp(0.0, 1.0))),
        quick: Mutex::new(Quick::from(&cfg)),
        cfg: RwLock::new(cfg.clone()),
        backends: RwLock::new(HashMap::new()),
        status: Mutex::new(HashMap::new()),
        tx,
        http,
        last_np: Mutex::new("\u{0}".into()),
        sys,
        resume_server: Mutex::new(false),
        server_status: Mutex::default(),
        server_changed: tokio::sync::Notify::new(),
    });
    let _ = app_cell.set(app.clone());

    let router = Router::new()
        .route("/", get(|| async { Html(seite(CONTROL_HTML, WEB_EN)) }))
        .route("/player", get(|| async { Html(seite(PLAYER_HTML, WEB_EN)) }))
        .route("/overlay", get(|| async { Html(seite(OVERLAY_HTML, WEB_EN)) }))
        .route("/events", get(events))
        .route("/api/config", get(get_config).post(save_config))
        .route("/api/sources", get(list_sources))
        .route("/api/source", post(select_source))
        .route("/api/test", post(test_source))
        .route("/api/system/apps", get(system_apps))
        .route("/api/obs/inputs", post(obs_inputs))
        .route("/api/obs/apply", post(obs_apply))
        .route("/api/plex/pin", post(plex_pin))
        .route("/api/plex/pin/{id}", get(plex_pin_check))
        .route("/api/browse", get(browse))
        .route("/api/tracks", get(tracks))
        .route("/api/queue", post(enqueue))
        .route("/api/cmd", post(command))
        .route("/api/player", post(player_event))
        .route("/stream/{source}/{id}", get(stream_audio))
        .route("/img/{source}/{id}", get(image))
        .route("/nowplaying.txt", get(nowplaying_txt))
        .route("/sb/request", get(sb_request))
        .with_state(app.clone());

    println!("Jellyfin Stream Music v{}", env!("CARGO_PKG_VERSION"));
    println!("{}", trf!("Steuerung (Browser / OBS-Dock): {base}/", "Control page (browser / OBS dock): {base}/"));
    println!("{}", trf!("Audio-Quelle für OBS:           {base}/player", "Audio source for OBS:              {base}/player"));
    println!("{}", trf!("Now-Playing-Overlay für OBS:    {base}/overlay", "Now playing overlay for OBS:       {base}/overlay"));
    println!("{}", trf!("Songwunsch (Streamer.bot):      {base}/sb/request?q=%rawInputUrlEncoded%&user=%user%", "Song request (Streamer.bot):       {base}/sb/request?q=%rawInputUrlEncoded%&user=%user%"));
    println!("{}", trf!("Konfiguration:                  {}", "Configuration:                     {}", config::config_path().display()));

    if cfg.is_configured() || cfg.active_source == "system" {
        // Alle eingerichteten Server im Hintergrund verbinden (für Status-Anzeige und schnellen Wechsel)
        for (key, _) in SOURCES.iter().filter(|(k, _)| *k != "system" && cfg.source_ready(k)) {
            let a = app.clone();
            rt.spawn(async move {
                match a.reconnect(key).await {
                    Ok(_) => println!("{}", trf!("Mit {} verbunden", "Connected to {}", source_name(key))),
                    Err(e) => eprintln!("{}: {e}", source_name(key)),
                }
            });
        }
    } else {
        open_browser(&format!("{base}/#settings"));
    }

    rt.spawn(server::run(app.clone()));

    // OBS-Stummschaltung einmal beim Start abgleichen (OBS läuft evtl. noch nicht – dann still ignorieren)
    {
        let a = app.clone();
        rt.spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            a.obs_sync().await;
        });
    }

    rt.spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("{}", trf!("Server-Fehler: {e}", "Server error: {e}"));
        }
    });

    // Windows: kein Konsolenfenster, stattdessen Tray-Symbol (blockiert bis „Beenden“).
    #[cfg(windows)]
    {
        let h = rt.handle().clone();
        let (a1, a2, a3) = (app.clone(), app.clone(), app.clone());
        let h2 = h.clone();
        tray::run(
            &base,
            tray::Hooks {
                state: Box::new(move || {
                    let q = a1.quick.lock().unwrap().clone();
                    tray::TrayState {
                        sources: SOURCES
                            .iter()
                            .map(|(k, _)| (k.to_string(), source_name(k).to_string(), q.enabled.iter().any(|(kk, e)| kk == k && *e)))
                            .collect(),
                        active: q.active,
                        requests: q.requests_enabled,
                    }
                }),
                set_source: Box::new(move |k: String| {
                    let _ = h.block_on(a2.set_source(&k));
                }),
                set_requests: Box::new(move |on: bool| h2.block_on(a3.set_requests(on))),
            },
        );
    }

    // Andere Systeme: im Terminal laufen lassen, Strg+C beendet.
    #[cfg(not(windows))]
    {
        let _ = &app;
        println!("{}", trf!("Zum Beenden Strg+C drücken.", "Press Ctrl+C to quit."));
        let _ = rt.block_on(tokio::signal::ctrl_c());
    }

    rt.shutdown_timeout(std::time::Duration::from_millis(500));
}

pub(crate) fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "message": msg.into() }))).into_response()
}

// ---------------------------------------------------------------- Live-Updates (SSE)

async fn events(State(app): State<Shared>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = app.tx.subscribe();
    let queue = serde_json::to_string(&app.player.lock().unwrap().queue).unwrap_or_else(|_| "[]".into());
    let init = vec![Event::default().event("state").data(app.state_json()), Event::default().event("queue").data(queue)];
    let live = BroadcastStream::new(rx)
        .filter_map(|r| async move { r.ok().map(|(name, data)| Event::default().event(name).data(data)) });
    let s = stream::iter(init).chain(live).map(Ok);
    Sse::new(s).keep_alive(KeepAlive::default())
}

// ---------------------------------------------------------------- Einstellungen & Quellen

/// Passwörter/Tokens werden nicht ausgeliefert, nur ob sie gesetzt sind.
async fn get_config(State(app): State<Shared>) -> Json<Value> {
    let c = app.cfg.read().await.clone();
    let server = app.server_status.lock().unwrap().clone();
    let mb = |m: &config::MbConfig| {
        json!({ "enabled": m.enabled, "url": m.url, "username": m.username, "has_password": !m.password.is_empty(), "api_key": m.api_key })
    };
    Json(json!({
        "general": {
            "port": c.port, "bind": c.bind, "max_bitrate_kbps": c.max_bitrate_kbps, "nowplaying_file": c.nowplaying_file, "language": c.language,
        },
        "jellyfin": mb(&c.jellyfin),
        "emby": mb(&c.emby),
        "plex": { "enabled": c.plex.enabled, "url": c.plex.url, "has_token": !c.plex.token.is_empty(), "library": c.plex.library },
        "subsonic": { "enabled": c.subsonic.enabled, "url": c.subsonic.url, "username": c.subsonic.username, "has_password": !c.subsonic.password.is_empty() },
        "system": { "enabled": c.system.enabled, "app_filter": c.system.app_filter, "available": SystemMedia::available() },
        "requests": c.requests,
        "obs": { "enabled": c.obs.enabled, "host": c.obs.host, "port": c.obs.port, "has_password": !c.obs.password.is_empty(), "server_sources": c.obs.server_sources, "app_sources": c.obs.app_sources, "switch_monitoring": c.obs.switch_monitoring },
        "server": { "enabled": c.server.enabled, "url": c.server.url, "has_password": !c.server.password.is_empty(), "connected": server.connected, "message": server.message },
        "config_path": config::config_path().display().to_string(),
    }))
}

#[derive(Deserialize)]
struct GeneralIn {
    port: Option<u16>,
    bind: Option<String>,
    max_bitrate_kbps: Option<u32>,
    nowplaying_file: Option<String>,
    language: Option<Sprache>,
}

#[derive(Deserialize, Default)]
struct ConfigIn {
    general: Option<GeneralIn>,
    jellyfin: Option<config::MbConfig>,
    emby: Option<config::MbConfig>,
    plex: Option<config::PlexConfig>,
    subsonic: Option<config::SubsonicConfig>,
    system: Option<config::SystemConfig>,
    requests: Option<config::RequestConfig>,
    obs: Option<config::ObsConfig>,
    server: Option<config::ServerConfig>,
}

fn keep_secret(new: &mut String, old: &str) {
    if new.is_empty() {
        *new = old.to_string();
    }
}

/// Aktive Quelle deaktiviert? → auf eine andere aktivierte umschalten
fn leave_disabled_source(c: &mut Config) {
    if !c.source_enabled(&c.active_source) {
        if let Some((k, _)) = SOURCES.iter().find(|(k, _)| c.source_enabled(k)) {
            c.active_source = k.to_string();
        }
    }
}

async fn after_save(app: &App) {
    app.refresh_quick().await;
    app.sys.active.store(app.is_system(), Ordering::Relaxed);
    *app.last_np.lock().unwrap() = "\u{0}".into();
}

/// Auf dem Simulat-Streamer geänderte Einstellungen übernehmen (siehe `remote_settings`)
async fn change_settings(app: &Shared, values: &serde_json::Map<String, Value>) -> Result<(), String> {
    let (old, new) = {
        let mut c = app.cfg.write().await;
        let old = c.clone();
        remote_settings::apply(&mut c, values)?;
        leave_disabled_source(&mut c);
        lang::setzen(c.language);
        let new = c.clone();
        // den Wechsel der Quelle macht set_source, es hält auch den Player an und schaltet OBS um
        c.active_source = old.active_source.clone();
        c.save();
        (old, new)
    };
    if new.active_source != old.active_source {
        app.set_source(&new.active_source).await?;
    }
    after_save(app).await;
    for (key, _) in SOURCES.iter().filter(|(k, _)| *k != "system") {
        if old.source_enabled(key) != new.source_enabled(key) || *key == "plex" && old.plex.library != new.plex.library {
            app.forget(key).await;
            if new.source_enabled(key) {
                let app = app.clone();
                tokio::spawn(async move {
                    let _ = app.reconnect(key).await;
                    let _ = app.tx.send(("sources", "{}".into()));
                });
            }
        }
    }
    app.broadcast(false);
    let _ = app.tx.send(("sources", "{}".into()));
    Ok(())
}

async fn save_config(State(app): State<Shared>, Json(input): Json<ConfigIn>) -> Json<Value> {
    let mut restart = false;
    let mut test: Option<&'static str> = None;
    if let Some(s) = input.server.as_ref().filter(|s| s.enabled) {
        if let Err(e) = server::normalize_url(&s.url) {
            return Json(json!({ "ok": false, "message": e }));
        }
    }
    {
        let mut c = app.cfg.write().await;
        if let Some(g) = input.general {
            if let Some(p) = g.port {
                restart |= p != c.port;
                c.port = p;
            }
            if let Some(b) = g.bind {
                restart |= b != c.bind;
                c.bind = b;
            }
            if let Some(b) = g.max_bitrate_kbps {
                c.max_bitrate_kbps = b.clamp(64, 3200);
            }
            if let Some(f) = g.nowplaying_file {
                c.nowplaying_file = f.trim().to_string();
            }
            if let Some(l) = g.language {
                c.language = l;
                lang::setzen(l);
            }
        }
        if let Some(mut j) = input.jellyfin {
            keep_secret(&mut j.password, &c.jellyfin.password);
            c.jellyfin = j;
            test = Some("jellyfin");
        }
        if let Some(mut j) = input.emby {
            keep_secret(&mut j.password, &c.emby.password);
            c.emby = j;
            test = Some("emby");
        }
        if let Some(mut p) = input.plex {
            keep_secret(&mut p.token, &c.plex.token);
            c.plex = p;
            test = Some("plex");
        }
        if let Some(mut s) = input.subsonic {
            keep_secret(&mut s.password, &c.subsonic.password);
            c.subsonic = s;
            test = Some("subsonic");
        }
        if let Some(s) = input.system {
            c.system = s;
        }
        if let Some(mut o) = input.obs {
            keep_secret(&mut o.password, &c.obs.password);
            c.obs = o;
        }
        if let Some(mut s) = input.server {
            keep_secret(&mut s.password, &c.server.password);
            s.url = s.url.trim().to_string();
            c.server = s;
            app.server_changed.notify_one();
        }
        if let Some(mut r) = input.requests {
            r.blocklist = r.blocklist.into_iter().map(|b| b.trim().to_string()).filter(|b| !b.is_empty()).collect();
            c.requests = r;
        }
        leave_disabled_source(&mut c);
        c.save();
    }
    after_save(&app).await;

    let mut ok = true;
    let mut msg = tr("Gespeichert ✔", "Saved ✔").to_string();
    if let Some(key) = test {
        app.forget(key).await;
        let enabled = app.cfg.read().await.source_enabled(key);
        if enabled {
            match app.reconnect(key).await {
                Ok(_) => msg = trf!("Gespeichert und mit {} verbunden ✔", "Saved and connected to {} ✔", source_name(key)),
                Err(e) => {
                    ok = false;
                    msg = trf!("Gespeichert, aber Verbindung fehlgeschlagen: {e}", "Saved, but the connection failed: {e}");
                }
            }
        }
    }
    if restart {
        msg.push_str(tr(" – Port/Adresse gilt nach Neustart des Programms.", " – port/address applies after restarting the program."));
    }
    app.broadcast(false);
    let _ = app.tx.send(("sources", "{}".into()));
    Json(json!({ "ok": ok, "message": msg }))
}

async fn list_sources(State(app): State<Shared>) -> Json<Value> {
    let cfg = app.cfg.read().await.clone();
    let status = app.status.lock().unwrap().clone();
    let backends = app.backends.read().await;
    let list: Vec<Value> = SOURCES
        .iter()
        .map(|(k, n)| {
            let st = status.get(*k).cloned().unwrap_or_default();
            let mix = backends.get(*k).map(|b| b.caps().mix).unwrap_or(*k != "plex");
            json!({
                "key": k, "name": n,
                "enabled": cfg.source_enabled(k),
                "ready": cfg.source_ready(k),
                "connected": if *k == "system" { SystemMedia::available() } else { st.connected },
                "message": st.message,
                "active": cfg.active_source == *k,
                "library": *k != "system",
                "mix": mix,
            })
        })
        .collect();
    Json(json!({ "sources": list, "active": cfg.active_source }))
}

#[derive(Deserialize)]
struct KeyIn {
    key: String,
}

async fn select_source(State(app): State<Shared>, Json(k): Json<KeyIn>) -> Response {
    match app.set_source(&k.key).await {
        Ok(_) => Json(json!({ "ok": true, "message": trf!("Quelle: {}", "Source: {}", source_name(&k.key)) })).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e),
    }
}

async fn test_source(State(app): State<Shared>, Json(k): Json<KeyIn>) -> Json<Value> {
    if k.key == "system" {
        return Json(json!({ "ok": SystemMedia::available(), "message": if SystemMedia::available() { tr("Windows-Medien verfügbar ✔", "Windows media available ✔") } else { tr("Nur unter Windows verfügbar", "Only available on Windows") } }));
    }
    app.forget(&k.key).await;
    match app.reconnect(&k.key).await {
        Ok(_) => Json(json!({ "ok": true, "message": trf!("Verbindung zu {} klappt ✔", "Connection to {} works ✔", source_name(&k.key)) })),
        Err(e) => Json(json!({ "ok": false, "message": e })),
    }
}

#[derive(Deserialize)]
struct ObsIn {
    host: Option<String>,
    port: Option<u16>,
    #[serde(default)]
    password: String,
}

/// OBS-Quellen auflisten (Verbindungstest). Leeres Passwort = gespeichertes verwenden.
async fn obs_inputs(State(app): State<Shared>, Json(o): Json<ObsIn>) -> Json<Value> {
    let mut oc = app.cfg.read().await.obs.clone();
    if let Some(h) = o.host {
        oc.host = h;
    }
    if let Some(p) = o.port {
        oc.port = p;
    }
    if !o.password.is_empty() {
        oc.password = o.password;
    }
    match obs::list_inputs(&oc).await {
        Ok(list) => Json(json!({ "ok": true, "inputs": list })),
        Err(e) => Json(json!({ "ok": false, "message": format!("{e:#}") })),
    }
}

async fn obs_apply(State(app): State<Shared>) -> Json<Value> {
    let oc = app.cfg.read().await.obs.clone();
    match obs::apply(&oc, app.is_system()).await {
        Ok(m) => Json(json!({ "ok": true, "message": m })),
        Err(e) => Json(json!({ "ok": false, "message": format!("OBS: {e:#}") })),
    }
}

/// Laufende Medien-Apps für das Auswahlmenü (Windows-Medien)
async fn system_apps(State(app): State<Shared>) -> Json<Value> {
    let first = app.sys.apps_wanted_until.load(Ordering::Relaxed) < now_ms() as i64;
    app.sys.want_apps();
    if first && SystemMedia::available() {
        // dem Abfrage-Thread kurz Zeit geben, die Liste zu füllen
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
    }
    let apps = app.sys.apps.lock().unwrap().clone();
    let filter = app.cfg.read().await.system.app_filter.clone();
    let current = app.sys.snapshot.lock().unwrap().as_ref().map(|s| s.app.clone());
    Json(json!({ "available": SystemMedia::available(), "apps": apps, "filter": filter, "current": current }))
}

async fn plex_pin(State(app): State<Shared>) -> Response {
    let cid = app.cfg.read().await.device_id.clone();
    match sources::plex::create_pin(&app.http, &cid).await {
        Ok((pin, url)) => Json(json!({ "ok": true, "id": pin.id, "url": url })).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    }
}

async fn plex_pin_check(State(app): State<Shared>, Path(id): Path<i64>) -> Response {
    let cid = app.cfg.read().await.device_id.clone();
    let token = match sources::plex::check_pin(&app.http, &cid, id).await {
        Ok(Some(t)) => t,
        Ok(None) => return Json(json!({ "done": false })).into_response(),
        Err(e) => return err(StatusCode::BAD_GATEWAY, format!("{e:#}")),
    };
    let server = sources::plex::find_server(&app.http, &cid, &token).await.ok().flatten();
    {
        let mut c = app.cfg.write().await;
        c.plex.token = token;
        c.plex.enabled = true;
        if c.plex.url.trim().is_empty() {
            if let Some((_, url)) = &server {
                c.plex.url = url.clone();
            }
        }
        c.save();
    }
    app.refresh_quick().await;
    app.forget("plex").await;
    let res = app.reconnect("plex").await;
    let msg = match (&res, &server) {
        (Ok(_), Some((name, _))) => trf!("Bei Plex angemeldet und mit „{name}“ verbunden ✔", "Signed in to Plex and connected to “{name}” ✔"),
        (Ok(_), None) => tr("Bei Plex angemeldet und verbunden ✔", "Signed in to Plex and connected ✔").to_string(),
        (Err(e), _) => trf!("Bei Plex angemeldet, aber Verbindung fehlgeschlagen: {e}", "Signed in to Plex, but the connection failed: {e}"),
    };
    Json(json!({ "done": true, "ok": res.is_ok(), "message": msg })).into_response()
}

// ---------------------------------------------------------------- Bibliothek durchsuchen

#[derive(Deserialize)]
struct BrowseQuery {
    view: String,
    #[serde(default)]
    q: String,
    #[serde(default)]
    start: u32,
}

async fn active_backend(app: &App) -> Result<(String, Backend), Response> {
    let key = app.active();
    if key == "system" {
        return Err(err(StatusCode::BAD_REQUEST, tr("Im Modus „Windows-Medien“ gibt es keine Bibliothek.", "There is no library in “Windows media” mode.")));
    }
    app.backend(&key).await.map(|b| (key, b)).map_err(|e| err(StatusCode::SERVICE_UNAVAILABLE, e))
}

async fn browse(State(app): State<Shared>, Query(q): Query<BrowseQuery>) -> Response {
    let (key, b) = match active_backend(&app).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    if q.view == "search" && q.q.trim().is_empty() {
        return Json(json!({ "items": [], "total": 0 })).into_response();
    }
    match b.browse(&app.http, &q.view, &q.q, q.start).await {
        Ok((mut items, total)) => {
            if q.view == "search" {
                let order = |k: &str| match k {
                    "MusicArtist" => 0,
                    "MusicAlbum" => 1,
                    "Playlist" => 2,
                    _ => 3,
                };
                items.sort_by_key(|i: &BrowseItem| order(&i.kind));
            }
            Json(json!({ "items": items, "total": total })).into_response()
        }
        Err(e) => {
            app.forget(&key).await;
            err(StatusCode::BAD_GATEWAY, format!("{}-Fehler: {e:#}", source_name(&key)))
        }
    }
}

async fn resolve(app: &App, kind: &str, id: &str) -> Result<Vec<Track>, String> {
    let key = app.active();
    if key == "system" {
        return Err(tr("Im Modus „Windows-Medien“ gibt es keine Bibliothek.", "There is no library in “Windows media” mode.").into());
    }
    let b = app.backend(&key).await?;
    match b.resolve(&app.http, kind, id).await {
        Ok(t) => Ok(t),
        Err(e) => {
            app.forget(&key).await;
            Err(format!("{}-Fehler: {e:#}", source_name(&key)))
        }
    }
}

#[derive(Deserialize)]
struct TracksQuery {
    kind: String,
    id: String,
}

async fn tracks(State(app): State<Shared>, Query(q): Query<TracksQuery>) -> Response {
    match resolve(&app, &q.kind, &q.id).await {
        Ok(t) => Json(json!({ "tracks": t })).into_response(),
        Err(e) => err(StatusCode::BAD_GATEWAY, e),
    }
}

// ---------------------------------------------------------------- Warteschlange & Steuerung

#[derive(Deserialize)]
struct EnqueueIn {
    kind: String,
    #[serde(default)]
    id: String,
    /// replace | append | next | now
    #[serde(default = "default_mode")]
    mode: String,
    /// bei „replace“: mit diesem Titel (Index) beginnen
    start: Option<usize>,
}
fn default_mode() -> String {
    "replace".into()
}

async fn enqueue(State(app): State<Shared>, Json(input): Json<EnqueueIn>) -> Response {
    let mut tracks = match resolve(&app, &input.kind, &input.id).await {
        Ok(t) => t,
        Err(e) => return err(StatusCode::BAD_GATEWAY, e),
    };
    if tracks.is_empty() {
        return Json(json!({ "ok": false, "message": tr("Keine Titel gefunden", "No tracks found") })).into_response();
    }
    let n = tracks.len();
    let msg = app.with_player(|p| {
        if p.shuffle && n > 1 && input.start.is_none() {
            tracks.shuffle(&mut rand::thread_rng());
        }
        match input.mode.as_str() {
            "append" => {
                let first_new = p.queue.len();
                p.queue.extend(tracks);
                if p.index.is_none() {
                    p.start(first_new);
                }
                trf!("{n} Titel angehängt", "Added {n} track(s) to the queue")
            }
            "next" => {
                let at = p.index.map(|i| i + 1).unwrap_or(p.queue.len());
                p.queue.splice(at..at, tracks);
                if p.index.is_none() {
                    p.start(at);
                }
                trf!("{n} Titel als Nächstes eingereiht", "{n} track(s) will play next")
            }
            "now" => {
                let at = p.index.map(|i| i + 1).unwrap_or(p.queue.len());
                p.queue.splice(at..at, tracks);
                p.start(at);
                if n == 1 {
                    tr("Wird jetzt gespielt", "Playing now").to_string()
                } else {
                    trf!("{n} Titel werden jetzt gespielt", "Playing {n} tracks now")
                }
            }
            _ => {
                p.queue = tracks;
                p.start(input.start.unwrap_or(0).min(n - 1));
                trf!("{n} Titel werden abgespielt", "Playing {n} track(s)")
            }
        }
    });
    app.broadcast(true);
    Json(json!({ "ok": true, "message": msg })).into_response()
}

#[derive(Deserialize)]
struct CmdIn {
    action: String,
    value: Option<f64>,
}

async fn command(State(app): State<Shared>, Json(c): Json<CmdIn>) -> Json<Value> {
    Json(run_command(&app, c).await)
}

async fn run_command(app: &App, c: CmdIn) -> Value {
    let v = c.value.unwrap_or(0.0);

    // Windows-Medien: Befehle an die jeweilige App weiterreichen
    if app.is_system() {
        let cmd = match c.action.as_str() {
            "toggle" => Some(SysCmd::Toggle),
            "play" => Some(SysCmd::Play),
            "pause" => Some(SysCmd::Pause),
            "next" => Some(SysCmd::Next),
            "prev" => Some(SysCmd::Prev),
            "seek" => Some(SysCmd::Seek(v)),
            _ => None,
        };
        if let Some(cmd) = cmd {
            app.sys.send(cmd);
            return json!({ "ok": true });
        }
        if c.action != "volume" {
            return json!({ "ok": false, "message": tr("Im Modus „Windows-Medien“ nicht verfügbar", "Not available in “Windows media” mode") });
        }
    }

    let mut queue_changed = false;
    let mut save_volume = None;
    app.with_player(|p| match c.action.as_str() {
        "play" => {
            if p.index.is_none() {
                p.next(false)
            } else {
                p.playing = true
            }
        }
        "pause" => p.playing = false,
        "toggle" => {
            if p.index.is_none() {
                p.next(false)
            } else {
                p.playing = !p.playing
            }
        }
        "next" => p.next(false),
        "prev" => p.prev(),
        "seek" => p.seek(v),
        "volume" => {
            p.volume = v.clamp(0.0, 1.0);
            save_volume = Some(p.volume);
        }
        "shuffle" => {
            p.shuffle = !p.shuffle;
            if p.shuffle {
                let from = p.index.map(|i| i + 1).unwrap_or(0);
                if from < p.queue.len() {
                    p.queue[from..].shuffle(&mut rand::thread_rng());
                    queue_changed = true;
                }
            }
        }
        "repeat" => {
            p.repeat = match p.repeat {
                Repeat::Off => Repeat::All,
                Repeat::All => Repeat::One,
                Repeat::One => Repeat::Off,
            }
        }
        "jump" => p.start(v as usize),
        "remove" => {
            let i = v as usize;
            if i < p.queue.len() {
                p.queue.remove(i);
                queue_changed = true;
                match p.index {
                    Some(cur) if cur == i => {
                        if i < p.queue.len() {
                            let was_playing = p.playing;
                            p.start(i);
                            p.playing = was_playing;
                        } else {
                            p.stop()
                        }
                    }
                    Some(cur) if cur > i => p.index = Some(cur - 1),
                    _ => {}
                }
            }
        }
        "move_up" | "move_down" => {
            let i = v as usize;
            let j = if c.action == "move_up" { i.wrapping_sub(1) } else { i + 1 };
            if i < p.queue.len() && j < p.queue.len() {
                p.queue.swap(i, j);
                queue_changed = true;
                p.index = p.index.map(|cur| if cur == i { j } else if cur == j { i } else { cur });
            }
        }
        "clear_upcoming" => {
            let keep = p.index.map(|i| i + 1).unwrap_or(0);
            p.queue.truncate(keep);
            queue_changed = true;
        }
        "clear" => {
            p.queue.clear();
            p.stop();
            queue_changed = true;
        }
        "stop" => p.stop(),
        _ => {}
    });
    if let Some(vol) = save_volume {
        let mut cfg = app.cfg.write().await;
        cfg.volume = vol;
        cfg.save();
    }
    app.broadcast(queue_changed);
    json!({ "ok": true })
}

#[derive(Deserialize)]
struct PlayerEvt {
    event: String,
    load_seq: u64,
    position: Option<f64>,
    duration: Option<f64>,
}

async fn player_event(State(app): State<Shared>, Json(e): Json<PlayerEvt>) -> Response {
    if app.is_system() {
        return StatusCode::NO_CONTENT.into_response();
    }
    let (changed, queue_changed) = app.with_player(|p| {
        if e.load_seq != p.load_seq || p.index.is_none() {
            return (false, false); // veraltete Meldung
        }
        match e.event.as_str() {
            "progress" => {
                if let Some(pos) = e.position {
                    p.position = pos;
                    if pos > 1.0 {
                        p.error_streak = 0;
                    }
                }
                if let Some(d) = e.duration.filter(|d| d.is_finite() && *d > 0.0) {
                    p.duration = d;
                }
                (true, false)
            }
            "ended" => {
                // Gespielte Wünsche verlieren die Markierung nicht – sie zählen aber nicht mehr als „offen“.
                p.next(true);
                (true, true)
            }
            "error" => {
                p.error_streak += 1;
                if (p.error_streak as usize) < p.queue.len().min(10) {
                    p.next(false);
                } else {
                    p.error_streak = 0;
                    p.stop();
                }
                (true, true)
            }
            _ => (false, false),
        }
    });
    if changed {
        app.broadcast(queue_changed);
    }
    StatusCode::NO_CONTENT.into_response()
}

// ---------------------------------------------------------------- Songwünsche (Streamer.bot und Simulat-Streamer)

#[derive(Deserialize)]
struct SbRequest {
    #[serde(default)]
    q: String,
    #[serde(default)]
    user: String,
    #[serde(default)]
    token: String,
}

fn text(s: impl Into<String>) -> Response {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], s.into()).into_response()
}

/// GET /sb/request?q=%rawInputUrlEncoded%&user=%user%
/// Antwortet immer mit Klartext für den Chat; Fehler beginnen mit „FEHLER:“ (für Rückerstattung in Streamer.bot).
async fn sb_request(State(app): State<Shared>, Query(r): Query<SbRequest>) -> Response {
    let token = app.cfg.read().await.requests.token.clone();
    if !token.is_empty() && r.token != token {
        return text(tr("FEHLER: Falscher Schlüssel.", "ERROR: Wrong key."));
    }
    match song_request(&app, &r.q, &r.user).await {
        Ok(msg) => text(msg),
        Err(e) => text(trf!("FEHLER: {e}", "ERROR: {e}")),
    }
}

/// Songwunsch suchen, prüfen und einreihen. Beide Ergebnisse sind fertige Sätze für den Chat.
async fn song_request(app: &App, q: &str, user: &str) -> Result<String, String> {
    let rc = app.cfg.read().await.requests.clone();
    if !rc.enabled {
        return Err(tr("Songwünsche sind gerade ausgeschaltet.", "Song requests are switched off at the moment.").into());
    }
    let query = q.trim().trim_matches('"').trim();
    let user = user.trim().trim_start_matches('@');
    if query.is_empty() {
        return Err(tr("Bitte Titel (und Interpret) angeben, z. B. „Africa - Toto“.", "Please give a title (and artist), e.g. “Africa - Toto”.").into());
    }
    if app.is_system() {
        return Err(tr("Songwünsche gehen gerade nicht (Musik läuft über eine externe App).", "Song requests are not possible right now (the music comes from an external app).").into());
    }
    let key = app.active();
    // Die Antwort steht öffentlich im Chat. Einzelheiten (Adresse, Zugangsdaten in der URL) bleiben hier.
    let failed = |e: String| {
        eprintln!("{}: {e}", source_name(&key));
        tr("Der Musikserver ist gerade nicht erreichbar.", "The music server is not reachable right now.").to_string()
    };
    let b = app.backend(&key).await.map_err(failed)?;
    // Mehrere Suchvarianten, Treffer zusammenführen
    let mut candidates: Vec<Track> = vec![];
    for v in requests::search_variants(query) {
        match b.search_tracks(&app.http, &v).await {
            Ok(list) => {
                for t in list {
                    if !candidates.iter().any(|c| c.id == t.id) {
                        candidates.push(t);
                    }
                }
            }
            Err(e) => {
                app.forget(&key).await;
                return Err(failed(e.to_string()));
            }
        }
        if candidates.len() >= 60 {
            break;
        }
    }
    let track = requests::pick(&rc, query, candidates)?;
    let msg = app.with_player(|p| requests::enqueue(&rc, p, track, user))?;
    app.broadcast(true);
    Ok(msg)
}

// ---------------------------------------------------------------- Audio- & Bild-Proxy

const FORWARD_HEADERS: [header::HeaderName; 5] = [
    header::CONTENT_TYPE,
    header::CONTENT_LENGTH,
    header::CONTENT_RANGE,
    header::ACCEPT_RANGES,
    header::CACHE_CONTROL,
];

fn proxy_response(resp: reqwest::Response) -> Response {
    let mut b = Response::builder().status(resp.status().as_u16());
    for h in FORWARD_HEADERS.iter() {
        if let Some(v) = resp.headers().get(h) {
            b = b.header(h, v);
        }
    }
    b.body(Body::from_stream(resp.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

async fn stream_audio(State(app): State<Shared>, Path((source, id)): Path<(String, String)>, headers: HeaderMap) -> Response {
    let b = match app.backend(&source).await {
        Ok(b) => b,
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    let bitrate = app.cfg.read().await.max_bitrate_kbps;
    match b.stream(&app.http, &id, headers.get(header::RANGE).cloned(), bitrate).await {
        Ok(resp) => {
            if resp.status().as_u16() == 401 {
                app.forget(&source).await;
            }
            proxy_response(resp)
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, trf!("Stream-Fehler: {e:#}", "Stream error: {e:#}")),
    }
}

async fn image(State(app): State<Shared>, Path((source, id)): Path<(String, String)>) -> Response {
    if source == "system" {
        return match app.sys.thumb.lock().unwrap().clone() {
            Some((ct, bytes)) => ([(header::CONTENT_TYPE, ct), (header::CACHE_CONTROL, "no-cache".to_string())], bytes).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let b = match app.backend(&source).await {
        Ok(b) => b,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    match b.image(&app.http, &id).await {
        Ok(resp) if resp.status().is_success() => {
            let mut r = proxy_response(resp);
            r.headers_mut()
                .insert(header::CACHE_CONTROL, header::HeaderValue::from_static("public, max-age=86400"));
            r
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn nowplaying_txt(State(app): State<Shared>) -> Response {
    text(app.last_np.lock().unwrap().clone().replace('\u{0}', ""))
}
