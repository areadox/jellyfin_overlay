# Jellyfin Stream Music

[🇩🇪 Deutsch](README.md) · 🇬🇧 English

Plays music from your **Jellyfin, Emby, Plex or Navidrome/Subsonic server** directly in your stream. It comes with a control page as an OBS dock, a **“now playing” display** as an overlay and **song requests via channel points** through Streamer.bot.
In **Windows media** mode the overlay also shows what is currently playing in Spotify, Amazon Music, YouTube & co.

A single program (Rust, no installation needed) starts in the tray and provides a small local server with three pages:

| Page | Purpose | In OBS as |
|---|---|---|
| `http://127.0.0.1:8787/` | control: source, search, albums, artists, playlists, queue, volume, settings | custom browser dock |
| `http://127.0.0.1:8787/player` | plays the music | browser source with “Control audio via OBS” |
| `http://127.0.0.1:8787/overlay` | now-playing display with cover, title, progress, “Wunsch von …” (requested by …) | browser source (e.g. 620 × 180) |

Labels of the program itself are given here with their German names, followed by a translation where needed.

## Sources

| Source | Library & queue | Song requests | Login |
|---|---|---|---|
| **Jellyfin** | ✔ | ✔ | user name/password or API key |
| **Emby** | ✔ | ✔ | user name/password or API key |
| **Plex** | ✔ | ✔ | button “Mit Plex anmelden” (log in with Plex; token and server are filled in automatically) |
| **Navidrome / Subsonic** (also Gonic, Airsonic, Ampache …) | ✔ | ✔ | user name/password |
| **Windows media** (Spotify, Amazon Music, browser …) | – display and play/pause/next only | – | none |

Each source has its own tab in the settings. Choose the active source at the top of the control page or in the tray menu under **Quelle** (source). The queue may mix tracks from different servers.

**Windows media** (*Windows-Medien*) reads what Windows reports as current playback. You capture the sound in OBS directly from the app with **Application Audio Capture**; the player source stays muted. You choose which app is shown from a **dropdown** of the media apps currently running (Spotify, Amazon Music, Chrome …), in the settings or directly on the control page. That way a YouTube tab is not shown by accident. “Automatisch” (automatic) takes whatever Windows reports as current.

> Spotify and Amazon Music cannot be integrated directly as a library: Spotify's developer access requires Premium and is heavily restricted, and the Amazon Music API is only open to approved partners. The Windows media mode still covers both for the display.

## Features

- Search across titles, albums, artists and playlists; browse albums, artists and playlists
- Play, play next, append, instant mix (Jellyfin, Emby, Navidrome), 🎲 random mix (200 tracks)
- Queue with sorting/removing, shuffle, repeat (all / track)
- Music runs as **its own audio source in OBS**, with separate volume and optionally its own track
- Overlay hides when paused, long titles scroll, colour/size/alignment via URL
- **Song requests** via channel points with limits, blocklist and “Wunsch von …” in the overlay
- `nowplaying.txt` (“Artist – Title”) for an OBS text source
- Formats the OBS browser cannot play directly are transcoded to MP3 by the server automatically
- when the source changes, automatically unmutes or mutes the matching audio in OBS
- runs unobtrusively in the Windows tray, without a console window

## Setup

