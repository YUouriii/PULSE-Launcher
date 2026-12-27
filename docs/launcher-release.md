# PULSE Launcher Windows release

## Artifact contract (Windows)

- Archive: `pulse-win64.zip`
- Installer: `PULSE-Setup.exe`
- Checksums: `SHA256SUMS.txt` (`<sha256>  pulse-win64.zip`)
- Release source: GitHub `YUouriii/PULSE-Launcher` releases (HTTPS only; repo allowlist enforced by updater)
- Archive contents (compatibility filenames kept): `pulse.exe` (core), `pulse-launcher.exe` (launcher), `LICENSE`, `README.md`, `CHANGELOG.md`, `scripts/get-runtimes.ps1`, `linux/*`, `licenses/*`, `shader-replace/*`

Legacy compatibility:
- Updater accepts legacy archive name `vodka-win64.zip`, legacy launcher name `vodka-launcher.exe`, and legacy core names `vodka.exe` and `larp.exe` in old packages.
- New releases and installs use `pulse-win64.zip`, `pulse-launcher.exe`, and `pulse.exe` only.
- Existing PULSE installs/config paths are not deleted or overwritten by the PULSE installer/update flow. New NSIS installs default to `%LOCALAPPDATA%\PULSE` (separate from legacy `%LOCALAPPDATA%\PULSE`).
- Internal identifiers/build stamps remain PULSE-compatible (`PULSE-BUILD-ID`, config field names, `pulse.exe`/`pulse-launcher.exe`).

## Build (local)

Prereqs: Windows, Rust (MSVC target), Node + pnpm, DXC available to the build script, NSIS (`makensis`) for installer.

Full release build (build + package + installer):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1
```

Package only from existing matching builds (no rebuild):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1 -SkipBuild
```

Skip installer (when NSIS unavailable):

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-release.ps1 -SkipInstaller
```

Outputs: `dist/pulse-win64.zip`, `dist/SHA256SUMS.txt`, `dist/PULSE-Setup.exe` (unless skipped).

## Update behavior

- Updater checks GitHub releases for `YUouriii/PULSE-Launcher`, verifies SHA256 from `SHA256SUMS.txt`, validates archive contents, installs in place, and keeps rollback/cleanup on failure.
- Only allowlisted GitHub HTTPS hosts/redirects are accepted.
- Real GitHub self-update end-to-end validation has **not** been completed in this phase.

## CI

`.github/workflows/launcher-release.yml` runs on Windows (PRs/pushes for launcher/release paths): installs Rust/Node/NSIS, runs launcher Node + Rust tests, runs full `build-release.ps1` (no `-SkipBuild`), verifies SHA256, inspects archive entries, uploads artifacts. It does not publish a GitHub release.

## Performance and shader cache

- Deferred-list translation auto-tunes up to 10 threads based on run data.
- Shader and pipeline blob caches save incrementally: the created-pipelines list and warm manifest flush every 5 s (configurable via `LARP_SAVE_INTERVAL_MS`, minimum 1 s); queued blobs drain on each host sweep (up to 100 ms).
- First-run setup offers a "Recommended" button that applies a conservative graphics preset by VRAM (below 8 GB: max-fps; 8-12 GB: performance; 12 GB+: balanced).
- Memory auto-mode trims graphics once on startup when VRAM is over budget.
- PSO sibling pre-warm limit raised from 128 to 256.
- Watchdog: if no frame arrives for 30 s during play, the launcher offers a restart.
- Shader cache verify/repair tool available in the Mods tab.
- Online mod browser (vicemods6.com) available in the Mods tab (download to mods folder; enable manually).
- PULSE's built-in Dynamic Weather Fix is enabled by default for new setups and can be turned off in Game → Fixes.
- Play button auto-runs shader preparation before first play when shaders are not ready.

## Linux and Proton parity

- The same scorecard suite should be run on Linux/Proton before changing defaults. Not yet validated.

## Known limitations

- No code signing / Authenticode.
- No real GitHub publish/self-update end-to-end test completed.
- User-visible branding may still contain legacy PULSE references where compatibility requires; core exe filenames remain `pulse.exe` / `pulse-launcher.exe`.
