# Telemetry: notes for Claude

Angelo's Windows PC health app (Tauri v2: Rust backend, plain HTML/CSS/JS frontend in `src/`, no bundler). It gets shared as a single `Telemetry.exe` with friends and family, so safety and plain-English UI text matter more than cleverness.

## Rules
- Never delete anything the user didn't see in the preview. New clean targets go in `build_items()` in `src-tauri/src/clean.rs` with a group and a plain label.
- Only add a clean target if it is truly safe: caches, temp, logs, crash dumps, installer leftovers. Never games, programs, user files, saves, browser history/passwords/cookies, or Spotify offline storage.
- Deleting must never follow junctions or symlinks (use `util::remove_path` / `util::clear_inside`).
- The app runs as admin (`src-tauri/app.manifest`, requireAdministrator). Helper processes must stay hidden (`util::ps`, `util::run` use CREATE_NO_WINDOW).
- UI copy: short, plain words, no jargon without a one-line explanation. No em dashes or en dashes anywhere.
- The UI must keep working in a plain browser with demo data (`demo()` in `src/app.js`) so it can be previewed and screenshotted without Windows.
- Builds happen on GitHub Actions (`windows-latest`); this repo can't be compiled for Windows from Linux sessions. Push and read the Actions log to check compile errors (`gh run list`, `gh run view --log-failed`).

## Roadmap (see README)
v0.2 Space map + Uninstaller, v0.3 Startup/processes + winget updates + speed test + benchmark, v0.4 sensors, health score, NVIDIA shader cache cap, privacy toggles.
