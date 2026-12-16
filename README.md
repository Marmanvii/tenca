# Tenca

Local-first meeting transcription. A GPUI desktop app that records the
microphone and system audio, runs a local STT engine shared with `stt-bridge`,
and keeps the transcript on disk.

## State

| Piece | Status |
| --- | --- |
| Mic capture (48 kHz → 16 kHz mono WAV) | works, `mic_spike` transcribes 10 s end to end |
| GPUI Kit window with a record button | works |
| Engine | local STT Bridge library, OpenAI, Deepgram or any OpenAI-compatible endpoint |
| Local engine | shared config, venv, bridge.py and models with STT Bridge; starts on demand, stops on exit |
| Engine source | explicit Local engine (Tenca runs it) or remote provider (Tenca only sends HTTP) |
| Engine settings | status, default model list with sizes, per-model download/delete with speed, remaining time and progress, downloaded-only selection, custom id, apply/restart |
| Remote transcription | OpenAI, Deepgram or OpenAI-compatible endpoint with API key, model and language |
| System audio | CoreAudio process tap on macOS; PipeWire/PulseAudio monitor via `parec` on Linux; WASAPI loopback on Windows |
| Storage | one markdown file and matching WAV per session in `~/Documents/Tenca` |
| Session list | sidebar, reads saved files |
| Endpoint | editable in the window with remote settings, saved to config.json |
| Pre-flight | endpoint, system audio and microphone checked before listening |
| Meeting start | Starting meeting screen shows setup phase and progress, explains first-run setup and Allow prompts, and retries on failure |
| Finishing transcription | Stop flushes the last utterance and finishes pending audio transcription; the screen streams arriving lines and can be canceled while keeping saved lines |
| Titles and search | front matter per file, sidebar search over title and body |
| Navigation | collapsible icon sidebar, Meetings, Meeting detail, Settings |
| Meeting detail | Transcript, Notes and Summary tabs; notes jump to their line, edit and delete |
| Meeting audio | 16 kHz mono WAV beside the markdown; play, pause, click the progress bar to seek and delete audio while transcript, notes and summary stay |
| Playback highlight | the transcript line matching the playback position is highlighted while playing or paused, including after seeking |
| Export | plain-text transcript and summary copy actions; Save .txt opens a native save dialog with the meeting folder and `.txt` name suggested |
| Live notes | notes pane during recording, stamped with the elapsed time |
| Transcript filter | All, You and Them on the saved transcript, with counts |
| Background recording | banner and Live dot while recording on another view |
| Recording control | draggable always-on-top floating bar with timer, microphone meter, Open and Stop; appears while the main window is minimized or unfocused |
| Summaries | OpenAI-compatible chat model, OpenRouter and Ollama presets, auto or on demand, includes transcript and notes (including notes-only meetings) |
| Shortcuts | Cmd on macOS, Ctrl on Linux and Windows: N new, . stop or cancel finishing, 1 Meetings, 2 Live, , Settings, B sidebar |
| Live transcript (VAD windows) | works, one line per utterance |
| First run | permission screen with microphone and system audio status |
| Single instance | a second launch focuses the running window on macOS and Windows |
| Updates | macOS and Linux: in-app check, checksum-verified download, bundle or binary/AppImage swap and restart |
| Uninstall | removes the app and settings, optional meeting deletion |
| Distribution | macOS `.app`, `install.sh`, Homebrew cask; Linux tarball/`install.sh`/AppImage; Windows zip; CI release and optional notarization |

## Install

