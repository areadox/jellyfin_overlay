# Jellyfin Stream Music

[🇩🇪 Deutsch](README.md) · 🇬🇧 English

Plays music from your **Jellyfin, Emby, Plex or Navidrome/Subsonic server** directly in your stream. It comes with a control page as an OBS dock, a **“now playing” display** as an overlay and **song requests** from chat and channel points, through Streamer.bot or [Simulat-Streamer](https://github.com/areadox/simulat-streamer).
In **Windows media** mode the overlay also shows what is currently playing in Spotify, Amazon Music, YouTube & co.

The program (Rust, with an installer or as a single file) starts in the tray and provides a small local server with three pages:

| Page | Purpose | In OBS as |
|---|---|---|
| `http://127.0.0.1:8787/` | control: source, search, albums, artists, playlists, queue, volume, settings | custom browser dock |
| `http://127.0.0.1:8787/player` | plays the music | browser source with “Control audio via OBS” |
| `http://127.0.0.1:8787/overlay` | now-playing display with cover, title, progress, “Requested by …” | browser source (e.g. 620 × 180) |

The program, control page, overlay and chat replies are available in German and English. By default they follow the system language; change it under **Settings → General & OBS → Sprache / Language**.

## Sources

| Source | Library & queue | Song requests | Login |
|---|---|---|---|
| **Jellyfin** | ✔ | ✔ | user name/password or API key |
| **Emby** | ✔ | ✔ | user name/password or API key |
| **Plex** | ✔ | ✔ | button “Sign in with Plex” (token and server are filled in automatically) |
| **Navidrome / Subsonic** (also Gonic, Airsonic, Ampache …) | ✔ | ✔ | user name/password |
| **Windows media** (Spotify, Amazon Music, browser …) | – display and play/pause/next only | – | none |

Each source has its own tab in the settings. Choose the active source at the top of the control page or in the tray menu under **Source**. The queue may mix tracks from different servers.

**Windows media** reads what Windows reports as current playback. You capture the sound in OBS directly from the app with **Application Audio Capture**; the player source stays muted. You choose which app is shown from a **dropdown** of the media apps currently running (Spotify, Amazon Music, Chrome …), in the settings or directly on the control page. That way a YouTube tab is not shown by accident. “Automatic” takes whatever Windows reports as current.

> Spotify and Amazon Music cannot be integrated directly as a library: Spotify's developer access requires Premium and is heavily restricted, and the Amazon Music API is only open to approved partners. The Windows media mode still covers both for the display.

## Features

- Search across titles, albums, artists and playlists; browse albums, artists and playlists
- Play, play next, append, instant mix (Jellyfin, Emby, Navidrome), 🎲 random mix (200 tracks)
- Queue with sorting/removing, shuffle, repeat (all / track)
- Music runs as **its own audio source in OBS**, with separate volume and optionally its own track
- Overlay hides when paused, long titles scroll, colour/size/alignment via URL
- **Song requests** via channel points with limits, blocklist and “Requested by …” in the overlay
- `nowplaying.txt` (“Artist – Title”) for an OBS text source
- Formats the OBS browser cannot play directly are transcoded to MP3 by the server automatically
- when the source changes, automatically unmutes or mutes the matching audio in OBS
- runs unobtrusively in the Windows tray, without a console window

## Installation

**`Jellyfin-Stream-Music-Setup.exe`** installs the program without admin rights to `%LOCALAPPDATA%\Programs\Jellyfin Stream Music`, with a Start menu entry and, if you like, a desktop shortcut and autostart. Uninstall it via *Windows Settings → Apps*. The installer is not signed, so Windows may show a warning: *More info → Run anyway*.

**Switching from the single file:** Just leave the program running while you install. The installer finds it, closes it and imports the settings including your sign-ins (`config.toml`). If it is not running, the installer looks on the desktop, in Downloads and in Documents; otherwise you choose the file yourself. An autostart shortcut to the old file will point to the installed program afterwards. The addresses in OBS stay the same, and you can delete the old file. Only if you use `nowplaying.txt` as a text source, point it to the new folder.

**Update:** run the new installer, your settings are kept. The running version is shown at the top right of the control page.

**Without installing:** put `jellyfin_overlay-windows-x64.exe` into its own folder and start it.

## Setup

1. Run `Jellyfin-Stream-Music-Setup.exe` from the [Releases](https://github.com/areadox/jellyfin_overlay/releases) and install it (see [Installation](#installation)). The settings open on first start.
   The program runs without a console window in the **tray** (purple note icon): left-click opens the control page, right-click shows the menu (overlay preview, player, **Source**, **Song requests active**, settings, folder with `config.toml`, **Quit**). Starting it a second time simply opens the control page.
2. In the settings, open the tab of your server, enter the login data, tick **enabled** and click **Save & connect**.
3. **Audio:** In OBS, create a *browser source* with `http://127.0.0.1:8787/player` and tick **“Control audio via OBS”**.
   “Shutdown source when not visible” must stay **off**. To hear the music yourself:
   Audio Mixer → Advanced Audio Properties → Audio Monitoring → “Monitor and Output”.
4. **Overlay:** second browser source with `http://127.0.0.1:8787/overlay` (size e.g. 620 × 180).
   Under “General & OBS” there is a builder that generates the matching URL.
5. **Control:** OBS → Docks → Custom Browser Docks → `http://127.0.0.1:8787/`.

> Open only **one** player page at a time, otherwise the music plays twice.
> Without OBS, `/player` can also run in a normal browser tab (click “Enable audio” once).

## Switching OBS audio automatically

So that only the right sound is in the stream when you change the source, the program automatically mutes and unmutes audio sources in OBS. It uses the built-in WebSocket interface of OBS (OBS 28 or later).

- **Music server active** (Jellyfin, Emby, Plex, Navidrome): player browser source audible, app captures muted
- **Windows media active:** app captures (e.g. Application Audio Capture of Spotify) audible, player muted

Setup:
1. OBS → **Tools → WebSocket Server Settings** → “Enable WebSocket server”; read the port and password under “Show Connect Info”.
2. In the settings, enter port and password in the tab **🎚 OBS sound** and click **Connect & load sources**.
3. Assign each source (🎵 music server / 🪟 Windows media / do not control), tick **switch automatically**, save.

Optionally, **switch audio monitoring as well** also switches the monitoring. The active source is then set to “Monitor and Output” (you hear it yourself), the inactive one to “Monitor Off”.

Switching happens when you change the source on the control page or in the tray, and once at program start.

If you rename an assigned source in OBS, it appears struck through with ⚠ in the tab 🎚 OBS sound. Assign the source under its new name and save, then the old entry is removed. Until then the program still switches the other sources.

When you switch to Windows media, the music server player pauses and remembers whether it was playing. When you switch back, it continues at the same position, but only if it was playing before.

## Connecting to Simulat-Streamer (optional)

If you use [Simulat-Streamer](https://github.com/areadox/simulat-streamer), you can connect the program to it directly. Without a server everything works as before.

1. In the settings, open the tab **🔗 Simulat-Streamer**, enter the server address and the overlay password, tick **connect** and save. The address is shown in the server under **Services → My tools**. After that you can also change the program's settings on the server, under **Services → Jellyfin Stream Music** (0.0.8 and later). Passwords, tokens and the addresses of your music servers stay in the program.
2. In the server, open **Settings** on the **Jellyfin Stream Music** card and choose what is allowed: song requests in chat (`!sr`), song requests with a channel point reward, the current song on request (`!song`). Everything is off at first.

If a request made with channel points fails, the viewer can get the points back automatically. In actions you can also control play, pause, next, previous, volume and requests on/off, and react to a new song. Limits and blocklist still come from the tab **🎤 Song requests**.

> If you still use a Streamer.bot action for song requests, turn it off. Otherwise every request is queued twice.

## Song requests via Streamer.bot (channel points)

Viewers redeem a channel point reward and write e.g. `Africa - Toto` or just `Africa`. The program searches the active source, picks the best match and queues it: after the current track and after requests that are already open, but before the rest of the queue.

1. Create the channel point reward “Song request” **in Streamer.bot** (Platforms → Twitch → Channel Point Rewards) with “User Input Required”.
2. New action, trigger *Twitch → Channel Reward → Reward Redemption* with this reward.
3. Sub-action *Core → Network → Fetch URL*, variable name `songResult`:
   ```
   http://127.0.0.1:8787/sb/request?q=%rawInputUrlEncoded%&user=%user%
   ```
4. Sub-action *Twitch → Chat → Send Message*: `%songResult%`
5. Optional refund: *Core → Logic → If/Else*. If `songResult` starts with `ERROR` (`FEHLER` if the program is set to German), use *Reward Redemption Cancel* (points back), otherwise *Fulfill*.

The answer is always plain text for the chat in the chosen language, e.g. ““Africa” by Toto is number 2 in the queue 🎵”. Errors start with `ERROR:` (`FEHLER:` in German) (nothing found, already in the queue, too long, blocked, limit reached, requests off …).

Settings in the tab **🎤 Song requests**: on/off (also in the tray), max. open requests per viewer and in total, max. song length, blocklist and optionally a key (`&token=…` in the URL). You should set the key if the control page can be reached from your home network. With “Test request” you can try the search directly.

### Overlay parameters

| Parameter | Example | Effect |
|---|---|---|
| `accent` | `accent=00e5ff` | accent colour |
| `hide` | `hide=0` | stay visible when paused |
| `next` | `next=1` | show next track |
| `req` | `req=0` | hide “Requested by …” |
| `cover` | `cover=0` | hide cover |
| `align` | `align=right` | right-aligned |
| `scale` | `scale=1.3` | size |
| `bg` | `bg=0.5` | background opacity |
| `label` | `label=Music` | your own text instead of “Now playing” |

## Configuration

`config.toml` is next to the .exe and is maintained through the control page. Settings from v0.0.1/0.0.2 are migrated automatically.

```toml
bind = "127.0.0.1"          # "0.0.0.0" = control also from your phone on the home network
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

[server]                    # Simulat-Streamer, optional
enabled = false
url = ""                    # e.g. "ws://192.168.1.20:8080/u/name"
password = ""               # overlay password of the server
```

## Building it yourself

```bash
cargo build --release
cargo test
```

The installer is built with [Inno Setup](https://jrsoftware.org/isinfo.php) on Windows: `iscc /DMyAppVersion=0.0.9 installer\jellyfin-stream-music.iss`

The GitHub workflow creates Windows and Linux builds on every push to `main`. A release is created with `[release]` in the commit message or manually via “Run workflow”.

## Download

Ready-made files are available under [Releases](https://github.com/areadox/jellyfin_overlay/releases):
`Jellyfin-Stream-Music-Setup.exe` (Windows, installer), `jellyfin_overlay-windows-x64.exe` (Windows, no installation) or `jellyfin_overlay-linux-x64` (Linux).

## Note on music licensing

On Twitch you may only play tracks you hold the rights to (your own music, royalty-free/stream-friendly music). Otherwise you risk muted VODs or DMCA notices. This applies especially to song requests: maintain the blocklist, or offer only a library of cleared music.

## Support

If the program helps you, I'd appreciate a coffee: [ko-fi.com/areadox](https://ko-fi.com/areadox) – voluntary, no strings attached.

## Licence

Copyright (C) 2026 areadox

Jellyfin Stream Music is free software: you may redistribute and modify it under the terms of the **GNU General Public License, version 3** or (at your option) any later version – also commercially. Anyone who distributes a modified version must also publish its source code under the GPL. Jellyfin Stream Music is provided without any warranty. You can find the full text in [LICENSE](LICENSE).
