//! Tray-Symbol für Windows: Linksklick öffnet die Steuerung, Rechtsklick zeigt das Menü.

use std::time::Duration;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};

use crate::open_browser;

/// Läuft auf dem Hauptthread, bis „Beenden“ gewählt wird.
pub fn run(base: &str) {
    let menu = Menu::new();
    let open = MenuItem::new("Steuerung öffnen", true, None);
    let overlay = MenuItem::new("Overlay-Vorschau", true, None);
    let player = MenuItem::new("Player im Browser öffnen", true, None);
    let config = MenuItem::new("Ordner mit config.toml öffnen", true, None);
    let quit = MenuItem::new("Beenden", true, None);
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let _ = menu.append_items(&[&open, &overlay, &player, &sep1, &config, &sep2, &quit]);

    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip(format!("Jellyfin Overlay v{} – Klick öffnet die Steuerung", env!("CARGO_PKG_VERSION")))
        .with_icon(make_icon())
        .build();
    let _tray = match tray {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Tray-Symbol konnte nicht erstellt werden: {e}");
            // Ohne Tray trotzdem weiterlaufen (Beenden dann über den Task-Manager)
            loop {
                std::thread::sleep(Duration::from_secs(3600));
            }
        }
    };

    let menu_rx = MenuEvent::receiver();
    let tray_rx = TrayIconEvent::receiver();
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
            } else if ev.id == *config.id() {
                let _ = std::process::Command::new("explorer").arg(crate::config::app_dir()).spawn();
            } else if ev.id == *quit.id() {
                return;
            }
        }

        while let Ok(ev) = tray_rx.try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                open_browser(&format!("{base}/"));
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