Prebuilt releases live on [GitHub Releases](https://github.com/Marmanvii/tenca/releases/latest):
macOS (Apple silicon), Linux x86_64 (tarball with `install.sh` and AppImage) and Windows x86_64 (zip).
Every release includes `sha256sums.txt`.

### macOS

Requires macOS 14.2 or later on Apple silicon.

```bash
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
```

Or with Homebrew:

```bash
brew trust marmanvii/tap
brew install --cask marmanvii/tap/tenca
```

### Windows

Download `Tenca-windows-x86_64.zip` from the latest release, extract it and run
`Tenca\tenca.exe`. The executable links the C runtime statically, so it does not
need the Visual C++ redistributable. `uv.exe` ships beside it, so the local
engine sets up its own Python 3.11 on first run without host tools. System audio
is captured with WASAPI loopback and needs no permission prompt; the local
engine installs faster-whisper on first run and defaults to Whisper large-v3.
The Settings model list also offers Cohere Transcribe 2.0 through llama.cpp: the
download fetches the GGUF files, and the first meeting with it downloads the
llama.cpp build next to the engine: CUDA 13.5 with driver 580 or newer, CUDA
12.4 with 551 or newer, otherwise the CPU build. `TENCA_LLAMA_VARIANT=cpu` or
`cuda-13.5` forces one. Word timings are interpolated for that model because the
GGUF conversion has no alignment heads.

### Linux

The same install script detects Linux, verifies the checksum, and installs to
`~/.local` (`~/.local/bin/tenca`, menu entry and hicolor icons). Pass
`--dest /usr/local` with `sudo`, or `--system`, for a system install.

```sh
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
```

Or download an asset directly from the latest release:

```sh
# tarball + installer
curl -fsSLO https://github.com/Marmanvii/tenca/releases/latest/download/Tenca-linux-x86_64.tar.gz
tar -xzf Tenca-linux-x86_64.tar.gz
./Tenca-linux-x86_64/install.sh --launch

# AppImage (bundles uv; uses FUSE, or --appimage-extract-and-run)
curl -fsSLO https://github.com/Marmanvii/tenca/releases/latest/download/Tenca-linux-x86_64.AppImage
chmod +x Tenca-linux-x86_64.AppImage
./Tenca-linux-x86_64.AppImage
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

# debug builds can be driven from stdin or a socket through GPUI Kit's driver
GPUI_KIT_DRIVER=stdin cargo run --features driver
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
PulseAudio sink with `parec`. Install the Rust toolchain, ALSA and fontconfig
headers (`alsa-lib`, `fontconfig` on Arch), `libxkbcommon`/`libxcb`
development headers, PipeWire or PulseAudio (`parec`), and `python3` (`uv` is
recommended for virtualenvs), then run:

```bash
cargo run
```

The tarball installer installs `tenca` to `~/.local/bin` (or the chosen
prefix), the desktop entry, and hicolor icons, and refreshes the desktop/icon
caches. The AppImage is built on Ubuntu 22.04 for broad glibc compatibility
and self-registers its menu entry pointing at the AppImage file. The AppImage
bundles `uv`; the tarball expects `uv` or `python3` on the host. Both formats
still use the host's PipeWire/PulseAudio `parec`, ALSA, GPU/Vulkan drivers, and
the shared engine directory. Build the artifacts locally with
`./scripts/make-linux-release.sh` (needs `curl`, `file`,
`desktop-file-utils`, and the build headers above).

Settings and the lock file live in `~/.config/tenca`; meetings stay in
`~/Documents/Tenca`; the shared engine lives in `~/.local/share/STTBridge`.
On first launch Tenca installs a `tenca.desktop` entry in
`~/.local/share/applications` and hicolor icons under `~/.local/share/icons`
pointing at the current binary (or AppImage), so it appears in application
launchers and its title bar and taskbar show the Tenca name and icon.
Permissions are not gated per app on Linux, so the first run screen shows both
inputs as allowed. The About card supports in-app updates on Linux: it downloads
the matching release asset (tarball binary, or the AppImage when running from
one), verifies its SHA-256, replaces the installed file and relaunches. Updates
for system-wide installs under `/usr` need a privileged reinstall. `.app`
packaging and the Homebrew cask remain macOS-only.

## Why this shape

The model is the expensive part, so it lives outside the app. Tenca links the
headless `stt-bridge` library to manage the same Python sidecar, config and
checkpoints as the standalone app, then talks to it over loopback. The engine
still loads checkpoints lazily and releases them after idle, and Tenca remains
free to point at OpenAI, Deepgram or another compatible endpoint instead.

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
10. **M10**: Linux port with PipeWire/PulseAudio capture and shared local engine management, model manager UI with source selection and downloaded-only models, desktop integration, tarball/`install.sh` and AppImage packaging (done).
11. **M11**: remote transcription adapters for OpenAI, Deepgram and OpenAI-compatible endpoints with API key, model and language options, endpoint checks and masked key storage (done).
12. **M12**: meeting audio recording and playback with delete-audio option, plus plain-text copy and Save .txt for transcripts and summaries (done).
13. **M13**: always-on-top floating recording control with timer, microphone meter, Open and Stop (done).
14. **M14**: Windows x86_64 port with WASAPI loopback capture, platform layer, single-instance focus, uninstall, bundled `uv` launcher setup, zip packaging and CI/release job (done).
15. **M15**: Windows local engine and Cohere Transcribe 2.0 through llama.cpp GGUF with driver-based CUDA selection and CPU fallback (done).
16. **M16**: device changes mid-recording: rebuild the CoreAudio tap, Linux monitor or Windows loopback when the output device or its sample rate changes, keeping the stream and transcript timestamps aligned.
17. **M17**: native menu-bar/tray recording control with a status item on macOS and platform equivalents, complementing or replacing the floating bar.
18. **M18**: Windows in-app self-update with checksum-verified zip replacement and restart.
19. **M19**: Windows installer and code signing to replace the unsigned zip and avoid SmartScreen warnings.

## Next

- **M16**: device changes mid-recording.
- **M17**: native menu-bar/tray recording control.
- **M18**: Windows in-app self-update.
- **M19**: Windows installer and code signing.

Known gap: GPUI has no tray/menu-bar support (zed PR #44047 is closed, unmerged), so
M17 needs native platform integration beside the floating recording bar.
