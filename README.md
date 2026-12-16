# Telemetry

A PC health app for Windows: clean hidden junk, check drive health, and see every spec in one place. Built with [Tauri](https://tauri.app) (Rust + HTML/CSS/JS), so the exe is small and fast.

![icon](src-tauri/icons/128x128.png)

## What v0.1 does
- **Overview:** space left on every drive, a quick spec summary, drive health at a glance.
- **Clean:** finds the junk Windows never shows you and clears it after a preview:
  GPU shader caches (NVIDIA, AMD, Intel, DirectX, Steam), leftover driver installers, coding caches (pip, uv, npm, Yarn, NuGet, Go), app updater leftovers, browser caches, launcher caches (Discord, Steam, Epic, Battle.net, GOG, Overwolf, Medal), old Roblox versions, temp files, crash dumps, used Windows Update files, Delivery Optimization.
  Optional: empty the Recycle Bin, turn off hibernation, run Windows' DISM component cleanup, close open apps first.
- **Drives:** health and life left, temperature, power-on time, read and write errors, firmware, plus a TRIM button for SSDs. Works for any brand (no Samsung Magician needed).
- **Specs:** CPU, GPU (real VRAM), RAM sticks and slots (with an XMP/EXPO hint), motherboard and BIOS, Windows. One click copies a clean spec summary.

It never touches games, programs, documents, downloads, photos, saves, or browser history and passwords.

## What v0.2 adds
- **Space map:** pick a drive and see what fills it, WizTree style. A box map of folders you can click into, the biggest items in each folder, the biggest files anywhere inside it, and an **Open in Explorer** button for each one. On NTFS drives it reads the drive's file table directly, so even a full C: drive takes seconds. Scanning only reads sizes; nothing is changed.
- **Uninstall:** every installed program (from Windows' own installed programs list) with publisher, install date and real size on disk, plus search and sort. **Uninstall** runs the program's own uninstaller after you confirm. Then Telemetry can check its install folder for leftovers, shows every path inside, and deletes that folder only if you say so. It never edits the registry and never removes shared or system folders.

## What v0.3 adds
- **Startup apps:** everything that opens when you sign in (Run keys, Startup folders, sign-in scheduled tasks) with an on/off switch. It works like Task Manager's Startup tab, so nothing is deleted and any app can be turned back on.
- **Processes:** what's running right now, grouped by app, with live CPU, memory and disk use, plus **End task**. Core Windows processes and anything in the Windows folder can't be ended.
- **App updates:** every app winget can update, with **Update** and **Update all**. Uses winget, Windows' own app installer.
- **Speed test:** ping, jitter, download and upload against Cloudflare's public speed test servers, with a plain-English verdict.
- **Drive speed test:** on the Drives page. Big-file and small-file read and write speeds, measured straight from the drive. It writes one test file and deletes it afterwards.

## What v0.4 adds
- **Health score:** a 0 to 100 score on the Overview page with what's costing points and a Fix button for each.
- **Sensors:** live CPU load and real clock speed, GPU load, temperature, fan, power and video memory (full detail on NVIDIA), memory, drive activity and network, with 90-second graphs. No extra drivers, so there's no exact CPU temperature.
- **Privacy and tweaks:** 12 privacy switches (ad tracking, suggestions, tips, web results in Start search and more) that can each be switched back, and an **NVIDIA shader cache size cap** (the same setting as the NVIDIA App).

## What v0.5 adds
- **Fast Space map:** on NTFS drives it reads the drive's file table directly (like WizTree), so a full drive takes seconds. Hard links count once, so Windows no longer looks bigger than it is.
- **Live speed test:** download and upload count up while the test runs.
- **Safer on shared PCs:** if Telemetry is opened with someone else's admin password, the privacy and "starts for you" switches lock so they can't change the wrong account, and Clean warns that the caches it finds are that account's.
- Fixes: App updates no longer says "All up to date" when winget fails, and the speed test no longer reports a busy server as a slow connection.

## What v0.6 and v0.7 add
- **Self-update:** a signed **Update** button (see Updates below).
- **Startup apps explained:** each app says what it is and whether turning it off is safe, your call, or best left on. A **boot time** card shows how long your last starts took and how much of that was after sign in.
- **App updates queue:** updates run one at a time with a progress bar, and checking again mid-update no longer loses track.
- **Problems:** blue screens (with the stop code in plain English), sudden shutdowns, hardware errors and app crashes from the last 30 days.
- **Windows page:** Windows Update status, failed updates, pending restarts, restore points (make one, or turn System Protection on), and a **Security** card: antivirus, virus definitions, last scan and firewall.
- **Specs:** battery health on laptops, graphics driver age, and every screen's refresh rate, with a warning when a 144 or 165 Hz monitor is stuck at 60 Hz.
- **Your connection:** adapter, link speed, Wi-Fi signal and band, with tips and a **Fix DNS** button, on the Speed test page.
- **Duplicate finder:** on the Space map. Finds identical big files (10 MB or more) in your folders and other drives, and lists them so you can decide. It never deletes anything.
- **Privacy and tweaks:** power plan switcher, Game Mode and game recording switches, and a hibernation switch that frees the hiberfil.sys space (and can turn it back on).

## What v0.8 adds
- **Grouped layout:** the sidebar has 8 groups (Overview, Free up space, Speed up, Health, Hardware, Internet, Tweaks, Settings), each with tabs for its pages.
- **Settings:** Simple view (hides the technical pages), start page, Celsius or Fahrenheit, update checks, hidden health tips, and clearing saved history.
- **Hide a health tip** with the x next to it; it stops counting against your score until you show it again in Settings.
- **What wakes your PC** on the Power tab: recent wake ups and their cause, and which devices are allowed to wake it.

## What v0.9 adds
- **Weekly junk check:** turn it on in Settings and pick a day and time. Once a week Telemetry checks for junk in the background (the same scan as the Clean page). If it finds 500 MB or more, it asks whether to open the Clean page. It never deletes anything by itself, and if the PC is off at that time it checks the next time you sign in. It uses a Windows scheduled task called Telemetry\Weekly junk check.

## Updates
Telemetry checks for a new version when it opens and shows an **Update** button when one is out. Updates are signed: the app only installs an exe that was built and signed by this repo's GitHub Actions, and it never goes back to an older version. This needs the release downloads to be reachable without signing in (a public repo), and the `TELEMETRY_UPDATE_KEY` secret set in the repo's Actions secrets.

## Getting the exe
Every push to `main` builds `Telemetry.exe` on GitHub Actions and puts it on the **Latest build** release (Releases on the repo page). Pushing a tag like `v0.1.0` makes a versioned release too.

The exe asks for admin when it opens, because cleaning system caches and reading drive health need it. It isn't code-signed yet, so Windows SmartScreen shows "Windows protected your PC" the first time: click **More info > Run anyway**.

## Developing
- Needs Rust (stable), Node 18+, and the WebView2 runtime (built into Windows 10/11).
- `npm install`, then `npm run dev` to run, `npm run build` for a release exe.
- The UI also opens in a normal browser (`src/index.html`) with demo data, which is handy for styling.

## Layout
- `src/` the UI (plain HTML/CSS/JS, no build step)
- `src-tauri/src/clean.rs` junk scan and cleaning
- `src-tauri/src/sys.rs` drive space, drive health, specs, TRIM
- `src-tauri/src/space.rs` Space map tree and folder/biggest-file queries (walkdir fallback)
- `src-tauri/src/mft.rs` fast Space map scan: reads the NTFS Master File Table, read only
- `src-tauri/src/uninstall.rs` installed programs list, running uninstallers, leftover sweep
- `src-tauri/src/startup.rs` startup apps and their on/off switches
- `src-tauri/src/procs.rs` running processes and End task
- `src-tauri/src/updates.rs` app updates through winget
- `src-tauri/src/speedtest.rs` internet speed test (curl.exe and Cloudflare)
- `src-tauri/src/bench.rs` drive speed test
- `src-tauri/src/sensors.rs` live sensors (performance counters, nvidia-smi, sysinfo)
- `src-tauri/src/nvidia.rs` NVIDIA shader cache size (NVAPI)
- `src-tauri/src/privacy.rs` privacy switches
- `src-tauri/src/updater.rs` signed self-update
- `src-tauri/src/problems.rs`, `battery.rs`, `boot.rs` event log and battery report readers
- `src-tauri/src/winsys.rs`, `security.rs` Windows Update, restore points, antivirus and firewall status
- `src-tauri/src/net.rs`, `power.rs`, `display.rs`, `gaming.rs`, `dupes.rs` connection info, power plans and hibernation, screens, gaming switches, duplicate finder
- `src-tauri/src/weekly.rs` weekly junk check (scheduled task, background scan, the open Telemetry question)
- `src-tauri/src/util.rs` PowerShell runner, safe delete, folder sizes
- `.github/workflows/build.yml` Windows build

## Roadmap
- v0.2 Space map and Uninstaller. Done.
- v0.3 Startup apps and processes, app updates via winget, speed test, drive benchmark. Done.
- v0.4 Sensors and a health score, NVIDIA shader cache cap, privacy toggles. Done.
- v0.5 Fast Space map scan straight from the NTFS Master File Table, live speed test, shared PC safety. Done.
- v0.6 and v0.7 Self-update, startup guide, problems, Windows page, battery, connection, power plans, duplicates, boot time, security, screens, gaming switches. Done.
- v0.8 Grouped layout, Settings, wake ups, old downloads, throttling. Done.
- v0.9 Weekly junk check. Done.
- Later: exact CPU temperature (needs a signed hardware driver, so it's a bigger decision)
