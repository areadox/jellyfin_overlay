//! Jellyfin Stream Music
//! Lokaler Server: Steuerseite (/), Audio-Player für OBS (/player), Now-Playing-Overlay (/overlay).

// Unter Windows ohne Konsolenfenster starten (nur im Release-Build, damit Debug-Ausgaben sichtbar bleiben)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod config;
mod jellyfin;
#[cfg(windows)]
mod tray;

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
use config::Config;
use futures_util::{stream, Stream, StreamExt};
use jellyfin::{Item, Session};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::{broadcast, RwLock};
use tokio_stream::wrappers::BroadcastStream;

const CONTROL_HTML: &str = include_str!("web/control.html");
const PLAYER_HTML: &str = include_str!("web/player.html");
const OVERLAY_HTML: &str = include_str!("web/overlay.html");

// ---------------------------------------------------------------- Datenmodell

#[derive(Serialize, Clone, Debug)]
struct Track {
    id: String,
    title: String,
    artist: String,
    album: String,
    duration: f64,
    image: Option<String>,
}

impl From<&Item> for Track {
    fn from(i: &Item) -> Self {
        Track {
            id: i.id.clone(),
            title: i.name(),
            artist: i.artist(),
            album: i.album.clone().unwrap_or_default(),
            duration: i.duration_secs(),
            image: i.image_id(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Repeat {
    Off,
    All,
    One,
}

struct Player {
    queue: Vec<Track>,
    index: Option<usize>,
    playing: bool,
    position: f64,
    duration: f64,
    volume: f64,
    shuffle: bool,
    repeat: Repeat,
    seek_seq: u64,
    seek_to: f64,
    load_seq: u64,
    updated: u128,
    error_streak: u32,
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

impl Player {
    fn new(volume: f64) -> Self {
        Player {
            queue: vec![],
            index: None,
            playing: false,
            position: 0.0,
            duration: 0.0,
            volume,
            shuffle: false,
            repeat: Repeat::Off,
            seek_seq: 0,
            seek_to: 0.0,
            load_seq: 0,
            updated: now_ms(),
            error_streak: 0,
        }
    }

    fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.queue.get(i))
    }

    fn start(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return self.stop();
        }
        self.index = Some(idx);
        self.duration = self.queue[idx].duration;
        self.position = 0.0;
        self.playing = true;
        self.load_seq += 1;
    }

    fn stop(&mut self) {
        self.index = None;
        self.playing = false;
        self.position = 0.0;
        self.duration = 0.0;
        self.load_seq += 1;
    }

    fn seek(&mut self, to: f64) {
        self.seek_to = to.max(0.0);
        self.position = self.seek_to;
        self.seek_seq += 1;
    }

    /// `auto` = Titel ist von selbst zu Ende gelaufen (dann greift „Titel wiederholen“)
    fn next(&mut self, auto: bool) {
        let len = self.queue.len();
        match self.index {
            None if len > 0 => self.start(0),
            None => self.stop(),
            Some(i) if auto && self.repeat == Repeat::One => self.start(i),
            Some(i) if i + 1 < len => self.start(i + 1),
            Some(_) if self.repeat != Repeat::Off && len > 0 => self.start(0),
            Some(_) => self.stop(),
        }
    }

    fn prev(&mut self) {
        match self.index {
            Some(i) if self.position <= 3.0 && i > 0 => self.start(i - 1),
            Some(0) if self.position <= 3.0 && self.repeat == Repeat::All => self.start(self.queue.len() - 1),
            Some(_) => self.seek(0.0),
            None => {}
        }
    }

    fn state_json(&self, app_status: &AppStatus) -> String {
        let next = self
            .index
            .map(|i| i + 1)
            .or(Some(0))
            .and_then(|i| self.queue.get(i))
            .cloned();
        json!({
            "current": self.current(),
            "next": next,
            "index": self.index,
            "queue_len": self.queue.len(),
            "playing": self.playing,
            "position": self.position,
            "duration": self.duration,
            "volume": self.volume,
            "shuffle": self.shuffle,
            "repeat": self.repeat,
            "seek_seq": self.seek_seq,
            "seek_to": self.seek_to,
            "load_seq": self.load_seq,
            "updated": self.updated as u64,
            "connected": app_status.connected,
            "configured": app_status.configured,
            "status": app_status.message,
            "user": app_status.user,
        })
        .to_string()
    }

    fn queue_json(&self) -> String {
        serde_json::to_string(&self.queue).unwrap_or_else(|_| "[]".into())
    }
}

#[derive(Clone, Default)]
struct AppStatus {
    connected: bool,
    configured: bool,
    message: String,
    user: String,
}

struct App {
    cfg: RwLock<Config>,
    session: RwLock<Option<Session>>,
    player: Mutex<Player>,
    status: Mutex<AppStatus>,
    tx: broadcast::Sender<(&'static str, String)>,
    http: reqwest::Client,
    last_np: Mutex<String>,
}

type Shared = Arc<App>;

impl App {
    /// Aktuelle Jellyfin-Sitzung holen oder neu verbinden.
    async fn session(&self) -> Result<Session, String> {
        if let Some(s) = self.session.read().await.clone() {
            return Ok(s);
        }
        self.reconnect().await
    }

    async fn reconnect(&self) -> Result<Session, String> {
        let cfg = self.cfg.read().await.clone();
        let result = jellyfin::connect(&self.http, &cfg).await;
        let out = match result {
            Ok(s) => {
                *self.session.write().await = Some(s.clone());
                let mut st = self.status.lock().unwrap();
                st.connected = true;
                st.configured = true;
                st.user = cfg.username.clone();
                st.message = format!("Verbunden mit {}", s.base);
                Ok(s)
            }
            Err(e) => {
                *self.session.write().await = None;
                let msg = format!("{e:#}");
                let mut st = self.status.lock().unwrap();
                st.connected = false;
                st.configured = cfg.is_configured();
                st.message = msg.clone();
                Err(msg)
            }
        };
        self.broadcast(false);
        out
    }

    fn broadcast(&self, with_queue: bool) {
        let status = self.status.lock().unwrap().clone();
        let (state, queue, np) = {
            let p = self.player.lock().unwrap();
            let np = p
                .current()
                .map(|t| if t.artist.is_empty() { t.title.clone() } else { format!("{} – {}", t.artist, t.title) })
                .unwrap_or_default();
            (p.state_json(&status), with_queue.then(|| p.queue_json()), np)
        };
        let _ = self.tx.send(("state", state));
        if let Some(q) = queue {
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
        let file = self.cfg.try_read().map(|c| c.nowplaying_file.clone()).unwrap_or_default();
        if file.trim().is_empty() {
            return;
        }
        let path = config::app_dir().join(file.trim());
        let _ = std::fs::write(path, np);
    }

    fn with_player<R>(&self, f: impl FnOnce(&mut Player) -> R) -> R {
        let mut p = self.player.lock().unwrap();
        let r = f(&mut p);
        p.updated = now_ms();
        r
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
            eprintln!("Port {addr} kann nicht geöffnet werden: {e}");
            open_browser(&format!("{base}/"));
            return;
        }
    };

    let (tx, _) = broadcast::channel(256);
    let http = reqwest::Client::builder()
        .user_agent(format!("{}/{}", jellyfin::CLIENT_NAME, env!("CARGO_PKG_VERSION")))
        .build()
        .expect("HTTP-Client");

    let app: Shared = Arc::new(App {
        player: Mutex::new(Player::new(cfg.volume.clamp(0.0, 1.0))),
        status: Mutex::new(AppStatus { configured: cfg.is_configured(), ..Default::default() }),
        cfg: RwLock::new(cfg.clone()),
        session: RwLock::new(None),
        tx,
        http,
        last_np: Mutex::new("\u{0}".into()),
    });

    let router = Router::new()
        .route("/", get(|| async { Html(CONTROL_HTML) }))
        .route("/player", get(|| async { Html(PLAYER_HTML) }))
        .route("/overlay", get(|| async { Html(OVERLAY_HTML) }))
        .route("/events", get(events))
        .route("/api/config", get(get_config).post(save_config))
        .route("/api/browse", get(browse))
        .route("/api/tracks", get(tracks))
        .route("/api/queue", post(enqueue))
        .route("/api/cmd", post(command))
        .route("/api/player", post(player_event))
        .route("/stream/{id}", get(stream_audio))
        .route("/img/{id}", get(image))
        .route("/nowplaying.txt", get(nowplaying_txt))
        .with_state(app.clone());

    println!("Jellyfin Stream Music v{}", env!("CARGO_PKG_VERSION"));
    println!("Steuerung (Browser / OBS-Dock): {base}/");
    println!("Audio-Quelle für OBS:           {base}/player");
    println!("Now-Playing-Overlay für OBS:    {base}/overlay");
    println!("Konfiguration:                  {}", config::config_path().display());

    if cfg.is_configured() {
        let a = app.clone();
        rt.spawn(async move {
            match a.reconnect().await {
                Ok(s) => println!("Mit Jellyfin verbunden: {}", s.base),
                Err(e) => eprintln!("Jellyfin: {e}"),
            }
        });
    } else {
        open_browser(&format!("{base}/#settings"));
    }

    rt.spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("Server-Fehler: {e}");
        }
    });

