# Telemetry: notes for Claude

Angelo's Windows PC health app (Tauri v2: Rust backend, plain HTML/CSS/JS frontend in `src/`, no bundler). It gets shared as a single `Telemetry.exe` with friends and family, so safety and plain-English UI text matter more than cleverness.

## Rules
- Never delete anything the user didn't see in the preview. New clean targets go in `build_items()` in `src-tauri/src/clean.rs` with a group and a plain label.
- Only add a clean target if it is truly safe: caches, temp, logs, crash dumps, installer leftovers. Never games, programs, user files, saves, browser history/passwords/cookies, or Spotify offline storage.
- Deleting must never follow junctions or symlinks (use `util::remove_path` / `util::clear_inside`).
- The app runs as admin (`src-tauri/app.manifest`, requireAdministrator). Helper processes must stay hidden (`util::ps`, `util::run` use CREATE_NO_WINDOW).
- Never start a Windows program by bare name: wrap it in `util::sys_exe()` (`util::run`, `run_out` and `ps` already do). Windows searches the exe's own folder first, and Telemetry often runs as admin from Downloads.
- UI copy: short, plain words, no jargon without a one-line explanation. No em dashes or en dashes anywhere.
- Navigation: the sidebar shows `GROUPS` (in `src/app.js`), each with tabs for its pages. New pages go into a group; mark technical ones in `ADVANCED` so Simple view hides them. App settings live in localStorage (`settings`), never on the Rust side. In demo, `#page=<id>` opens a page.
- The UI must keep working in a plain browser with demo data (`demo()` in `src/app.js`) so it can be previewed and screenshotted without Windows. `node scripts/ui-test.js` checks every page (CI runs it).
- Uninstall (`src-tauri/src/uninstall.rs`): the registry is read only, never written or deleted. Programs are removed only by their own uninstaller after a confirm. The leftover sweep only removes the program's InstallLocation, only after the entry is gone, only after `leftovers` showed every path, and only if `folder_problem()` passes (no system, profile or shared folders, nothing another installed program uses). Keep those checks in the Rust side, not just the UI.
- Startup apps (`startup.rs`): turning an app off only writes its `StartupApproved` flag (what Task Manager does). Never edit or delete Run entries, shortcuts or programs. Scheduled tasks are only enabled or disabled, never deleted, and `\Microsoft\` tasks are never touched.
- Processes (`procs.rs`): `end_problem()` blocks core Windows processes, anything in the Windows folder, protected processes and Telemetry itself. Keep that check in Rust.
- App updates (`updates.rs`): only ids from the last winget list, never uninstall.
- Drive test (`bench.rs`): only ever creates and deletes its own `TEST_NAME` file at the drive root, never a link, and needs 2 GB free.
- Privacy (`privacy.rs`): only the HKCU values in `toggles()` are written. The UI sends ids, never paths. Every toggle restores Windows' default when turned back on. No HKLM, no organization policies.
- NVIDIA (`nvidia.rs`): only the shader cache size setting (0x00AC8497) on the global profile, only to the sizes in `ALLOWED`, read back after saving.
- Space map (`src-tauri/src/space.rs`, `mft.rs`) is read only. On NTFS it reads the MFT from `\\.\X:` (opened for reading only, never written) and falls back to walkdir on any error. Hard links count once; junctions and symlinks are skipped by both paths. Test the MFT reader against a real image: `mkntfs` + `ntfs-3g` mount, then `TELEMETRY_NTFS_IMAGE=img TELEMETRY_NTFS_MOUNT=mnt cargo test mft`.
- Privacy and per-user startup toggles refuse to write when `util::same_user()` says Telemetry was elevated with another account's password.
- Self-update (`updater.rs`): only ever replaces Telemetry's own exe (renamed to `.old`, deleted next launch) or, for installed copies (`uninstall.exe` next to the exe), runs Telemetry-Setup.exe saved as `update-setup.exe` in the install folder with `/P /UPDATE`; only with a download whose SHA-256 matches `latest.json` (`setup_sha256`/`setup_sig` for the installer, its own payload), only if `latest.json` is signed with the key matching `PUBLIC_KEY`, and only for a newer version. CI signs with `scripts/sign_update.py` using the `TELEMETRY_UPDATE_KEY` repo secret; that key never goes in the repo. Bump the version in Cargo.toml, tauri.conf.json, package.json and the sidebar when you want users to get an update, and add a CHANGELOG.md entry plus the `NEWS` list in `src/app.js` (the What's new popup only shows when its version matches; the README describes the app as it is now, never version by version); pushes without a bump offer nothing. Test: `TELEMETRY_UPDATE_TEST_DIR`/`TELEMETRY_UPDATE_TEST_URL` (a `python3 -m http.server` folder) and `TELEMETRY_UPDATE_SIGNED_JSON` (a latest.json from the script) for `cargo test updater`.
- Problems (`problems.rs`, including the Memory Diagnostic result; the UI only opens mdsched.exe, Windows' own tool) and Battery (`battery.rs`) only read: event logs, and `powercfg /batteryreport` written to a temp file that is deleted right after.
- Windows page (`winsys.rs`): update status and restore points are read only. The only changes are user button presses: make a restore point, turn System Protection on for the Windows drive, open Windows' own screens from `OPENABLE` (ids only). Never delete restore points or turn protection off.
- Connection (`net.rs`) only reads adapter info; its one action is `ipconfig /flushdns`.
- Power plans (`power.rs`): only `powercfg /setactive` with a GUID from the current `powercfg /list`. Plans are never created, edited or deleted. Hibernation is only toggled with `powercfg /hibernate on|off` after a confirm; never delete hiberfil.sys by hand.
- Throttling (in `sensors.rs`) only reads performance counters and asks nvidia-smi separately for thermal slowdown flags, so an unknown field can't break the main GPU readings.
- Boot time (`boot.rs`) only reads the Diagnostics-Performance event log.
- Wake ups (`wake.rs`) only read the Power-Troubleshooter log and `powercfg /devicequery wake_armed`; nothing is disarmed from Telemetry.
- Devices (`devices.rs`) only reads Win32_PnPEntity; the UI only opens Device Manager.
- Gaming switches (`gaming.rs`): only the HKCU values in `switches()` (Settings' Gaming page values), ids from the UI, same-user check like privacy. Mouse acceleration only via SPI_SETMOUSE to (6,10,1) or (0,0,0).
- Gaming checklist (`gaming_ready` in gaming.rs) only reads HwSchMode and `nvidia-smi -q -d MEMORY`; fixes are Windows' own screens or BIOS advice. Leftover vendor apps (Uninstall page) only list; removal goes through the normal Uninstall flow and confirm.
- Recordings (`recordings.rs`) only lists video files in the Videos folder and C:\Medal (no links followed); never deletes or moves.
- Change history (`changeLog` in localStorage, hooked in `call()` in app.js): every change command is logged; Undo only calls the same command with the old value. Commands that can't be reversed are logged as such. New change commands go in `CHANGE_CMDS` and `describeChange()`.
- Screens (`display.rs`) only read display modes (EnumDisplaySettingsW). Never call ChangeDisplaySettings; the UI opens Windows' advanced display settings instead.
- Security (`security.rs`) only reads Security Center, Defender status and firewall profiles. It never turns anything on or off; the UI only opens Windows Security (`OPENABLE` id `security`).
- Old downloads (`downloads.rs`) only lists big, old files in Downloads (no links followed); never deletes or moves.
- Duplicates (`dupes.rs`) only reads and lists; it never deletes or moves files. It searches the profile (minus AppData) and non-system drives, and skips `SKIP` folders (Windows, programs, game libraries) where identical files are needed.
- You can type-check the Rust for Windows from Linux with `rustup target add x86_64-pc-windows-msvc` then `cargo check --target x86_64-pc-windows-msvc` in `src-tauri` (no linking, so CI is still the real build).
- The weekly junk check (`src-tauri/src/weekly.rs`) only scans and asks. It must never clean on its own: cleaning stays on the Clean page after the preview. Its task runs Telemetry as admin, so it may only point at a copy in Program Files (`in_program_files`); `weekly_status` never writes.
- Closing apps before a clean (`close_apps`) only targets this session (`util::session_filter`) and never uses `taskkill /T`.
- Installer: NSIS from Tauri (`bundle` in tauri.conf.json, perMachine). `src-tauri/windows/hooks.nsh` only removes Telemetry's own `*.old` and `update-setup.exe` files and, on a real uninstall (not `$UpdateMode`), its own weekly task. The plain `Telemetry.exe` is still published because the self-updater downloads it.
- Builds happen on GitHub Actions (`windows-latest`); this repo can't be compiled for Windows from Linux sessions. Push and read the Actions log to check compile errors (`gh run list`, `gh run view --log-failed`).

- Linux tests: `cargo test` in `src-tauri` works once the GTK/WebKit dev packages are installed (`libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev`). Set `TELEMETRY_SPEED_TEST_URL` to a local stand-in server to run the speed test end to end.

## Roadmap (see README)
v0.2 Space map + Uninstaller, v0.3 Startup/processes + winget updates + speed test + drive benchmark, v0.4 sensors, health score, NVIDIA shader cache cap, privacy toggles: all done. v0.6 to v0.7: updater, startup guide, problems, Windows page, battery, connection, power, duplicates, boot time, security, screens, gaming: done. MFT fast Space map scan: done. Next: exact CPU temperature (needs a driver decision).
