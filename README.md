# Telemetry

**Download:** [Telemetry-Setup.exe](https://github.com/Muzell0/Telemetry/releases/download/latest/Telemetry-Setup.exe) (installer) · [Telemetry.exe](https://github.com/Muzell0/Telemetry/releases/download/latest/Telemetry.exe) (runs without installing) · [What's new](CHANGELOG.md)

A PC health app for Windows: clean hidden junk, check drive health, fix common problems and see every spec in one place. Built with [Tauri](https://tauri.app) (Rust + HTML/CSS/JS), so it's small and fast.

![icon](src-tauri/icons/128x128.png)

## Install
Download **Telemetry-Setup.exe** from the link at the top and run it. It's a normal Windows setup:

- pick the folder (default `C:\Program Files\Telemetry`). It installs for everyone on the PC and asks for admin, because Telemetry itself runs as admin to clean system caches and read drive health,
- choose whether to add a desktop shortcut, and whether to open Telemetry when it's done,
- it adds Telemetry to the Start menu and to Settings > Apps. If WebView2 (the part of Windows that draws the app) is missing, it downloads it.

Delete the setup file afterwards. Telemetry updates itself: when a new version is out it shows an **Update** button, and running the setup again repairs an install. Your settings stay put either way.

**Uninstall:** Settings > Apps > Installed apps > Telemetry > Uninstall. It asks whether to delete Telemetry's saved settings too, and it removes the weekly junk check.

**Windows protected your PC:** Telemetry isn't code-signed yet, so SmartScreen warns the first time you run the setup (or the exe). Click **More info > Run anyway**.

Rather not install? **Telemetry.exe** is the same app in one file. Keep it in any folder; it updates itself too.

## What it does
The sidebar has eight groups, each with tabs for its pages.

- **First launch:** a short tour. **Settings** lists every change Telemetry made, with **Undo** for each one that can be put back (switches, power plan, hibernation, startup apps, shader cache cap).
- **Overview:** a 0 to 100 health score with what's costing points and a Fix button for each, space left on every drive (and how fast it's filling), drive health at a glance, and **Copy report for help** to send someone a summary.
- **Free up space**
  - **Clean:** finds the junk Windows never shows you and clears it after a preview: GPU shader caches, leftover driver installers, coding caches, app updater leftovers, browser and launcher caches, old Roblox versions, temp files, crash dumps, used Windows Update files. Optional: empty the Recycle Bin, turn off hibernation, run Windows' DISM cleanup. A weekly junk check can remind you.
  - **Space map:** see what fills a drive, WizTree style, in seconds on NTFS. Also finds duplicate files, old big downloads, and how much space your game clips and recordings take (Medal, NVIDIA, Xbox Game Bar, OBS and more). It only lists them.
  - **Uninstall:** every installed program with its real size; runs the program's own uninstaller, then offers to remove leftovers after showing every path. Also spots apps for hardware you don't have, like ASUS lighting software on an MSI board.
- **Speed up**
  - **Startup apps:** on/off switches like Task Manager's, with a plain explanation of each app and whether turning it off is safe. Shows your boot time.
  - **Processes:** what's running, grouped by app, with End task (core Windows processes are protected).
  - **App updates:** everything winget can update, one at a time with progress.
- **Health**
  - **Problems:** blue screens explained, graphics driver crashes with fixes, sudden shutdowns, hardware errors, app crashes, devices with problems, and Windows' memory test result.
  - **Windows and security:** Windows Update status, restore points, antivirus, virus definitions and firewall.
  - **Drives:** health, life left, temperature, errors, TRIM, and a drive speed test.
- **Hardware**
  - **Specs:** CPU, GPU and driver age, RAM (with an XMP/EXPO hint and a warning for mismatched sticks), screens and refresh rate, motherboard, battery health on laptops.
  - **Sensors:** live CPU, GPU, memory, disk and network graphs, and whether your CPU or graphics card is slowing down from heat.
- **Internet:** speed test with history, and your connection (adapter, link speed, Wi-Fi signal) with a Fix DNS button.
- **Tweaks:** privacy switches, a gaming checklist (refresh rate, XMP, game settings, GPU scheduling, Resizable BAR, driver age, power plan), gaming switches (Game Mode, background recording, mouse acceleration), NVIDIA shader cache cap, power plan, hibernation, and what wakes your PC.
- **Settings:** Simple view (hides the technical pages), start page, Celsius or Fahrenheit, update checks, hidden health tips, weekly junk check.

It never touches games, programs, documents, downloads, photos, saves, or browser history and passwords. Anything that changes a setting can be switched back.

## Updates
Telemetry checks for a new version when it opens and shows an **Update** button when one is out (turn the check off in Settings). If you installed Telemetry, pressing Update runs the new installer quietly (a small progress bar, no questions) and reopens Telemetry, so Windows' Installed apps list shows the new version too. The portable exe swaps itself for the new one instead. Updates are signed: the app only runs an installer or exe built and signed by this repo's GitHub Actions, and never goes back to an older version. Every change is listed in [CHANGELOG.md](CHANGELOG.md).

For maintainers: bump the version in `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `package.json` and the sidebar, add a CHANGELOG entry, and push to `main`. CI builds the exe and the installer, signs them with the `TELEMETRY_UPDATE_KEY` Actions secret and replaces the **Latest build** release (tag `latest`) with both files and `latest.json` (their signed hashes). Pushes that only change `.md` files don't build. Pushes without a version bump offer nothing.

## Developing
- Needs Rust (stable), Node 18+, and the WebView2 runtime (built into Windows 10/11).
- `npm install`, then `npm run dev` to run, `npm run build` for the exe and the installer (`src-tauri/target/release/bundle/nsis`). Extra installer steps are in `src-tauri/windows/hooks.nsh`.
- The UI also opens in a normal browser (`src/index.html`) with demo data, which is handy for styling. `#page=<id>` opens a page.
- `node scripts/ui-test.js` opens every page in Chromium and fails on errors (needs the `playwright` package). CI runs it and `cargo test` on every push.
- Safety rules for every part of the app are in [CLAUDE.md](CLAUDE.md).

## Layout
- `src/` the UI (plain HTML/CSS/JS, no build step)
- `src-tauri/src/clean.rs` junk scan and cleaning; `weekly.rs` the weekly junk check
- `src-tauri/src/sys.rs` drive space, drive health, specs, TRIM
- `src-tauri/src/space.rs`, `mft.rs` Space map (the MFT reader is read only); `dupes.rs`, `downloads.rs` duplicate and old download lists
- `src-tauri/src/uninstall.rs` installed programs, uninstallers, leftover sweep
- `src-tauri/src/startup.rs`, `boot.rs` startup apps and boot time
- `src-tauri/src/procs.rs` running processes and End task
- `src-tauri/src/updates.rs` app updates through winget
- `src-tauri/src/problems.rs`, `devices.rs`, `battery.rs` event logs, device problems, battery report
- `src-tauri/src/winsys.rs`, `security.rs` Windows Update, restore points, antivirus and firewall
- `src-tauri/src/sensors.rs`, `display.rs` live sensors and throttling, screens
- `src-tauri/src/speedtest.rs`, `net.rs`, `bench.rs` internet speed test, connection info, drive speed test
- `src-tauri/src/privacy.rs`, `gaming.rs`, `nvidia.rs`, `power.rs`, `wake.rs` the Tweaks pages
- `src-tauri/src/updater.rs` signed self-update; `scripts/sign_update.py` signs releases in CI
- `src-tauri/src/util.rs` PowerShell runner, safe delete, folder sizes
- `.github/workflows/build.yml` Windows build and release

## Roadmap
- Exact CPU temperature (needs a signed hardware driver, so it's a bigger decision).