    // Windows: kein Konsolenfenster, stattdessen Tray-Symbol (blockiert bis „Beenden“).
    #[cfg(windows)]
    tray::run(&base);

    // Andere Systeme: im Terminal laufen lassen, Strg+C beendet.
    #[cfg(not(windows))]
    {
        println!("Zum Beenden Strg+C drücken.");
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

// ---------------------------------------------------------------- Live-Updates (SSE)

async fn events(State(app): State<Shared>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = app.tx.subscribe();
    let status = app.status.lock().unwrap().clone();
    let init = {
        let p = app.player.lock().unwrap();
        vec![
            Event::default().event("state").data(p.state_json(&status)),
            Event::default().event("queue").data(p.queue_json()),
        ]
    };
    let live = BroadcastStream::new(rx)
        .filter_map(|r| async move { r.ok().map(|(name, data)| Event::default().event(name).data(data)) });
    let s = stream::iter(init).chain(live).map(Ok);
    Sse::new(s).keep_alive(KeepAlive::default())
}

// ---------------------------------------------------------------- Einstellungen

async fn get_config(State(app): State<Shared>) -> Json<serde_json::Value> {
    let c = app.cfg.read().await;
    Json(json!({
        "jellyfin_url": c.jellyfin_url,
        "username": c.username,
        "has_password": !c.password.is_empty(),
        "api_key": c.api_key,
        "port": c.port,
        "bind": c.bind,
        "max_bitrate_kbps": c.max_bitrate_kbps,
        "nowplaying_file": c.nowplaying_file,
        "config_path": config::config_path().display().to_string(),
    }))
}

#[derive(Deserialize)]
struct ConfigIn {
    jellyfin_url: String,
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    api_key: String,
    port: Option<u16>,
    bind: Option<String>,
    max_bitrate_kbps: Option<u32>,
    nowplaying_file: Option<String>,
}

async fn save_config(State(app): State<Shared>, Json(input): Json<ConfigIn>) -> Json<serde_json::Value> {
    let restart_needed;
    {
        let mut c = app.cfg.write().await;
        c.jellyfin_url = input.jellyfin_url.trim().to_string();
        c.username = input.username.trim().to_string();
        if !input.password.is_empty() {
            c.password = input.password;
        }
        c.api_key = input.api_key.trim().to_string();
        let port = input.port.unwrap_or(c.port);
        let bind = input.bind.unwrap_or_else(|| c.bind.clone());
        restart_needed = port != c.port || bind != c.bind;
        c.port = port;
        c.bind = bind;
        if let Some(b) = input.max_bitrate_kbps {
            c.max_bitrate_kbps = b.clamp(64, 3200);
        }
        if let Some(f) = input.nowplaying_file {
            c.nowplaying_file = f.trim().to_string();
        }
        c.save();
    }
    *app.last_np.lock().unwrap() = "\u{0}".into();
    let res = app.reconnect().await;
    let mut msg = match &res {
        Ok(_) => "Gespeichert und mit Jellyfin verbunden ✔".to_string(),
        Err(e) => format!("Gespeichert, aber Verbindung fehlgeschlagen: {e}"),
    };
    if restart_needed {
        msg.push_str(" – Port/Adresse gilt nach Neustart des Programms.");
    }
    Json(json!({ "ok": res.is_ok(), "message": msg }))
}

// ---------------------------------------------------------------- Bibliothek durchsuchen

#[derive(Serialize)]
struct BrowseItem {
    id: String,
    kind: String,
    name: String,
    subtitle: String,
    image: Option<String>,
    duration: f64,
}

impl From<&Item> for BrowseItem {
    fn from(i: &Item) -> Self {
        let subtitle = match i.kind() {
            "Audio" => {
                let a = i.artist();
                match &i.album {
                    Some(al) if !al.is_empty() => format!("{a} · {al}"),
                    _ => a,
                }
            }
            "MusicAlbum" => {
                let a = i.artist();
                match i.production_year {
                    Some(y) => format!("{a} · {y}"),
                    None => a,
                }
            }
            "Playlist" => i.child_count.map(|c| format!("{c} Titel")).unwrap_or_else(|| "Playlist".into()),
            "MusicArtist" => "Künstler".into(),
            _ => String::new(),
        };
        BrowseItem {
            id: i.id.clone(),
            kind: i.kind().to_string(),
            name: i.name(),
            subtitle,
            image: i.image_id(),
            duration: i.duration_secs(),
        }
    }
}

#[derive(Deserialize)]
struct BrowseQuery {
    view: String,
    #[serde(default)]
    q: String,
    #[serde(default)]
    start: u32,
}

fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "ok": false, "message": msg.into() }))).into_response()
}

