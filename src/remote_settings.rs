//! Einstellungen, die man auf dem Simulat-Streamer im Reiter des Programms ändern kann (`ToolEinstellungen`).
//!
//! Nur was hier steht, geht zum Server, und nur das nimmt das Programm von dort an. Passwörter, Tokens,
//! die Adressen der Musikserver und OBS sowie Port und Dateien lassen sich nur im Programm ändern; der
//! Server erfährt höchstens, ob ein Passwort eingetragen ist.

use crate::config::{source_name, Config, SOURCES};
use crate::sprache::{self, Sprache};
use crate::trf;
use serde_json::{json, Map, Value};

fn t(de: &str, en: &str) -> Value {
    json!({ "de": de, "en": en })
}

fn field(id: &str, name: Value, kind: &str, value: Value) -> Value {
    json!({ "id": id, "name": name, "art": kind, "wert": value })
}

/// Angaben ergänzen, z. B. `min`
fn with(mut f: Value, extra: Value) -> Value {
    if let (Some(f), Value::Object(e)) = (f.as_object_mut(), extra) {
        f.extend(e);
    }
    f
}

fn switch(id: &str, name: Value, value: bool) -> Value {
    field(id, name, "schalter", json!(value))
}

fn number(id: &str, name: Value, value: u32, min: u32, max: u32) -> Value {
    with(field(id, name, "zahl", json!(value)), json!({ "min": min, "max": max, "schritt": 1 }))
}

fn lines(id: &str, name: Value, value: &[String]) -> Value {
    field(id, name, "mehrzeilig", json!(value.join("\n")))
}

fn secret(id: &str, name: Value, value: &str) -> Value {
    with(field(id, name, "geheim", Value::Null), json!({ "gesetzt": !value.is_empty() }))
}

fn group(title: Value, fields: Vec<Value>) -> Value {
    json!({ "titel": title, "felder": fields })
}

