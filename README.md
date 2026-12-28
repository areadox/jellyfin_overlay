# Jellyfin Stream Music

🇩🇪 Deutsch · [🇬🇧 English](README.en.md)

Spielt Musik von deinem **Jellyfin-, Emby-, Plex- oder Navidrome/Subsonic-Server** direkt in deinem Stream ab. Dazu gibt es eine Steuerung als OBS-Dock, eine **„Jetzt läuft“-Anzeige** als Overlay und **Songwünsche** aus Chat und Kanalpunkten, über Streamer.bot oder den [Simulat-Streamer](https://github.com/areadox/simulat-streamer).
Im Modus **Windows-Medien** zeigt das Overlay außerdem an, was gerade in Spotify, Amazon Music, YouTube & Co. läuft.

Das Programm (Rust, mit Installer oder als einzelne Datei) startet im Tray und stellt einen kleinen lokalen Server mit drei Seiten bereit:

| Seite | Zweck | In OBS als |
|---|---|---|
| `http://127.0.0.1:8787/` | Steuerung: Quelle, Suche, Alben, Künstler, Playlists, Warteschlange, Lautstärke, Einstellungen | Benutzerdefiniertes Browser-Dock |
| `http://127.0.0.1:8787/player` | spielt die Musik ab | Browserquelle mit „Audio über OBS steuern“ |
| `http://127.0.0.1:8787/overlay` | Now-Playing-Anzeige mit Cover, Titel, Fortschritt, „Wunsch von …“ | Browserquelle (z. B. 620 × 180) |

Programm, Steuerung, Overlay und Chat-Antworten gibt es auf Deutsch und Englisch. Voreingestellt richten sie sich nach der Systemsprache; umstellen geht unter **Einstellungen → Allgemein & OBS → Sprache / Language**.

## Quellen

| Quelle | Bibliothek & Warteschlange | Songwünsche | Anmeldung |
|---|---|---|---|
| **Jellyfin** | ✔ | ✔ | Benutzername/Passwort oder API-Schlüssel |
| **Emby** | ✔ | ✔ | Benutzername/Passwort oder API-Schlüssel |
| **Plex** | ✔ | ✔ | Knopf „Mit Plex anmelden“ (Token und Server werden automatisch eingetragen) |
| **Navidrome / Subsonic** (auch Gonic, Airsonic, Ampache …) | ✔ | ✔ | Benutzername/Passwort |
| **Windows-Medien** (Spotify, Amazon Music, Browser …) | – nur Anzeige und Play/Pause/Weiter | – | keine |

Jede Quelle hat in den Einstellungen einen eigenen Reiter. Die aktive Quelle wählst du oben in der Steuerung oder im Tray-Menü unter **Quelle**. Die Warteschlange darf Titel aus verschiedenen Servern mischen.

**Windows-Medien** liest aus, was Windows als laufende Wiedergabe meldet. Den Ton nimmst du dabei in OBS per **Anwendungsaudioaufnahme** direkt von der App auf, die Player-Quelle bleibt stumm. Welche App angezeigt wird, wählst du per **Dropdown** aus den gerade laufenden Medien-Apps aus (Spotify, Amazon Music, Chrome …). Das geht in den Einstellungen und direkt in der Steuerung. So wird nicht versehentlich ein YouTube-Tab angezeigt. „Automatisch“ nimmt, was Windows als aktuell meldet.

> Spotify und Amazon Music lassen sich nicht direkt als Bibliothek einbinden: Spotifys Entwicklerzugang erfordert Premium und ist stark eingeschränkt, und die Amazon-Music-API ist nur für freigegebene Partner zugänglich. Der Modus Windows-Medien deckt beide trotzdem für die Anzeige ab.

## Funktionen

- Suche über Titel, Alben, Künstler und Playlists; Alben, Künstler und Playlists durchblättern
- Abspielen, als Nächstes einreihen, anhängen, Instant-Mix (Jellyfin, Emby, Navidrome), 🎲 Zufallsmix (200 Titel)
- Warteschlange mit Sortieren/Entfernen, Zufallswiedergabe, Wiederholen (alle / Titel)
- Musik läuft als **eigene Audioquelle in OBS**, getrennt regelbar, eigene Spur möglich
- Overlay blendet sich bei Pause aus, lange Titel laufen als Laufschrift, Farbe/Größe/Ausrichtung per URL
- **Songwünsche** über Kanalpunkte mit Limits, Sperrliste und „Wunsch von …“ im Overlay
- `nowplaying.txt` („Interpret – Titel“) für eine OBS-Textquelle
- Formate, die der OBS-Browser nicht direkt kann, transkodiert der Server automatisch zu MP3
- schaltet beim Quellenwechsel den passenden Ton in OBS automatisch hörbar bzw. stumm
- läuft unauffällig im Windows-Tray, ohne Konsolenfenster

## Installation

**`Jellyfin-Stream-Music-Setup.exe`** installiert das Programm ohne Admin-Rechte nach `%LOCALAPPDATA%\Programs\Jellyfin Stream Music`, mit Eintrag im Startmenü und auf Wunsch mit Desktop-Verknüpfung und Autostart. Deinstallieren geht über *Windows-Einstellungen → Apps*. Der Installer ist nicht signiert, deshalb kann Windows beim Start warnen: *Weitere Informationen → Trotzdem ausführen*.

**Umstieg von der einzelnen Datei:** Lass das Programm beim Installieren einfach laufen. Der Installer findet es, beendet es und übernimmt die Einstellungen samt Anmeldungen (`config.toml`). Läuft es nicht, sucht er auf dem Desktop, in Downloads und in Dokumente; sonst wählst du die Datei selbst aus. Eine Autostart-Verknüpfung auf die alte Datei zeigt danach auf das installierte Programm. Die Adressen in OBS bleiben gleich, die alte Datei kannst du löschen. Nur wenn du `nowplaying.txt` als Textquelle nutzt, stelle sie auf den neuen Ordner um.

**Update:** neuen Installer starten, die Einstellungen bleiben. Welche Version läuft, steht oben rechts in der Steuerung.

**Ohne Installation:** `jellyfin_overlay-windows-x64.exe` in einen eigenen Ordner legen und starten.

## Einrichtung

1. `Jellyfin-Stream-Music-Setup.exe` aus den [Releases](https://github.com/areadox/jellyfin_overlay/releases) starten und installieren (siehe [Installation](#installation)). Beim ersten Start öffnen sich die Einstellungen.
   Das Programm läuft ohne Konsolenfenster im **Tray** (violettes Notensymbol): Linksklick öffnet die Steuerung, Rechtsklick zeigt das Menü (Overlay-Vorschau, Player, **Quelle**, **Songwünsche aktiv**, Einstellungen, Ordner mit `config.toml`, **Beenden**). Ein zweiter Start öffnet einfach die Steuerung.
2. In den Einstellungen den Reiter deines Servers öffnen, Zugangsdaten eintragen, **aktiviert** anhaken und **Speichern & verbinden** klicken.
3. **Audio:** In OBS eine *Browserquelle* mit `http://127.0.0.1:8787/player` anlegen und **„Audio über OBS steuern“** anhaken.
   „Quelle herunterfahren, wenn nicht sichtbar“ muss **aus** bleiben. Damit du die Musik selbst hörst:
   Audiomixer → Erweiterte Audioeigenschaften → Audioüberwachung → „Überwachen und ausgeben“.
4. **Overlay:** Zweite Browserquelle mit `http://127.0.0.1:8787/overlay` (Größe z. B. 620 × 180).
   Unter „Allgemein & OBS“ gibt es einen Baukasten, der die passende URL erzeugt.
5. **Steuerung:** OBS → Docks → Benutzerdefinierte Browser-Docks → `http://127.0.0.1:8787/`.

> Nur **eine** Player-Seite gleichzeitig öffnen, sonst läuft die Musik doppelt.
> Ohne OBS kann `/player` auch in einem normalen Browser-Tab laufen (einmal „Audio aktivieren“ klicken).

## OBS-Ton automatisch umschalten

Damit beim Wechsel der Quelle immer nur der passende Ton im Stream ist, schaltet das Programm Audioquellen in OBS automatisch stumm bzw. hörbar. Dafür nutzt es die eingebaute WebSocket-Schnittstelle von OBS (ab OBS 28).

- **Musikserver aktiv** (Jellyfin, Emby, Plex, Navidrome): Player-Browserquelle hörbar, App-Aufnahmen stumm
- **Windows-Medien aktiv:** App-Aufnahmen (z. B. Anwendungsaudioaufnahme von Spotify) hörbar, Player stumm

Einrichtung:
1. OBS → **Werkzeuge → WebSocket-Servereinstellungen** → „WebSocket-Server aktivieren“, unter „Verbindungsinformationen anzeigen“ Port und Passwort ablesen.
2. In den Einstellungen im Reiter **🎚 OBS-Ton** Port und Passwort eintragen und **Verbinden & Quellen laden** klicken.
3. Jede Quelle zuordnen (🎵 Musikserver / 🪟 Windows-Medien / nicht steuern), **automatisch umschalten** anhaken, speichern.

Optional schaltet **Audioüberwachung mit umschalten** auch das Monitoring um. Die aktive Quelle steht dann auf „Überwachen und ausgeben“ (du hörst sie selbst), die inaktive auf „Überwachung aus“.

Das Umschalten passiert beim Quellenwechsel in der Steuerung oder im Tray sowie einmal beim Programmstart.

Benennst du eine zugeordnete Quelle in OBS um, erscheint sie im Reiter 🎚 OBS-Ton durchgestrichen mit ⚠. Ordne die Quelle unter ihrem neuen Namen zu und speichere, dann wird der alte Eintrag entfernt. Bis dahin schaltet das Programm die übrigen Quellen trotzdem um.

Beim Wechsel auf Windows-Medien hält der Musikserver-Player an und merkt sich, ob er lief. Beim Zurückwechseln spielt er an derselben Stelle weiter, aber nur, wenn er vorher lief.

## Mit dem Simulat-Streamer verbinden (freiwillig)

Nutzt du den [Simulat-Streamer](https://github.com/areadox/simulat-streamer), verbindest du das Programm direkt damit. Ohne Server läuft alles wie bisher.

1. In den Einstellungen den Reiter **🔗 Simulat-Streamer** öffnen, Adresse des Servers und Overlay-Passwort eintragen, **verbinden** anhaken und speichern. Die Adresse steht im Server unter **Dienste → Meine Tools**. Die Einstellungen des Programms kannst du danach auch im Server ändern, unter **Dienste → Jellyfin Stream Music** (ab 0.0.8). Passwörter, Tokens und die Adressen deiner Musikserver bleiben im Programm.
2. Im Server auf der Karte **Jellyfin Stream Music** unter **Einstellungen** festlegen, was erlaubt ist: Songwünsche im Chat (`!sr`), Songwünsche mit einer Kanalpunkte-Belohnung, das laufende Lied auf Nachfrage (`!song`). Anfangs ist alles aus.

Klappt ein Wunsch mit Kanalpunkten nicht, bekommt der Zuschauer auf Wunsch seine Punkte zurück. In Actions kannst du außerdem Play, Pause, Weiter, Zurück, Lautstärke und Wünsche an/aus steuern und auf ein neues Lied reagieren. Limits und Sperrliste gelten weiter aus dem Reiter **🎤 Songwünsche**.

> Nutzt du noch eine Streamer.bot-Action für Songwünsche, schalte sie aus. Sonst wird jeder Wunsch doppelt eingereiht.

## Songwünsche über Streamer.bot (Kanalpunkte)

Zuschauer lösen eine Kanalpunkte-Belohnung ein und schreiben z. B. `Africa - Toto` oder nur `Africa`. Das Programm sucht in der aktiven Quelle, wählt den besten Treffer und reiht ihn ein: hinter den aktuellen Titel und hinter die bereits offenen Wünsche, aber vor die restliche Warteschlange.

1. Kanalpunkte-Belohnung „Songwunsch“ **in Streamer.bot anlegen** (Platforms → Twitch → Channel Point Rewards) mit „Benutzer muss Text eingeben“.
2. Neue Action, Trigger *Twitch → Channel Reward → Reward Redemption* mit dieser Belohnung.
3. Sub-Action *Core → Network → Fetch URL*, Variablenname `songResult`:
   ```
   http://127.0.0.1:8787/sb/request?q=%rawInputUrlEncoded%&user=%user%
   ```
4. Sub-Action *Twitch → Chat → Send Message*: `%songResult%`
5. Optional Rückerstattung: *Core → Logic → If/Else*. Beginnt `songResult` mit `FEHLER` (bei englischer Einstellung `ERROR`), folgt *Reward Redemption Cancel* (Punkte zurück), sonst *Fulfill*.

Die Antwort ist immer Klartext für den Chat, z. B. „„Africa“ von Toto ist auf Platz 2 der Warteschlange 🎵“. Fehler beginnen mit `FEHLER:`, auf Englisch mit `ERROR:` (nichts gefunden, schon in der Warteschlange, zu lang, gesperrt, Limit erreicht, Wünsche aus …).

Einstellungen im Reiter **🎤 Songwünsche**: an/aus (auch im Tray), max. offene Wünsche pro Zuschauer und insgesamt, max. Songlänge, Sperrliste und optional ein Schlüssel (`&token=…` in der URL). Den Schlüssel solltest du setzen, wenn die Steuerung im Heimnetz erreichbar ist. Mit „Wunsch testen“ kannst du die Suche direkt ausprobieren.

### Overlay-Parameter

| Parameter | Beispiel | Wirkung |
|---|---|---|
| `accent` | `accent=00e5ff` | Akzentfarbe |
| `hide` | `hide=0` | auch bei Pause sichtbar lassen |
| `next` | `next=1` | nächsten Titel anzeigen |
| `req` | `req=0` | „Wunsch von …“ ausblenden |
| `cover` | `cover=0` | Cover ausblenden |
| `align` | `align=right` | rechtsbündig |
| `scale` | `scale=1.3` | Größe |
| `bg` | `bg=0.5` | Deckkraft des Hintergrunds |
| `label` | `label=Musik` | eigener Text statt „Jetzt läuft“ |

## Konfiguration

`config.toml` liegt neben der .exe und wird über die Steuerseite gepflegt. Einstellungen aus v0.0.1/0.0.2 werden automatisch übernommen.

```toml
bind = "127.0.0.1"          # "0.0.0.0" = Steuerung auch vom Handy im Heimnetz
port = 8787
active_source = "jellyfin"  # jellyfin | emby | plex | subsonic | system
language = "auto"           # auto | de | en
volume = 0.5
max_bitrate_kbps = 320
nowplaying_file = "nowplaying.txt"

[jellyfin]
enabled = true
url = "http://192.168.1.10:8096"
username = "areadox"
password = ""
api_key = ""                # optional statt Passwort

[emby]                      # wie [jellyfin]
[plex]                      # url, token, library
[subsonic]                  # url, username, password

[system]
enabled = true
app_filter = ""             # App-ID aus dem Dropdown, leer = automatisch

[obs]
enabled = false
host = "127.0.0.1"
port = 4455
password = ""
server_sources = []         # z. B. ["Musik Player"]
app_sources = []            # z. B. ["Spotify Ton"]
switch_monitoring = false   # Audioüberwachung mit umschalten

[requests]
enabled = true
max_per_user = 2
max_total = 0
max_minutes = 8
blocklist = []
token = ""

[server]                    # Simulat-Streamer, freiwillig
enabled = false
url = ""                    # z. B. "ws://192.168.1.20:8080/u/name"
password = ""               # Overlay-Passwort des Servers
```

## Selbst bauen

```bash
cargo build --release
cargo test
```

Den Installer baut [Inno Setup](https://jrsoftware.org/isinfo.php) unter Windows: `iscc /DMyAppVersion=0.0.9 installer\jellyfin-stream-music.iss`

Windows- und Linux-Builds erstellt der GitHub-Workflow bei jedem Push auf `main`. Ein Release entsteht bei `[release]` in der Commit-Nachricht oder manuell über „Run workflow“.

## Download

Fertige Dateien gibt es unter [Releases](https://github.com/areadox/jellyfin_overlay/releases):
`Jellyfin-Stream-Music-Setup.exe` (Windows, Installer), `jellyfin_overlay-windows-x64.exe` (Windows, ohne Installation) bzw. `jellyfin_overlay-linux-x64` (Linux).

## Hinweis zur Musiklizenz

Auf Twitch dürfen nur Titel laufen, für die du die Rechte hast (eigene Musik, lizenzfreie/streamfreundliche Musik). Andernfalls drohen stummgeschaltete VODs oder DMCA-Meldungen. Das gilt besonders für Songwünsche: Pflege die Sperrliste bzw. biete nur eine Bibliothek mit freigegebener Musik an.

## Unterstützen

Wenn dir das Programm hilft, freue ich mich über einen Kaffee: [ko-fi.com/areadox](https://ko-fi.com/areadox) – freiwillig und ohne Gegenleistung.

## Lizenz

Copyright (C) 2026 areadox

Jellyfin Stream Music ist freie Software: Sie dürfen es unter den Bedingungen der **GNU General Public License, Version 3** oder (nach Ihrer Wahl) jeder späteren Version weitergeben und verändern – auch gewerblich. Wer eine veränderte Version weitergibt, muss deren Quellcode ebenfalls unter der GPL offenlegen. Jellyfin Stream Music wird ohne jede Gewährleistung bereitgestellt. Den vollständigen Text finden Sie in [LICENSE](LICENSE).
