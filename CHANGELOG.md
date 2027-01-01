# Changelog

Every version of Telemetry, newest first. The app's **Update** button installs the newest one.

## 0.12.1
A checkup of the code that changes things on your PC, before Telemetry's first run on real PCs.
- **Closing open apps** before a clean only closes this account's apps, and no longer force-closes everything a launcher started (a game started from Steam could lose unsaved progress). "agent.exe" is no longer closed, since many programs use that name.
- **Leftover sweep** after an uninstall is stricter: it checks every entry in Windows' installed list, hidden parts of programs included, and never removes anything inside someone's Documents, Desktop, Downloads, Pictures, Music, Videos or OneDrive.
- **Weekly junk check:** only the installed copy (in Program Files) can turn it on, because the check runs Telemetry as admin. Opening Settings no longer changes the check. Saying Yes now opens Telemetry on its own, so it no longer closes after 30 minutes.
- **Helper programs** (PowerShell, powercfg, taskkill and the rest) always run from the Windows folder, never from the folder Telemetry was opened from.
- **Recycle Bin** size on Clean only counts your account's bin, which is the one that gets emptied.
- **Duplicate finder** skips OneDrive files that aren't on this PC, so it no longer downloads them.
- **Undo:** only the newest change to a setting can be undone; a shader cache size set in NVIDIA's own app isn't offered for Undo, since Telemetry can't set it back; undoing a privacy switch says it goes back to Windows' default.
- **Processes:** apps and services that aren't part of Windows can be ended again; before, many showed "Windows protects this one" by mistake.
- **App updates** on Chinese, Japanese and Korean Windows read winget's list correctly, and power plan names show correctly on non-English Windows.
- **App updates** refuse to run when Telemetry was opened with another account's admin password, since they would update that account's apps.
- **Privacy:** the web results switch no longer touches a setting that schools and workplaces control.
- The privacy and gaming switches no longer freeze the window for a moment.

## 0.12.0
- **Changes Telemetry made** in Settings: every change Telemetry makes is listed with its date, and the ones that can be reversed (privacy and gaming switches, power plan, hibernation, startup apps, NVIDIA shader cache cap) have an **Undo** button. Cleaning, uninstalling and ending tasks are listed too, marked as can't be undone.
- **Game clips and recordings** on the Space map: how much space Medal, NVIDIA, Xbox Game Bar, AMD ReLive, OBS and Outplayed videos take, by app, with the biggest videos. Only lists them.
- **First launch tour:** four short cards for new users. Open it again from Settings.

## 0.11.1
- Settings shows whether Telemetry is installed. A copy that isn't installed gets a **Get the installer** button, and the help report says which one you have.
- The README starts with the download link and a short Install section. Docs-only changes no longer trigger a new build.

## 0.11.0
- **Ready for games?** on the Gaming page: a checklist of refresh rate, RAM speed (XMP/EXPO), Windows game settings, hardware GPU scheduling, Resizable BAR (NVIDIA), driver age and power plan, with how to fix each one.
- **Apps for hardware you don't have** on the Uninstall page: lighting and control apps from a different motherboard brand than yours, and graphics software for a card you don't have, with an Uninstall button.

## 0.10.3
- **Updates through the installer:** if you installed Telemetry, the Update button now runs the new installer quietly and reopens Telemetry, so Windows' Installed apps list shows the right version. The installer is signed and checked the same way as the exe. The portable exe still updates itself as before.

## 0.10.2
- **Installer:** Telemetry-Setup.exe installs Telemetry in Program Files with a Start menu entry, an optional desktop shortcut, and an uninstaller in Windows Settings (which also removes the weekly junk check). The plain Telemetry.exe is still there if you'd rather not install.

## 0.10.1
- The What's new popup now also shows for people updating from 0.9 or older.