pub fn describe(c: &Config) -> Value {
    let zero = json!({ "hilfe": t("0 = unbegrenzt", "0 = unlimited") });
    let sources: Vec<Value> = SOURCES
        .iter()
        .filter(|(k, _)| c.source_enabled(k) || c.active_source == *k)
        .map(|(k, n)| json!({ "id": k, "name": if *k == "system" { t("Windows-Medien", "Windows media") } else { json!(n) } }))
        .collect();
    let mut list = vec![with(
        field("active_source", t("Aktive Quelle", "Active source"), "auswahl", json!(c.active_source)),
        json!({ "optionen": sources }),
    )];
    for (key, url, password) in [
        ("jellyfin", &c.jellyfin.url, [&c.jellyfin.password, &c.jellyfin.api_key]),
        ("emby", &c.emby.url, [&c.emby.password, &c.emby.api_key]),
        ("plex", &c.plex.url, [&c.plex.token, &c.plex.token]),
        ("subsonic", &c.subsonic.url, [&c.subsonic.password, &c.subsonic.password]),
    ] {
        let login = match (url.trim().is_empty(), password.iter().any(|p| !p.is_empty())) {
            (true, _) => t("Noch keine Adresse, das richtest du im Programm ein.", "No address yet, set it up in the program."),
            (_, false) => t("Zugangsdaten fehlen, die trägst du im Programm ein.", "Credentials are missing, enter them in the program."),
            _ => t("Zugangsdaten sind im Programm eingetragen.", "Credentials are set in the program."),
        };
        let name = source_name(key);
        let name = t(&format!("{name} als Quelle"), &format!("{name} as a source"));
        list.push(with(switch(&format!("{key}.enabled"), name, enabled(c, key)), json!({ "hilfe": login })));
    }
    list.push(with(
        field("plex.library", t("Plex: Musikbibliothek", "Plex: music library"), "text", json!(c.plex.library)),
        json!({ "hilfe": t("Leer = erste Musikbibliothek", "Empty = first music library") }),
    ));
    if cfg!(windows) {
        list.push(switch("system.enabled", t("Windows-Medien als Quelle", "Windows media as a source"), c.system.enabled));
        list.push(with(
            field("system.app_filter", t("Windows-Medien: nur diese App", "Windows media: only this app"), "text", json!(c.system.app_filter)),
            json!({ "hilfe": t("Teil des App-Namens, z. B. spotify. Leer = was Windows als aktuell meldet", "Part of the app name, e.g. spotify. Empty = whatever Windows reports as current") }),
        ));
    }
    let r = &c.requests;
    json!([
        group(t("Songwünsche", "Song requests"), vec![
            switch("requests.enabled", t("Songwünsche annehmen", "Accept song requests"), r.enabled),
            with(number("requests.max_per_user", t("Offene Wünsche pro Zuschauer", "Open requests per viewer"), r.max_per_user, 0, 1000), zero.clone()),
            with(number("requests.max_total", t("Offene Wünsche gesamt", "Open requests in total"), r.max_total, 0, 10000), zero.clone()),
            with(with(number("requests.max_minutes", t("Längster Titel", "Longest track"), r.max_minutes, 0, 1000), zero), json!({ "einheit": "min" })),
            with(
                lines("requests.blocklist", t("Sperrliste", "Blocklist"), &r.blocklist),
                json!({ "hilfe": t("Ein Begriff pro Zeile. Gesperrt ist, was ihn in Titel, Künstler oder Album enthält.", "One term per line. Blocks everything with it in the title, artist or album.") }),
            ),
        ]),
        group(t("Musikquellen", "Music sources"), list),
        group(t("Ton in OBS umschalten", "Switch audio in OBS"), vec![
            with(
                switch("obs.enabled", t("Automatisch umschalten", "Switch automatically"), c.obs.enabled),
                json!({ "hilfe": t("Schaltet in OBS stumm, was gerade nicht spielt.", "Mutes in OBS whatever is not playing.") }),
            ),
            switch("obs.switch_monitoring", t("Audioüberwachung mit umschalten", "Switch audio monitoring too"), c.obs.switch_monitoring),
            with(
                lines("obs.server_sources", t("OBS-Quellen für den Musikserver", "OBS sources for the music server"), &c.obs.server_sources),
                json!({ "hilfe": t("Eine Quelle pro Zeile, Name wie in OBS", "One source per line, named as in OBS") }),
            ),
            with(
                lines("obs.app_sources", t("OBS-Quellen für Windows-Medien", "OBS sources for Windows media"), &c.obs.app_sources),
                json!({ "hilfe": t("Eine Quelle pro Zeile, Name wie in OBS", "One source per line, named as in OBS") }),
            ),
            secret("obs.password", t("Passwort von OBS", "OBS password"), &c.obs.password),
        ]),
        group(t("Programm", "Program"), vec![
            with(
                field("language", json!("Sprache / Language"), "auswahl", json!(c.language)),
                json!({ "optionen": [{ "id": "auto", "name": "Auto" }, { "id": "de", "name": "Deutsch" }, { "id": "en", "name": "English" }] }),
            ),
            with(number("max_bitrate_kbps", t("Höchste Bitrate", "Maximum bitrate"), c.max_bitrate_kbps, 64, 3200), json!({ "einheit": "kbit/s" })),
        ]),
    ])
}

fn enabled(c: &Config, key: &str) -> bool {
    match key {
        "jellyfin" => c.jellyfin.enabled,
        "emby" => c.emby.enabled,
        "plex" => c.plex.enabled,
        "subsonic" => c.subsonic.enabled,
        _ => c.system.enabled,
    }
}

