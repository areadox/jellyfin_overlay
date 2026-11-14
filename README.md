# Jellyfin Stream Music

Spielt Musik aus deinem **Jellyfin**-Server direkt in deinem Stream ab – mit Steuerung als OBS-Dock und einer **„Jetzt läuft“-Anzeige** als Overlay.

Ein einzelnes Programm (Rust, keine Installation nötig) startet im Tray einen kleinen lokalen Server mit drei Seiten:

| Seite | Zweck | In OBS als |
|---|---|---|
| `http://127.0.0.1:8787/` | Steuerung: Suche, Alben, Künstler, Playlists, Warteschlange, Lautstärke | Benutzerdefiniertes Browser-Dock |
| `http://127.0.0.1:8787/player` | spielt die Musik ab | Browserquelle mit „Audio über OBS steuern“ |
| `http://127.0.0.1:8787/overlay` | Now-Playing-Anzeige mit Cover, Titel, Fortschritt | Browserquelle (z. B. 620 × 180) |

## Funktionen

- Anmeldung per Benutzername/Passwort **oder** API-Schlüssel
- Suche über Titel, Alben, Künstler und Playlists; Alben/Künstler/Playlists durchblättern
- Abspielen, als Nächstes einreihen, anhängen, Instant-Mix, 🎲 Zufallsmix (200 Titel aus der Bibliothek)
- Warteschlange mit Sortieren/Entfernen, Zufallswiedergabe, Wiederholen (alle / Titel)
- Musik läuft als **eigene Audioquelle in OBS** – getrennt regelbar, eigene Spur möglich
- Overlay blendet sich bei Pause automatisch aus, langer Titel läuft als Laufschrift, Farbe/Größe/Ausrichtung per URL einstellbar
- `nowplaying.txt` („Interpret – Titel“) für eine OBS-Textquelle
- läuft unauffällig im Windows-Tray, ohne Konsolenfenster
- Formate, die der OBS-Browser nicht direkt kann, transkodiert Jellyfin automatisch zu MP3

## Einrichtung

1. `jellyfin_overlay-windows-x64.exe` aus den [Releases](https://github.com/areadox/jellyfin_overlay/releases) in einen eigenen Ordner legen und starten. Beim ersten Start öffnet sich die Einstellungsseite.
   Das Programm läuft ohne Konsolenfenster im **Tray** (violettes Notensymbol): Linksklick öffnet die Steuerung, Rechtsklick zeigt das Menü (Overlay-Vorschau, Player, Ordner mit `config.toml`, **Beenden**). Ein zweiter Start öffnet einfach die Steuerung.
2. Jellyfin-Adresse (z. B. `http://192.168.1.10:8096`), Benutzername und Passwort eintragen → **Speichern & verbinden**.
3. **Audio:** In OBS eine *Browserquelle* mit `http://127.0.0.1:8787/player` anlegen und **„Audio über OBS steuern“** anhaken.
   „Quelle herunterfahren, wenn nicht sichtbar“ muss **aus** bleiben. Damit du die Musik selbst hörst:
   Audiomixer → Erweiterte Audioeigenschaften → Audioüberwachung → „Überwachen und ausgeben“.
4. **Overlay:** Zweite Browserquelle mit `http://127.0.0.1:8787/overlay` (Größe z. B. 620 × 180).
   Die Einstellungsseite hat einen Baukasten, der die passende URL erzeugt.
5. **Steuerung:** OBS → Docks → Benutzerdefinierte Browser-Docks → `http://127.0.0.1:8787/`.

> Nur **eine** Player-Seite gleichzeitig öffnen, sonst läuft die Musik doppelt.
> Ohne OBS kann `/player` auch in einem normalen Browser-Tab laufen (einmal „Audio aktivieren“ klicken).

### Overlay-Parameter

| Parameter | Beispiel | Wirkung |
|---|---|---|
| `accent` | `accent=00e5ff` | Akzentfarbe |
| `hide` | `hide=0` | auch bei Pause sichtbar lassen |
| `next` | `next=1` | nächsten Titel anzeigen |
| `cover` | `cover=0` | Cover ausblenden |
| `align` | `align=right` | rechtsbündig |
| `scale` | `scale=1.3` | Größe |
| `bg` | `bg=0.5` | Deckkraft des Hintergrunds |
| `label` | `label=Musik` | eigener Text statt „Jetzt läuft“ |

## Konfiguration

`config.toml` liegt neben der .exe und wird über die Steuerseite gepflegt:

```toml
bind = "127.0.0.1"        # "0.0.0.0" = Steuerung auch vom Handy im Heimnetz
port = 8787
jellyfin_url = "http://192.168.1.10:8096"
username = "areadox"
password = ""
api_key = ""              # optional statt Passwort
volume = 0.5
max_bitrate_kbps = 320
nowplaying_file = "nowplaying.txt"
```

## Selbst bauen

```bash
cargo build --release
```

Windows- und Linux-Builds erstellt der GitHub-Workflow bei jedem Push auf `main`; ein Release entsteht bei `[release]` in der Commit-Nachricht oder manuell über „Run workflow“.

## Download

Fertige Dateien gibt es unter [Releases](https://github.com/areadox/jellyfin_overlay/releases):
`jellyfin_overlay-windows-x64.exe` (Windows) bzw. `jellyfin_overlay-linux-x64` (Linux).

## Hinweis zur Musiklizenz

Auf Twitch dürfen nur Titel laufen, für die du die Rechte hast (eigene Musik, lizenzfreie/streamfreundliche Musik). Andernfalls drohen stummgeschaltete VODs oder DMCA-Meldungen.