## 0.10.0
- **Graphics driver crashes** on Problems: catches your graphics driver freezing and being restarted by Windows (the screen goes black for a few seconds, or a game closes), plus errors the NVIDIA or AMD driver logs. If it keeps happening you get the fixes in order, and it shows up in the health score.
- **Mismatched RAM warning** on Specs and in the health score: different brands, sizes or speeds across your RAM sticks, which can cause random crashes. RAM makers now show by name instead of a code (80CE is Samsung).
- **What's new:** after an update, a popup shows what changed. Open it again from Settings.
- Every push now also runs a browser test of every page and the Rust tests on GitHub.

## 0.9.1
- The README now describes the app as it is today; version history moved here.

## 0.9.0
- **Weekly junk check:** turn it on in Settings and pick a day and time. Once a week Telemetry checks for junk in the background (the same scan as the Clean page). If it finds 500 MB or more, it asks whether to open the Clean page. It never deletes anything by itself, and if the PC is off at that time it checks the next time you sign in. It uses a Windows scheduled task called Telemetry\Weekly junk check.

## 0.8.2
- **Slowing down?** on Sensors: shows when the CPU slows down from heat or is held back by a power limit, and when an NVIDIA card slows down from heat, with what to do about it.

## 0.8.1
- **Old downloads** on the Space map: big files (50 MB or more) in Downloads that haven't changed in 2 months, with Open in Explorer. Only lists them.

## 0.8.0
- **Grouped layout:** the sidebar has 8 groups, each with tabs for its pages. Privacy and tweaks is split into Privacy, Gaming and Power.
- **Settings page:** Simple view, start page, Celsius or Fahrenheit, update checks, hidden health tips, clearing saved history.
- **Hide a health tip** with the x next to it.
- **What wakes your PC** on the Power tab.

## 0.7.6
- **Space trend** on the Overview: how fast each drive is filling, and a warning when it will be full within 2 months.

## 0.7.5
- **Speed test history** with a "compared to usual" summary.

## 0.7.4
- **Memory test** on Problems: the last Windows Memory Diagnostic result and a button to run one.

## 0.7.3
- **Devices with problems** on Problems: anything Device Manager marks with a warning, explained.

## 0.7.2
- **Copy report for help** on the Overview.

## 0.7.1
- **Mouse acceleration** switch in the Gaming card.

## 0.7.0
- **Gaming switches:** Game Mode, background recording, Game Bar clips.

## 0.6.9
- **Screens** on Specs, with a warning when a high refresh rate monitor runs at 60 Hz.

## 0.6.8
- **Security card** on the Windows page: antivirus, virus definitions, last scan, firewall.

## 0.6.7
- **Graphics driver age** on Specs, with a health nudge when it's 6 months old or more.

## 0.6.6
- **Boot time** on Startup apps.
- **Hibernation switch** that can turn hibernation back on too.

## 0.6.0 to 0.6.5
- **Problems page:** blue screens with the stop code in plain English, sudden shutdowns, hardware errors, app crashes.
- **Battery health** on laptops.
- **Windows page:** update status, failed updates, pending restarts, restore points.
- **Your connection** on the Speed test page, with Fix DNS.
- **Power plan switcher.**
- **Duplicate finder** on the Space map.

## 0.5.1 to 0.5.3
- **Self-update:** a signed Update button.
- **Startup apps explained:** what each app is and whether turning it off is safe.
- **App updates queue:** one at a time with progress, and checking again mid-update no longer loses track.

## 0.5.0
- **Fast Space map** straight from the NTFS file table; hard links count once.
- **Live speed test** numbers.
- **Safer on shared PCs:** switches lock when opened with someone else's admin password.
- Fixes: App updates no longer says "All up to date" when winget fails; a busy speed test server no longer reads as a slow connection.

## 0.4.0
- **Health score**, **Sensors**, **Privacy switches**, **NVIDIA shader cache cap**.

## 0.3.0
- **Startup apps**, **Processes**, **App updates** (winget), **Speed test**, **Drive speed test**.

## 0.2.0
- **Space map** and **Uninstall**.

## 0.1.0
- **Overview**, **Clean**, **Drives**, **Specs**.
