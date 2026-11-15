//! „Windows-Medien“: liest aus, was Windows gerade als laufende Wiedergabe meldet
//! (Spotify-App, Amazon Music, Browser/YouTube, …) und steuert es über Play/Pause/Weiter.

use serde::Serialize;
use std::sync::{
    atomic::AtomicBool,
    mpsc, Arc, Mutex,
};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    /// Zähler, der sich bei jedem Titelwechsel erhöht (für Cover-Cache und Overlay-Animation)
    pub track_seq: u64,
    pub has_thumb: bool,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Cmd {
    Toggle,
    Play,
    Pause,
    Next,
    Prev,
    Seek(f64),
}

pub struct SystemMedia {
    pub active: AtomicBool,
    pub snapshot: Mutex<Option<Snapshot>>,
    pub thumb: Mutex<Option<(String, Vec<u8>)>>,
    pub filter: Mutex<String>,
    tx: Mutex<Option<mpsc::Sender<Cmd>>>,
}

impl SystemMedia {
    pub fn available() -> bool {
        cfg!(windows)
    }

    pub fn send(&self, c: Cmd) {
        if let Some(tx) = self.tx.lock().unwrap().as_ref() {
            let _ = tx.send(c);
        }
    }
}

/// Startet den Abfrage-Thread. `on_change` wird bei jeder Änderung aufgerufen.
pub fn start(filter: String, on_change: Arc<dyn Fn() + Send + Sync>) -> Arc<SystemMedia> {
    let sm = Arc::new(SystemMedia {
        active: AtomicBool::new(false),
        snapshot: Mutex::new(None),
        thumb: Mutex::new(None),
        filter: Mutex::new(filter),
        tx: Mutex::new(None),
    });
    #[cfg(windows)]
    {
        let (tx, rx) = mpsc::channel();
        *sm.tx.lock().unwrap() = Some(tx);
        let s = sm.clone();
        std::thread::spawn(move || imp::run(s, rx, on_change));
    }
    #[cfg(not(windows))]
    {
        let _ = on_change;
    }
    sm
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::DataReader;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// Windows-Zeit (100 ns seit 1601) → Unix-Millisekunden
    fn win_to_unix_ms(t: i64) -> i64 {
        t / 10_000 - 11_644_473_600_000
    }

    fn now_ms() -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }

    fn pick_session(mgr: &Manager, filter: &str) -> Option<Session> {
        let filter = filter.trim().to_lowercase();
        if filter.is_empty() {
            return mgr.GetCurrentSession().ok();
        }
        let list = mgr.GetSessions().ok()?;
        let n = list.Size().ok()?;
        for i in 0..n {
            if let Ok(s) = list.GetAt(i) {
                let id = s.SourceAppUserModelId().map(|h| h.to_string().to_lowercase()).unwrap_or_default();
                if id.contains(&filter) {
                    return Some(s);
                }
            }
        }
        None
    }

    fn app_name(id: &str) -> String {
        // z. B. "Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Chrome"
        let s = id.rsplit('!').next().unwrap_or(id);
        let s = s.trim_end_matches(".exe").trim_end_matches(".EXE");
        let s = s.rsplit('\\').next().unwrap_or(s);
        s.to_string()
    }

    fn read_thumb(props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties) -> Option<(String, Vec<u8>)> {
        let r = props.Thumbnail().ok()?;
        let stream = r.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()? as u32;
        if size == 0 || size > 20_000_000 {
            return None;
        }
        let ct = stream.ContentType().map(|h| h.to_string()).unwrap_or_else(|_| "image/png".into());
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        reader.LoadAsync(size).ok()?.join().ok()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf).ok()?;
        Some((if ct.is_empty() { "image/png".into() } else { ct }, buf))
    }

    fn control(s: &Session, c: Cmd) {
        let _ = match c {
            Cmd::Toggle => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
            Cmd::Play => s.TryPlayAsync().and_then(|o| o.join()),
            Cmd::Pause => s.TryPauseAsync().and_then(|o| o.join()),
            Cmd::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
            Cmd::Prev => s.TrySkipPreviousAsync().and_then(|o| o.join()),
            Cmd::Seek(sec) => s.TryChangePlaybackPositionAsync((sec * 10_000_000.0) as i64).and_then(|o| o.join()),
        };
    }

    pub fn run(sm: Arc<SystemMedia>, rx: mpsc::Receiver<Cmd>, on_change: Arc<dyn Fn() + Send + Sync>) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut mgr: Option<Manager> = None;
        let mut last_key = String::new();
        let mut seq: u64 = 0;
        let mut last_sent: Option<Snapshot> = None;
        let mut last_emit = Instant::now();

        loop {
            // Befehle sofort abarbeiten, sonst alle 500 ms abfragen
            let cmd = rx.recv_timeout(Duration::from_millis(500)).ok();
            if !sm.active.load(Ordering::Relaxed) {
                if last_sent.is_some() {
                    last_sent = None;
                    *sm.snapshot.lock().unwrap() = None;
                }
                continue;
            }
            if mgr.is_none() {
                mgr = Manager::RequestAsync().and_then(|o| o.join()).ok();
            }
            let Some(m) = mgr.as_ref() else { continue };
            let filter = sm.filter.lock().unwrap().clone();
            let session = pick_session(m, &filter);

            if let (Some(c), Some(s)) = (cmd, session.as_ref()) {
                control(s, c);
                std::thread::sleep(Duration::from_millis(150));
            }

            let snap = session.as_ref().and_then(|s| {
                let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
                let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
                if title.is_empty() {
                    return None;
                }
                let artist = props.Artist().map(|h| h.to_string()).unwrap_or_default();
                let album = props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default();
                let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).map(|st| st == Status::Playing).unwrap_or(false);
                let (mut position, mut duration) = (0.0, 0.0);
                if let Ok(tl) = s.GetTimelineProperties() {
                    let pos = tl.Position().map(|t| t.Duration).unwrap_or(0) as f64 / 1e7;
                    let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0) as f64 / 1e7;
                    let upd = tl.LastUpdatedTime().map(|t| win_to_unix_ms(t.UniversalTime)).unwrap_or(0);
                    position = pos;
                    if playing && upd > 0 {
                        position += ((now_ms() - upd).max(0) as f64) / 1000.0;
                    }
                    if end > 0.0 {
                        duration = end;
                        position = position.min(end);
                    }
                }
                let app = s.SourceAppUserModelId().map(|h| app_name(&h.to_string())).unwrap_or_default();
                let key = format!("{app}|{title}|{artist}|{album}");
                if key != last_key {
                    last_key = key;
                    seq += 1;
                    *sm.thumb.lock().unwrap() = read_thumb(&props);
                }
                let has_thumb = sm.thumb.lock().unwrap().is_some();
                Some(Snapshot { app, title, artist, album, playing, position, duration, track_seq: seq, has_thumb })
            });

            // Nur melden, wenn sich etwas Sichtbares geändert hat (Position: Sprung > 2 s) oder alle 5 s
            let changed = match (&last_sent, &snap) {
                (None, None) => false,
                (Some(a), Some(b)) => {
                    a.track_seq != b.track_seq
                        || a.playing != b.playing
                        || (a.duration - b.duration).abs() > 0.5
                        || a.has_thumb != b.has_thumb
                        || {
                            let expected = a.position + if a.playing { last_emit.elapsed().as_secs_f64() } else { 0.0 };
                            (expected - b.position).abs() > 2.0
                        }
                        || last_emit.elapsed() > Duration::from_secs(5)
                }
                _ => true,
            };
            *sm.snapshot.lock().unwrap() = snap.clone();
            if changed {
                last_sent = snap;
                last_emit = Instant::now();
                on_change();
            }
        }
    }
}