1. Put `jellyfin_overlay-windows-x64.exe` from the [Releases](https://github.com/areadox/jellyfin_overlay/releases) into its own folder and start it. The settings open on first start.
   The program runs without a console window in the **tray** (purple note icon): left-click opens the control page, right-click shows the menu (overlay preview, player, **Quelle** (source), **Songwünsche aktiv** (song requests active), settings, folder with `config.toml`, **Beenden** (quit)). Starting it a second time simply opens the control page.
2. In the settings, open the tab of your server, enter the login data, tick **aktiviert** (enabled) and click **Speichern & verbinden** (save & connect).
3. **Audio:** In OBS, create a *browser source* with `http://127.0.0.1:8787/player` and tick **“Control audio via OBS”**.
   “Shutdown source when not visible” must stay **off**. To hear the music yourself:
   Audio Mixer → Advanced Audio Properties → Audio Monitoring → “Monitor and Output”.
4. **Overlay:** second browser source with `http://127.0.0.1:8787/overlay` (size e.g. 620 × 180).
   Under “Allgemein & OBS” (general & OBS) there is a builder that generates the matching URL.
5. **Control:** OBS → Docks → Custom Browser Docks → `http://127.0.0.1:8787/`.

> Open only **one** player page at a time, otherwise the music plays twice.
> Without OBS, `/player` can also run in a normal browser tab (click “Audio aktivieren” (enable audio) once).

## Switching OBS audio automatically

So that only the right sound is in the stream when you change the source, the program automatically mutes and unmutes audio sources in OBS. It uses the built-in WebSocket interface of OBS (OBS 28 or later).

- **Music server active** (Jellyfin, Emby, Plex, Navidrome): player browser source audible, app captures muted
- **Windows media active:** app captures (e.g. Application Audio Capture of Spotify) audible, player muted

Setup:
1. OBS → **Tools → WebSocket Server Settings** → “Enable WebSocket server”; read the port and password under “Show Connect Info”.
2. In the settings, enter port and password in the tab **🎚 OBS-Ton** (OBS audio) and click **Verbinden & Quellen laden** (connect & load sources).
3. Assign each source (🎵 music server / 🪟 Windows media / do not control), tick **automatisch umschalten** (switch automatically), save.

Optionally, **Audioüberwachung mit umschalten** (switch audio monitoring too) also switches the monitoring. The active source is then set to “Monitor and Output” (you hear it yourself), the inactive one to “Monitor Off”.

Switching happens when you change the source on the control page or in the tray, and once at program start.

If you rename an assigned source in OBS, it appears struck through with ⚠ in the tab 🎚 OBS-Ton. Assign the source under its new name and save, then the old entry is removed. Until then the program still switches the other sources.

When you switch to Windows media, the music server player pauses and remembers whether it was playing. When you switch back, it continues at the same position, but only if it was playing before.

## Song requests via Streamer.bot (channel points)

Viewers redeem a channel point reward and write e.g. `Africa - Toto` or just `Africa`. The program searches the active source, picks the best match and queues it: after the current track and after requests that are already open, but before the rest of the queue.

1. Create the channel point reward “Songwunsch” (song request) **in Streamer.bot** (Platforms → Twitch → Channel Point Rewards) with “User Input Required”.
2. New action, trigger *Twitch → Channel Reward → Reward Redemption* with this reward.
3. Sub-action *Core → Network → Fetch URL*, variable name `songResult`:
   ```
   http://127.0.0.1:8787/sb/request?q=%rawInputUrlEncoded%&user=%user%
   ```
4. Sub-action *Twitch → Chat → Send Message*: `%songResult%`
5. Optional refund: *Core → Logic → If/Else*. If `songResult` starts with `FEHLER`, use *Reward Redemption Cancel* (points back), otherwise *Fulfill*.

The answer is always plain text for the chat (in German), e.g. “„Africa“ von Toto ist auf Platz 2 der Warteschlange 🎵” (“Africa” by Toto is number 2 in the queue). Errors start with `FEHLER:` (nothing found, already in the queue, too long, blocked, limit reached, requests off …).

Settings in the tab **🎤 Songwünsche** (song requests): on/off (also in the tray), max. open requests per viewer and in total, max. song length, blocklist and optionally a key (`&token=…` in the URL). You should set the key if the control page can be reached from your home network. With “Wunsch testen” (test request) you can try the search directly.

### Overlay parameters

| Parameter | Example | Effect |
|---|---|---|
| `accent` | `accent=00e5ff` | accent colour |
| `hide` | `hide=0` | stay visible when paused |
| `next` | `next=1` | show next track |
| `req` | `req=0` | hide “Wunsch von …” |
| `cover` | `cover=0` | hide cover |
| `align` | `align=right` | right-aligned |
| `scale` | `scale=1.3` | size |
| `bg` | `bg=0.5` | background opacity |
| `label` | `label=Music` | your own text instead of “Jetzt läuft” (now playing) |

## Configuration

`config.toml` is next to the .exe and is maintained through the control page. Settings from v0.0.1/0.0.2 are migrated automatically.

```toml
bind = "127.0.0.1"          # "0.0.0.0" = control also from your phone on the home network
port = 8787
active_source = "jellyfin"  # jellyfin | emby | plex | subsonic | system
volume = 0.5
max_bitrate_kbps = 320
nowplaying_file = "nowplaying.txt"

[jellyfin]
enabled = true
url = "http://192.168.1.10:8096"
username = "areadox"
password = ""
api_key = ""                # optional instead of password

[emby]                      # like [jellyfin]
[plex]                      # url, token, library
[subsonic]                  # url, username, password

[system]
enabled = true
app_filter = ""             # app ID from the dropdown, empty = automatic

[obs]
enabled = false
host = "127.0.0.1"
port = 4455
password = ""
server_sources = []         # e.g. ["Music Player"]
app_sources = []            # e.g. ["Spotify Audio"]
switch_monitoring = false   # switch audio monitoring too

[requests]
enabled = true
max_per_user = 2
max_total = 0
max_minutes = 8
blocklist = []
token = ""
```

## Building it yourself

```bash
cargo build --release
cargo test
```

The GitHub workflow creates Windows and Linux builds on every push to `main`. A release is created with `[release]` in the commit message or manually via “Run workflow”.

## Download

Ready-made files are available under [Releases](https://github.com/areadox/jellyfin_overlay/releases):
`jellyfin_overlay-windows-x64.exe` (Windows) or `jellyfin_overlay-linux-x64` (Linux).

## Note on music licensing

On Twitch you may only play tracks you hold the rights to (your own music, royalty-free/stream-friendly music). Otherwise you risk muted VODs or DMCA notices. This applies especially to song requests: maintain the blocklist, or offer only a library of cleared music.

## Licence

Copyright (C) 2026 areadox

Jellyfin Stream Music is free software: you may redistribute and modify it under the terms of the **GNU General Public License, version 3** or (at your option) any later version – also commercially. Anyone who distributes a modified version must also publish its source code under the GPL. Jellyfin Stream Music is provided without any warranty. You can find the full text in [LICENSE](LICENSE).
