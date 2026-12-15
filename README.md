# Tenca

Local-first meeting transcription. A GPUI desktop app that records the
microphone and system audio, runs a local STT engine shared with `stt-bridge`,
and keeps the transcript on disk.

## State

| Piece | Status |
| --- | --- |
| Mic capture (48 kHz → 16 kHz mono WAV) | works, `mic_spike` transcribes 10 s end to end |
| GPUI Kit window with a record button | works |
| Engine | local STT Bridge library or any OpenAI-compatible endpoint |
| Local engine | shared config, venv, bridge.py and models with STT Bridge; starts on demand, stops on exit |
| Engine source | explicit Local engine (Tenca runs it) or External endpoint (Tenca only sends HTTP) |
| Engine settings | status, default model list with sizes, per-model download/delete, progress, downloaded-only selection, custom id, apply/restart |
| System audio | CoreAudio process tap, mixed to mono, aggregate rate read at start |
| Storage | one markdown file per session in `~/Documents/Tenca` |
| Session list | sidebar, reads saved files |
| Endpoint | editable in the window, saved to config.json |
| Pre-flight | endpoint, system audio and microphone checked before listening |
| Titles and search | front matter per file, sidebar search over title and body |
| Navigation | collapsible icon sidebar, Meetings, Meeting detail, Settings |
| Meeting detail | Transcript, Notes and Summary tabs; notes jump to their line, edit and delete |
| Live notes | notes pane during recording, stamped with the elapsed time |
| Transcript filter | All, You and Them on the saved transcript, with counts |
| Background recording | banner and Live dot while recording on another view |
| Summaries | OpenAI-compatible chat model, OpenRouter and Ollama presets, auto or on demand |
| Shortcuts | Cmd N new, Cmd . stop, Cmd 1 Meetings, Cmd 2 Live, Cmd , Settings, Cmd B sidebar |
| Live transcript (VAD windows) | works, one line per utterance |
| First run | permission screen with microphone and system audio status |
| Single instance | a second launch focuses the running window |
| Updates | in-app check, checksum-verified download, bundle swap and restart |
| Uninstall | removes the app and settings, optional meeting deletion |
| Distribution | app icon, install.sh, Homebrew cask, Linux tarball/AppImage, CI release and optional notarization |
| Export | not started |

## Install

Requires macOS 14.2 or later on Apple silicon.

```bash
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
```

Or with Homebrew:

```bash
brew trust marmanvii/tap
brew install --cask marmanvii/tap/tenca
```

## Run

The app needs System Audio Recording permission, under Privacy & Security >
Screen & System Audio Recording, in the System Audio Recording Only list. No
screen recording grant is involved. Run `./scripts/make-app.sh` and open
`dist/Tenca.app` so the permission attaches to Tenca instead of the terminal.
Data from the old Meetlog directories moves on first launch. The bundle is
signed ad hoc, so macOS may ask for the grant again after a rebuild. A trusted
local certificate keeps the grants across rebuilds, but trusting it needs a
keychain prompt. Requires macOS 14.2 or later.

```bash
# optional standalone engine app (same config, venv and models)
open "/Applications/STT-Bridge.app"

# headless audio spike: record 10 s, print the transcript
cargo run --bin mic_spike

# the app; starts the shared local engine when needed
cargo run
```

Tenca manages the local engine itself through the headless `stt-bridge`
library. Settings has an explicit **Source** choice: **Local engine** lets Tenca
run and own the shared engine, while **External endpoint** sends recordings to
any compatible server and never starts a local engine. In Local mode the first
start creates the shared Python venv and installs `mlx-audio`, showing setup
phases and download progress in the notice banner and Settings.

The Settings model list comes from the `stt-bridge` registry with parameter
sizes and notes; each row has its own Download and Delete button and shows
download progress. Undownloaded rows are dimmed and not selectable; downloaded
rows respond on hover and can be selected, with the selected model highlighted
green. A typed custom repo id or local path is allowed for custom models (a repo
id downloads when applied, a local path loads directly). If the STT Bridge app is already serving on the
configured port, Tenca reuses it; otherwise it starts the engine itself and
stops it on exit. Advanced engine settings (warm mode, API flavors, logs) live
in the STT Bridge app, which reads the same config and model cache.