async fn browse(State(app): State<Shared>, Query(q): Query<BrowseQuery>) -> Response {
    let s = match app.session().await {
        Ok(s) => s,
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    let start = q.start.to_string();
    let page = "100".to_string();
    let (path, params): (&str, Vec<(&str, String)>) = match q.view.as_str() {
        "albums" => (
            "/Items",
            vec![
                ("includeItemTypes", "MusicAlbum".into()),
                ("recursive", "true".into()),
                ("sortBy", "SortName".into()),
                ("startIndex", start),
                ("limit", page),
            ],
        ),
        "recent" => (
            "/Items",
            vec![
                ("includeItemTypes", "MusicAlbum".into()),
                ("recursive", "true".into()),
                ("sortBy", "DateCreated".into()),
                ("sortOrder", "Descending".into()),
                ("startIndex", start),
                ("limit", page),
            ],
        ),
        "artists" => (
            "/Artists/AlbumArtists",
            vec![("sortBy", "SortName".into()), ("startIndex", start), ("limit", page)],
        ),
        "playlists" => (
            "/Items",
            vec![
                ("includeItemTypes", "Playlist".into()),
                ("recursive", "true".into()),
                ("sortBy", "SortName".into()),
                ("fields", "ChildCount".into()),
                ("startIndex", start),
                ("limit", page),
            ],
        ),
        "search" => {
            if q.q.trim().is_empty() {
                return Json(json!({ "items": [], "total": 0 })).into_response();
            }
            (
                "/Items",
                vec![
                    ("searchTerm", q.q.trim().to_string()),
                    ("includeItemTypes", "MusicArtist,MusicAlbum,Playlist,Audio".into()),
                    ("recursive", "true".into()),
                    ("limit", "80".into()),
                ],
            )
        }
        _ => return err(StatusCode::BAD_REQUEST, "unbekannte Ansicht"),
    };
    match s.items(&app.http, path, &params).await {
        Ok((items, total)) => {
            let mut list: Vec<BrowseItem> = items.iter().map(BrowseItem::from).collect();
            if q.view == "search" {
                let order = |k: &str| match k {
                    "MusicArtist" => 0,
                    "MusicAlbum" => 1,
                    "Playlist" => 2,
                    _ => 3,
                };
                list.sort_by_key(|i| order(&i.kind));
            }
            Json(json!({ "items": list, "total": total })).into_response()
        }
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("Jellyfin-Fehler: {e:#}")),
    }
}

