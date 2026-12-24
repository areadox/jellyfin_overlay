//! Zweisprachigkeit (Deutsch/Englisch).
//! Texte stehen paarweise direkt im Code: `tr("deutsch", "english")`, mit Werten `trf!("{n} Dateien", "{n} files")`.
//! Die aktive Sprache liegt global, damit alle Programmteile ohne Durchreichen übersetzen können.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Sprache {
    /// Deutsch, wenn das System auf Deutsch steht, sonst Englisch
    #[default]
    Auto,
    De,
    En,
}

static ENGLISCH: AtomicBool = AtomicBool::new(false);

/// Aktive Sprache setzen.
pub fn setzen(s: Sprache) {
    let en = match s {
        Sprache::De => false,
        Sprache::En => true,
        Sprache::Auto => !sys_locale::get_locale().is_some_and(|l| l.to_lowercase().starts_with("de")),
    };
    ENGLISCH.store(en, Ordering::Relaxed);
}

/// Ist gerade Englisch aktiv?
pub fn en() -> bool {
    ENGLISCH.load(Ordering::Relaxed)
}

/// Text in der aktiven Sprache.
pub fn tr(de: &'static str, en_text: &'static str) -> &'static str {
    if en() {
        en_text
    } else {
        de
    }
}

/// Wie `format!`, aber mit einem Text je Sprache.
#[macro_export]
macro_rules! trf {
    ($de:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::sprache::en() {
            format!($en $(, $($arg)*)?)
        } else {
            format!($de $(, $($arg)*)?)
        }
    };
}

/// Eingebettete Webseite in der aktiven Sprache. Die Seiten sind auf Deutsch geschrieben;
/// `tabelle` enthält je Zeile `deutsches Stück => englisches Stück` (Leerzeilen und `#` werden übergangen).
/// An jeder Stelle gilt der längste passende Eintrag, Ersetztes wird nicht noch einmal angefasst.
pub fn seite(html: &str, tabelle: &str) -> String {
    if en() {
        uebersetzen(html, tabelle)
    } else {
        html.to_string()
    }
}

fn eintraege(tabelle: &str) -> Vec<(&str, &str)> {
    let mut paare: Vec<_> = tabelle
        .lines()
        .filter(|z| !z.trim().is_empty() && !z.starts_with('#'))
        .filter_map(|z| z.split_once(" => "))
        .collect();
    paare.sort_by_key(|(de, _)| std::cmp::Reverse(de.len()));
    paare
}

fn uebersetzen(html: &str, tabelle: &str) -> String {
    let paare = eintraege(tabelle);
    // Nach dem ersten Byte vorsortiert, damit nicht jede Stelle alle Einträge durchprobiert
    let mut nach_anfang: Vec<Vec<(&str, &str)>> = vec![Vec::new(); 256];
    for (de, en) in paare {
        nach_anfang[de.as_bytes()[0] as usize].push((de, en));
    }
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        match nach_anfang[rest.as_bytes()[0] as usize].iter().find(|(de, _)| rest.starts_with(de)) {
            Some((de, en)) => {
                out.push_str(en);
                rest = &rest[de.len()..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ändert jemand einen deutschen Text in einer Seite, muss auch die Tabelle angepasst werden.
    #[test]
    fn tabelle_passt_zu_den_seiten() {
        let seiten = [crate::CONTROL_HTML, crate::PLAYER_HTML, crate::OVERLAY_HTML].concat();
        let fehlend: Vec<_> = eintraege(crate::WEB_EN).into_iter().map(|(de, _)| de).filter(|de| !seiten.contains(de)).collect();
        assert!(fehlend.is_empty(), "nicht mehr in den Seiten: {fehlend:#?}");
    }

    #[test]
    fn laengster_eintrag_gewinnt() {
        assert_eq!(uebersetzen("Suche · Suche läuft", "Suche => Search\nSuche läuft => Searching"), "Search · Searching");
    }
}