### Linux

The app also builds and runs on Linux. The microphone goes through `cpal`
(ALSA), and system audio records the monitor of the default PipeWire or
PulseAudio sink with `parec`. Install the Rust toolchain, ALSA headers
(`alsa-lib` on Arch), fontconfig, `libxkbcommon`/`libxcb` development headers,
PipeWire or PulseAudio (`parec`), and `python3` (`uv` is recommended for
virtualenvs), then run:

```bash
cargo run
```

Release installs support x86_64 Linux in two shapes:

```sh
# tarball + install script (installs to ~/.local by default)
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
# or pass --dest /usr/local with sudo, or unpack Tenca-linux-x86_64.tar.gz
# and run ./install.sh --launch

# AppImage (bundles uv; needs a desktop with FUSE or --appimage-extract-and-run)
chmod +x Tenca-linux-x86_64.AppImage
./Tenca-linux-x86_64.AppImage
```

The tarball installer installs `tenca` to `~/.local/bin`, the desktop entry,
and hicolor icons, and refreshes the desktop/icon caches. The AppImage is
built on Ubuntu 22.04 for broad glibc compatibility and self-registers its
menu entry pointing at the AppImage file. The AppImage bundles `uv`; the
tarball expects `uv` or `python3` on the host. Both formats still use the
host's PipeWire/PulseAudio `parec`, ALSA, GPU/Vulkan drivers, and the shared
engine directory. Build the artifacts with `./scripts/make-linux-release.sh`.

Settings and the lock file live in `~/.config/tenca`; meetings stay in
`~/Documents/Tenca`; the shared engine lives in `~/.local/share/STTBridge`.
On first launch Tenca installs a `tenca.desktop` entry in
`~/.local/share/applications` and hicolor icons under `~/.local/share/icons`
pointing at the current binary (or AppImage), so it appears in application
launchers and its title bar and taskbar show the Tenca name and icon.
Permissions are not gated per app on Linux, so the first run screen shows both
inputs as allowed. Self-update, `.app` packaging and the Homebrew cask remain
macOS-only; Linux packages and AppImages are updated by reinstalling or
replacing the file.

## Why this shape

The model is the expensive part, so it lives outside the app. Tenca links the
headless `stt-bridge` library to manage the same Python sidecar, config and
checkpoints as the standalone app, then talks to it over loopback. The engine
still loads checkpoints lazily and releases them after idle, and Tenca remains
free to point at a remote endpoint instead.

## Roadmap

1. **M1**: capture button that records and shows the transcript in the window (mic only).
2. **M2**: system audio via a CoreAudio process tap (done), mic and system in one pass.
3. **M3**: VAD-gated rolling windows for a live transcript (done).
4. **M4**: titles, search, reveal and copy (done). No SQLite; files are the store.
5. **M5**: `.app` packaging (done). Single instance and the updater landed in M9.
6. **M6**: sectioned meeting files, live notes and summaries (done).
7. **M7**: follow-scroll, background recording banner, speaker filter, delete with confirmation, shortcuts and Library group header (done).
8. **M8**: CoreAudio process tap replaces ScreenCaptureKit, minimum macOS 14.2 (done).
9. **M9**: app icon, About, first-run permissions, updater, uninstaller, installer, cask and CI release (done).

## Next

- Remote endpoints: first-class OpenAI and Deepgram cloud adapters with auth and language options.
- Export: save a transcript or summary as plain text and copy it in one action.
- Recording control: a menu-bar item or an always-on-top control while another app is frontmost.
- Device changes: rebuild the tap when the output device or its sample rate changes mid-recording.

Known gap: GPUI has no tray/menu-bar support (zed PR #44047 is closed, unmerged), so
menu-bar presence needs an `NSStatusItem` beside it or a floating always-on-top bar.
