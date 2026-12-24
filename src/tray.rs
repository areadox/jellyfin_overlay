//! Tray-Symbol für Windows: Linksklick öffnet die Steuerung, Rechtsklick zeigt das Menü
//! (Quelle umschalten, Songwünsche an/aus, Einstellungen, Beenden).

use std::time::{Duration, Instant};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};

use crate::open_browser;
use crate::sprache::{en, tr};
use crate::trf;

pub struct TrayState {
    /// (Schlüssel, Anzeigename, aktiviert)
    pub sources: Vec<(String, String, bool)>,
    pub active: String,
    pub requests: bool,
}

pub struct Hooks {
    pub state: Box<dyn Fn() -> TrayState>,
    pub set_source: Box<dyn Fn(String)>,
    pub set_requests: Box<dyn Fn(bool)>,
}

/// Läuft auf dem Hauptthread, bis „Beenden“ gewählt wird.
pub fn run(base: &str, hooks: Hooks) {
    let st = (hooks.state)();
    let menu = Menu::new();
    let open = MenuItem::new("", true, None);
    let overlay = MenuItem::new("", true, None);
    let player = MenuItem::new("", true, None);
    let source_menu = Submenu::new("", true);
    let source_items: Vec<(String, CheckMenuItem)> = st
        .sources
        .iter()
        .map(|(k, n, en)| (k.clone(), CheckMenuItem::new(n, *en, *k == st.active, None)))
        .collect();
    for (_, item) in &source_items {
        let _ = source_menu.append(item);
    }
    let requests = CheckMenuItem::new("", true, st.requests, None);
    let settings = MenuItem::new("", true, None);
    let folder = MenuItem::new("", true, None);
    let quit = MenuItem::new("", true, None);
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let sep3 = PredefinedMenuItem::separator();
    let _ = menu.append_items(&[&open, &overlay, &player, &sep1, &source_menu, &requests, &sep2, &settings, &folder, &sep3, &quit]);

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(make_icon())
        .build();
    let tray = match tray {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{}", trf!("Tray-Symbol konnte nicht erstellt werden: {e}", "Could not create the tray icon: {e}"));
            // Ohne Tray trotzdem weiterlaufen (Beenden dann über den Task-Manager)
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
    };

    // Beschriftungen folgen der eingestellten Sprache (auch nach einem Wechsel in der Weboberfläche)
    let beschriften = || {
        open.set_text(tr("Steuerung öffnen", "Open control page"));
        overlay.set_text(tr("Overlay-Vorschau", "Overlay preview"));
        player.set_text(tr("Player im Browser öffnen", "Open player in browser"));
        source_menu.set_text(tr("Quelle", "Source"));
        requests.set_text(tr("Songwünsche aktiv", "Song requests active"));
        settings.set_text(tr("Einstellungen …", "Settings …"));
        folder.set_text(tr("Ordner mit config.toml öffnen", "Open folder with config.toml"));
        quit.set_text(tr("Beenden", "Quit"));
        for (k, item) in &source_items {
            item.set_text(crate::config::source_name(k));
        }
        let _ = tray.set_tooltip(Some(trf!(
            "Jellyfin Overlay v{} – Klick öffnet die Steuerung", "Jellyfin Overlay v{} – click to open the control page",
            env!("CARGO_PKG_VERSION")
        )));
    };
    beschriften();
    let mut englisch = en();

    // Häkchen an den aktuellen Zustand anpassen (Änderungen können auch aus der Weboberfläche kommen)
    let sync = |st: &TrayState| {
        for (k, item) in &source_items {
            let en = st.sources.iter().any(|(kk, _, e)| kk == k && *e);
            item.set_enabled(en);
            item.set_checked(*k == st.active);
        }
        requests.set_checked(st.requests);
    };

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
    let mut last_sync = Instant::now();
    loop {
        // Windows-Nachrichten verarbeiten, damit Tray und Menü reagieren
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        while let Ok(ev) = menu_rx.try_recv() {
            if ev.id == *open.id() {
                open_browser(&format!("{base}/"));
            } else if ev.id == *overlay.id() {
                open_browser(&format!("{base}/overlay?hide=0"));
            } else if ev.id == *player.id() {
                open_browser(&format!("{base}/player"));
            } else if ev.id == *settings.id() {
                open_browser(&format!("{base}/#settings"));
            } else if ev.id == *folder.id() {
                let _ = std::process::Command::new("explorer").arg(crate::config::app_dir()).spawn();
            } else if ev.id == *requests.id() {
                (hooks.set_requests)(requests.is_checked());
                sync(&(hooks.state)());
            } else if ev.id == *quit.id() {
                return;
            } else if let Some((k, _)) = source_items.iter().find(|(_, item)| ev.id == *item.id()) {
                (hooks.set_source)(k.clone());
                sync(&(hooks.state)());
            }
        }

        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                open_browser(&format!("{base}/"));
            }
        }

        if last_sync.elapsed() > Duration::from_secs(1) {
            last_sync = Instant::now();
            sync(&(hooks.state)());
            if en() != englisch {
                englisch = en();
                beschriften();
            }
        }

        std::thread::sleep(Duration::from_millis(30));
    }
}

/// 32×32-Symbol: violetter Kreis mit weißer Musiknote.
fn make_icon() -> Icon {
    const N: usize = 32;
    let mut rgba = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((fx - 16.0).powi(2) + (fy - 16.0).powi(2)).sqrt();
            let i = (y * N + x) * 4;
            // Kreis mit weicher Kante
            let a = (15.5 - d).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let (mut r, mut g, mut b) = (145u8, 70u8, 255u8);
            // Note: Notenkopf (Ellipse) + Hals + Fähnchen
            let head = ((fx - 13.0) / 4.2).powi(2) + ((fy - 21.5) / 3.2).powi(2) <= 1.0;
            let stem = (16.0..18.2).contains(&fx) && (8.0..21.5).contains(&fy);
            let flag = (18.0..23.0).contains(&fx) && fy >= 8.0 && fy <= 8.0 + (fx - 16.0) * 0.9 + 2.5 && fy >= 8.0 + (fx - 18.0) * 0.9;
            if head || stem || flag {
                (r, g, b) = (255, 255, 255);
            }
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = (a * 255.0) as u8;
        }
    }
    Icon::from_rgba(rgba, N as u32, N as u32).expect("Icon")
}