/// Geänderte Werte vom Server übernehmen. Bei einem Fehler bleibt `c` unverändert.
pub fn apply(c: &mut Config, values: &Map<String, Value>) -> Result<(), String> {
    let mut n = c.clone();
    for (id, v) in values {
        let wrong = || trf!("Ungültiger Wert für {id}", "Invalid value for {id}");
        let on = || v.as_bool().ok_or_else(wrong);
        let text = || v.as_str().map(|s| s.trim().to_string()).ok_or_else(wrong);
        let num = |max: u32| v.as_f64().filter(|x| *x >= 0.0 && *x <= max as f64).map(|x| x.round() as u32).ok_or_else(wrong);
        let list = || Ok::<Vec<String>, String>(text()?.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect());
        match id.as_str() {
            "requests.enabled" => n.requests.enabled = on()?,
            "requests.max_per_user" => n.requests.max_per_user = num(1000)?,
            "requests.max_total" => n.requests.max_total = num(10000)?,
            "requests.max_minutes" => n.requests.max_minutes = num(1000)?,
            "requests.blocklist" => n.requests.blocklist = list()?,
            "active_source" => n.active_source = text()?,
            "jellyfin.enabled" => n.jellyfin.enabled = on()?,
            "emby.enabled" => n.emby.enabled = on()?,
            "plex.enabled" => n.plex.enabled = on()?,
            "plex.library" => n.plex.library = text()?,
            "subsonic.enabled" => n.subsonic.enabled = on()?,
            "system.enabled" => n.system.enabled = on()?,
            "system.app_filter" => n.system.app_filter = text()?,
            "obs.enabled" => n.obs.enabled = on()?,
            "obs.switch_monitoring" => n.obs.switch_monitoring = on()?,
            "obs.server_sources" => n.obs.server_sources = list()?,
            "obs.app_sources" => n.obs.app_sources = list()?,
            "language" => n.language = serde_json::from_value::<Sprache>(v.clone()).map_err(|_| wrong())?,
            "max_bitrate_kbps" => n.max_bitrate_kbps = num(3200)?.max(64),
            _ => return Err(trf!("Unbekannte Einstellung: {id}", "Unknown setting: {id}")),
        }
    }
    if values.contains_key("active_source") && !n.source_enabled(&n.active_source) {
        return Err(sprache::tr("Diese Quelle ist ausgeschaltet", "This source is switched off").into());
    }
    *c = n;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_without_secrets() {
        let mut c = Config::default();
        for s in [&mut c.jellyfin.password, &mut c.emby.api_key, &mut c.plex.token, &mut c.subsonic.password, &mut c.obs.password, &mut c.server.password, &mut c.requests.token] {
            *s = "GEHEIM".into();
        }
        let d = describe(&c);
        assert!(!d.to_string().contains("GEHEIM"));
        // jedes änderbare Feld lässt sich mit seinem eigenen Wert setzen
        for f in d.as_array().unwrap().iter().flat_map(|g| g["felder"].as_array().unwrap()) {
            let r = apply(&mut c, json!({ f["id"].as_str().unwrap(): f["wert"] }).as_object().unwrap());
            assert_eq!(r.is_ok(), f["art"] != "geheim", "{f}");
        }
        assert_eq!(describe(&c), d);
    }

    #[test]
    fn applies_only_known_values() {
        let mut c = Config::default();
        let mut set = |v: Value| apply(&mut c, v.as_object().unwrap()).map(|_| c.clone());
        let n = set(json!({ "requests.blocklist": " a \n\nb", "requests.max_minutes": 5.0, "emby.enabled": true, "active_source": "emby" })).unwrap();
        assert_eq!((n.requests.blocklist, n.requests.max_minutes, n.active_source.as_str()), (vec!["a".to_string(), "b".into()], 5, "emby"));
        for v in [json!({ "obs.password": "x" }), json!({ "jellyfin.url": "x" }), json!({ "port": 1 }), json!({ "active_source": "plex" }), json!({ "requests.max_total": -1 })] {
            assert!(set(v).is_err());
        }
        // ein Fehler, dann gilt auch der Rest nicht
        assert!(set(json!({ "max_bitrate_kbps": 128, "zzz": 1 })).is_err());
        assert_eq!(set(json!({})).unwrap().max_bitrate_kbps, 320);
    }
}
