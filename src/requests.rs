//! Songwünsche (z. B. per Kanalpunkte über Streamer.bot):
//! Suche in der aktiven Bibliothek, Auswahl des besten Treffers, Prüfung der Limits.

use crate::sprache::tr;
use crate::trf;
use crate::config::RequestConfig;
use crate::player::Player;
use crate::sources::Track;

pub fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Suchvarianten: ganze Eingabe, dann Teile von „Titel - Interpret“ / „Titel von Interpret“ / „Titel by Interpret“
pub fn search_variants(q: &str) -> Vec<String> {
    let q = q.trim();
    let mut out = vec![q.to_string()];
    for sep in [" - ", " – ", " — ", " von ", " by ", " | ", " / "] {
        if let Some((a, b)) = q.split_once(sep) {
            for part in [a, b] {
                let p = part.trim();
                if p.len() >= 2 && !out.iter().any(|x| x == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    let n = normalize(q);
    if n != q.to_lowercase() && !n.is_empty() && !out.contains(&n) {
        out.push(n);
    }
    out
}

const EXTRA_WORDS: [&str; 8] = ["live", "remix", "karaoke", "instrumental", "acoustic", "demo", "edit", "version"];

/// Punktzahl, wie gut ein Titel zur Eingabe passt (None = passt nicht)
pub fn score(query: &str, t: &Track) -> Option<i32> {
    let q = normalize(query);
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let title = normalize(&t.title);
    let hay = format!("{} {} {}", title, normalize(&t.artist), normalize(&t.album));
    let hay_words: Vec<&str> = hay.split_whitespace().collect();
    let matched = tokens.iter().filter(|tok| hay_words.iter().any(|w| w == *tok || (tok.len() >= 4 && w.starts_with(*tok)))).count();
    if matched * 2 < tokens.len() {
        return None;
    }
    let mut s = matched as i32 * 10;
    if matched == tokens.len() {
        s += 15;
    }
    if !title.is_empty() && q.contains(&title) {
        s += 12;
    }
    if title == q {
        s += 10;
    }
    for w in EXTRA_WORDS {
        if title.split_whitespace().any(|x| x == w) && !tokens.contains(&w) {
            s -= 4;
        }
    }
    Some(s)
}

pub fn blocked(cfg: &RequestConfig, t: &Track) -> bool {
    let hay = format!("{} {} {}", t.title, t.artist, t.album).to_lowercase();
    cfg.blocklist.iter().map(|b| b.trim().to_lowercase()).filter(|b| !b.is_empty()).any(|b| hay.contains(&b))
}

/// Besten passenden Titel wählen. Gibt Fehlertext zurück, wenn nichts Erlaubtes passt.
pub fn pick(cfg: &RequestConfig, query: &str, candidates: Vec<Track>) -> Result<Track, String> {
    if candidates.is_empty() {
        return Err(trf!("Zu „{}“ wurde nichts gefunden.", "Nothing found for “{}”.", query.trim()));
    }
    let mut scored: Vec<(i32, usize, Track)> =
        candidates.into_iter().enumerate().filter_map(|(i, t)| score(query, &t).map(|s| (s, i, t))).collect();
    if scored.is_empty() {
        return Err(trf!("Zu „{}“ wurde nichts Passendes gefunden.", "No suitable match found for “{}”.", query.trim()));
    }
    // beste Punktzahl zuerst, bei Gleichstand die Reihenfolge des Servers
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut reason = String::new();
    for (_, _, t) in scored {
        if blocked(cfg, &t) {
            reason = tr("Dieser Titel ist für Wünsche gesperrt.", "This track is blocked for requests.").into();
            continue;
        }
        if cfg.max_minutes > 0 && t.duration > (cfg.max_minutes as f64) * 60.0 {
            reason = trf!("„{}“ ist länger als {} Minuten.", "“{}” is longer than {} minutes.", t.title, cfg.max_minutes);
            continue;
        }
        return Ok(t);
    }
    Err(reason)
}

/// Prüft Limits und reiht den Titel ein. Gibt die Chat-Antwort zurück.
pub fn enqueue(cfg: &RequestConfig, p: &mut Player, mut t: Track, user: &str) -> Result<String, String> {
    let upcoming = p.upcoming();
    let user_l = user.to_lowercase();
    if p.current().is_some_and(|c| c.source == t.source && c.id == t.id) {
        return Err(trf!("„{}“ läuft gerade schon.", "“{}” is already playing.", t.title));
    }
    if p.queue[upcoming.clone()].iter().any(|q| q.source == t.source && q.id == t.id) {
        return Err(trf!("„{}“ steht schon in der Warteschlange.", "“{}” is already in the queue.", t.title));
    }
    let pending_user = p.queue[upcoming.clone()]
        .iter()
        .filter(|q| q.requested_by.as_deref().is_some_and(|u| u.to_lowercase() == user_l))
        .count() as u32;
    if !user.is_empty() && cfg.max_per_user > 0 && pending_user >= cfg.max_per_user {
        return Err(trf!(
            "@{user} du hast schon {pending_user} Wunsch{} offen – warte, bis einer gespielt wurde.", "@{user} you already have {pending_user} open request{} – wait until one has been played.",
            if pending_user == 1 { "" } else { tr("e", "s") }
        ));
    }
    let pending_total = p.queue[upcoming.clone()].iter().filter(|q| q.requested_by.is_some()).count() as u32;
    if cfg.max_total > 0 && pending_total >= cfg.max_total {
        return Err(tr("Die Wunschliste ist gerade voll.", "The request list is full at the moment.").into());
    }

    t.requested_by = Some(if user.is_empty() { "Chat".into() } else { user.to_string() });
    let label = if t.artist.is_empty() { trf!("„{}“", "“{}”", t.title) } else { trf!("„{}“ von {}", "“{}” by {}", t.title, t.artist) };

    if p.index.is_none() {
        p.queue.push(t);
        let at = p.queue.len() - 1;
        p.start(at);
        return Ok(trf!("{label} läuft jetzt 🎵", "{label} is playing now 🎵"));
    }
    // Nach dem letzten offenen Wunsch einreihen (Wünsche der Reihe nach), sonst direkt als Nächstes
    let at = upcoming
        .clone()
        .rev()
        .find(|&i| p.queue[i].requested_by.is_some())
        .map(|i| i + 1)
        .unwrap_or(upcoming.start);
    p.queue.insert(at, t);
    let place = at - p.index.unwrap_or(0);
    Ok(if place == 1 {
        trf!("{label} kommt als Nächstes 🎵", "{label} is up next 🎵")
    } else {
        trf!("{label} ist auf Platz {place} der Warteschlange 🎵", "{label} is number {place} in the queue 🎵")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tr(id: &str, title: &str, artist: &str, dur: f64) -> Track {
        Track::new("jellyfin", id, title.into(), artist.into(), "Album".into(), dur, None)
    }

    #[test]
    fn picks_best_match() {
        let cfg = RequestConfig::default();
        let c = vec![tr("1", "Africa (Live)", "Toto", 200.0), tr("2", "Africa", "Toto", 290.0), tr("3", "Rosanna", "Toto", 300.0)];
        assert_eq!(pick(&cfg, "Africa - Toto", c).unwrap().id, "2");
    }

    #[test]
    fn respects_limits() {
        let mut cfg = RequestConfig { max_minutes: 4, ..Default::default() };
        let c = vec![tr("1", "Long Song", "X", 600.0)];
        assert!(pick(&cfg, "long song", c).is_err());
        cfg.blocklist = vec!["Badword".into()];
        let c = vec![tr("2", "Badword Anthem", "X", 100.0)];
        assert!(pick(&cfg, "badword anthem", c).is_err());
    }

    #[test]
    fn queue_order_and_user_limit() {
        let cfg = RequestConfig { max_per_user: 1, ..Default::default() };
        let mut p = Player::new(0.5);
        p.queue = vec![tr("a", "A", "X", 100.0), tr("b", "B", "X", 100.0), tr("c", "C", "X", 100.0)];
        p.start(0);
        let r = enqueue(&cfg, &mut p, tr("r1", "R1", "Y", 100.0), "anna").unwrap();
        assert!(r.contains("als Nächstes"), "{r}");
        let r = enqueue(&cfg, &mut p, tr("r2", "R2", "Y", 100.0), "bob").unwrap();
        assert!(r.contains("Platz 2"), "{r}");
        assert!(enqueue(&cfg, &mut p, tr("r3", "R3", "Y", 100.0), "Anna").is_err());
        assert!(enqueue(&cfg, &mut p, tr("b", "B", "X", 100.0), "carl").is_err());
        let ids: Vec<_> = p.queue.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "r1", "r2", "b", "c"]);
    }

    #[test]
    fn variants() {
        let v = search_variants("Africa - Toto");
        assert!(v.contains(&"Africa".to_string()) && v.contains(&"Toto".to_string()));
    }
}