/// Titel zu einem Element auflösen (Album, Künstler, Playlist, Einzeltitel, Mix, Zufall).
async fn resolve(app: &App, kind: &str, id: &str) -> Result<Vec<Track>, String> {
    let s = app.session().await?;
    let id = id.to_string();
    let res = match kind {
        "Audio" => s.items(&app.http, "/Items", &[("ids", id)]).await,
        "MusicAlbum" => {
            s.items(
                &app.http,
                "/Items",
                &[
                    ("parentId", id),
                    ("includeItemTypes", "Audio".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "ParentIndexNumber,IndexNumber,SortName".into()),
                ],
            )
            .await
        }
        "MusicArtist" => {
            s.items(
                &app.http,
                "/Items",
                &[
                    ("artistIds", id),
                    ("includeItemTypes", "Audio".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "ProductionYear,Album,ParentIndexNumber,IndexNumber,SortName".into()),
                ],
            )
            .await
        }
        "Playlist" => s.items(&app.http, &format!("/Playlists/{id}/Items"), &[]).await,
        "mix" => s.items(&app.http, &format!("/Items/{id}/InstantMix"), &[("limit", "100".into())]).await,
        "random" => {
            s.items(
                &app.http,
                "/Items",
                &[
                    ("includeItemTypes", "Audio".into()),
                    ("recursive", "true".into()),
                    ("sortBy", "Random".into()),
                    ("limit", "200".into()),
                ],
            )
            .await
        }
        _ => return Err("unbekannter Typ".into()),
    };
    match res {
        Ok((items, _)) => Ok(items.iter().filter(|i| i.kind() == "Audio").map(Track::from).collect()),
        Err(e) => Err(format!("Jellyfin-Fehler: {e:#}")),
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
        return Json(json!({ "ok": false, "message": "Keine Titel gefunden" })).into_response();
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
                format!("{n} Titel angehängt")
            }
            "next" => {
                let at = p.index.map(|i| i + 1).unwrap_or(p.queue.len());
                p.queue.splice(at..at, tracks);
                if p.index.is_none() {
                    p.start(at);
                }
                format!("{n} Titel als Nächstes eingereiht")
            }
            "now" => {
                let at = p.index.map(|i| i + 1).unwrap_or(p.queue.len());
                p.queue.splice(at..at, tracks);
                p.start(at);
                if n == 1 { "Wird jetzt gespielt".to_string() } else { format!("{n} Titel werden jetzt gespielt") }
            }
            _ => {
                p.queue = tracks;
                p.start(input.start.unwrap_or(0).min(n - 1));
                format!("{n} Titel werden abgespielt")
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

async fn command(State(app): State<Shared>, Json(c): Json<CmdIn>) -> Response {
    let v = c.value.unwrap_or(0.0);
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
    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct PlayerEvt {
    event: String,
    load_seq: u64,
    position: Option<f64>,
    duration: Option<f64>,
}

async fn player_event(State(app): State<Shared>, Json(e): Json<PlayerEvt>) -> Response {
    let changed = app.with_player(|p| {
        if e.load_seq != p.load_seq || p.index.is_none() {
            return false; // veraltete Meldung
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
                true
            }
            "ended" => {
                p.next(true);
                true
            }
            "error" => {
                p.error_streak += 1;
                if (p.error_streak as usize) < p.queue.len().min(10) {
                    p.next(false);
                } else {
                    p.error_streak = 0;
                    p.stop();
                }
                true
            }
            _ => false,
        }
    });
    if changed {
        app.broadcast(false);
    }
    StatusCode::NO_CONTENT.into_response()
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

async fn stream_audio(State(app): State<Shared>, Path(id): Path<String>, headers: HeaderMap) -> Response {
    let s = match app.session().await {
        Ok(s) => s,
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, e),
    };
    let bitrate = (app.cfg.read().await.max_bitrate_kbps as u64 * 1000).to_string();
    // Container, die der Chromium in OBS sicher direkt abspielt – alles andere wird zu MP3 transkodiert.
    let mut req = s.get(&app.http, &format!("/Audio/{id}/universal")).query(&[
        ("userId", s.user_id.as_str()),
        ("deviceId", s.device_id.as_str()),
        ("api_key", s.token.as_str()),
        ("container", "mp3,flac,ogg,oga,opus,webm,wav"),
        ("audioCodec", "mp3"),
        ("transcodingContainer", "mp3"),
        ("transcodingProtocol", "http"),
        ("maxStreamingBitrate", bitrate.as_str()),
    ]);
    if let Some(r) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, r);
    }
    match req.send().await {
        Ok(resp) => proxy_response(resp),
        Err(e) => err(StatusCode::BAD_GATEWAY, format!("Stream-Fehler: {e}")),
    }
}

async fn image(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let s = match app.session().await {
        Ok(s) => s,
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let req = s
        .get(&app.http, &format!("/Items/{id}/Images/Primary"))
        .query(&[("maxHeight", "500"), ("quality", "90")]);
    match req.send().await {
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
    let np = app.last_np.lock().unwrap().clone().replace('\u{0}', "");
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], np).into_response()
}
