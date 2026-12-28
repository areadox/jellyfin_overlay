# Probiert den Installer von der Übernahme der alten Einstellungen bis zur Deinstallation aus.
# Nur für den Workflow gedacht: überschreibt eine vorhandene Installation samt Einstellungen!
param([Parameter(Mandatory)][string]$Alt, [Parameter(Mandatory)][string]$Neu)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
if (-not $env:CI) { throw 'Nur im Workflow ausführen' }

$app = "$env:LOCALAPPDATA\Programs\Jellyfin Stream Music"
$exe = "$app\jellyfin_overlay.exe"
$url = 'http://127.0.0.1:8787'
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
$lnk = "$([Environment]::GetFolderPath('Startup'))\Musik.lnk"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$null = New-Item -ItemType Directory -Force probe
$Neu = (Resolve-Path $Neu).Path

function Pruefe($was, $ok) {
  if (-not $ok) { throw "FEHLER: $was" }
  Write-Host "ok  $was"
}
function Warte($was, [scriptblock]$bis, $sek = 30) {
  $ende = (Get-Date).AddSeconds($sek)
  while ((Get-Date) -lt $ende) {
    try { if (& $bis) { Write-Host "ok  $was"; return } } catch { }
    Start-Sleep -Milliseconds 300
  }
  throw "FEHLER: $was (nach $sek s)"
}
function Starte($datei, [string[]]$mit) {
  $p = Start-Process $datei $mit -PassThru
  $null = $p.Handle
  Pruefe "$(Split-Path $datei -Leaf) läuft durch" ($p.WaitForExit(90000) -and $p.ExitCode -eq 0)
}
function Laeuft { @(Get-Process 'jellyfin_overlay*' -ErrorAction SilentlyContinue).Count }
function Api($pfad) { Invoke-RestMethod "$url$pfad" -TimeoutSec 5 }
function Stand { (curl.exe -s -N --max-time 1 "$url/events" | Where-Object { $_ -like 'data: *"mode"*' } | Select-Object -First 1) -replace '^data: ' | ConvertFrom-Json }
function Bild($name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $g = [System.Windows.Forms.SystemInformation]::VirtualScreen
  $b = New-Object System.Drawing.Bitmap $g.Width, $g.Height
  [System.Drawing.Graphics]::FromImage($b).CopyFromScreen($g.Location, [System.Drawing.Point]::Empty, $g.Size)
  $b.Save("$PWD\probe\$name.png")
}
$still = '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/LOG=probe\installer.log'

# ---------- Bisherige Version ohne Installation, mit Anmeldung und Autostart-Verknüpfung ----------
$ordner = "$env:USERPROFILE\Musik für Stream"
$altExe = "$ordner\jellyfin_overlay-windows-x64 (1).exe"
$null = New-Item -ItemType Directory -Force $ordner
Copy-Item $Alt $altExe
@'
device_id = "geraet-aus-der-probe"
volume = 0.3
[jellyfin]
enabled = true
url = "http://127.0.0.1:1"
username = "müller"
password = "geheim-ß"
'@ | Set-Content "$ordner\config.toml" -Encoding utf8NoBOM
$l = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
$l.TargetPath = $altExe
$l.Save()
Start-Process $altExe
Warte 'bisherige Version läuft' { (Api /api/config).jellyfin.username -eq 'müller' }

# ---------- Fenster des Installers ansehen (ohne zu installieren) ----------
$p = Start-Process $Neu '/LANG=german' -PassThru
Start-Sleep 4
$sh = New-Object -ComObject WScript.Shell
foreach ($n in '1-ordner', '2-einstellungen', '3-aufgaben', '4-bereit') {
  Bild $n
  $null = $sh.AppActivate('Jellyfin Stream Music')
  Start-Sleep -Milliseconds 300
  if ($n -ne '4-bereit') { $sh.SendKeys('{ENTER}') }
  Start-Sleep 1
}
Get-CimInstance Win32_Process -Filter "Name LIKE 'Jellyfin-Stream-Music-Setup%'" | ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }

# ---------- Umstieg ----------
Starte $Neu $still
Pruefe 'bisherige Version ist beendet' ((Laeuft) -eq 0)
Pruefe 'Anmeldung ist übernommen' ((Get-Content "$app\config.toml" -Raw -Encoding utf8) -match 'geheim-ß' -and (Get-Content "$app\config.toml" -Raw) -match 'geraet-aus-der-probe')
Pruefe 'alte Dateien sind noch da' ((Test-Path $altExe) -and (Test-Path "$ordner\config.toml"))
Pruefe 'Autostart zeigt auf das installierte Programm' ((New-Object -ComObject WScript.Shell).CreateShortcut($lnk).TargetPath -eq $exe)
Pruefe 'Startmenü-Eintrag' (Test-Path "$([Environment]::GetFolderPath('Programs'))\Jellyfin Stream Music.lnk")
$info = (Get-Item $exe).VersionInfo
Pruefe "Versionsangabe der Datei ($($info.ProductName) $($info.FileVersion))" ($info.ProductName -eq 'Jellyfin Stream Music' -and $info.FileVersion -like "$version*")
Start-Process $exe
Warte 'installiertes Programm hat die Einstellungen' { $c = Api /api/config; $c.jellyfin.username -eq 'müller' -and $c.jellyfin.has_password -and $c.config_path -eq "$app\config.toml" }
Pruefe "Dock bekommt Version $version" ((Stand).version -eq $version)

# ---------- Update über das laufende Programm, jetzt mit Autostart ----------
$null = Invoke-RestMethod "$url/api/config" -Method Post -ContentType 'application/json' -Body '{"general":{"max_bitrate_kbps":192}}'
Starte $Neu ($still + '/TASKS=autostart')
Pruefe 'Programm wurde für das Update beendet' ((Laeuft) -eq 0)
Pruefe 'Einstellungen bleiben beim Update' ((Get-Content "$app\config.toml" -Raw) -match 'max_bitrate_kbps = 192')
Pruefe 'Autostart steht nur noch einmal drin' ((Get-ItemPropertyValue $run 'Jellyfin Stream Music') -eq "`"$exe`"" -and -not (Test-Path $lnk))

# ---------- Deinstallieren, während es läuft ----------
Start-Process $exe
Warte 'läuft nach dem Update' { (Stand).version -eq $version }
Starte "$app\unins000.exe" $still[0..2]
Warte 'Programm ist weg' { (Laeuft) -eq 0 -and -not (Test-Path $exe) }
Pruefe 'Autostart ist weg' (-not (Get-ItemProperty $run).PSObject.Properties['Jellyfin Stream Music'])
Pruefe 'Einstellungen bleiben ohne Rückfrage erhalten' (Test-Path "$app\config.toml")
Write-Host 'Alles in Ordnung.'
