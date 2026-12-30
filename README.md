<p align="center">
  <img src="assets/icons/tenca-256.png" width="112" height="112" alt="Tenca app icon">
</p>

<h1 align="center">Tenca</h1>

<p align="center">Local-first meeting transcription for macOS, Windows and Linux.</p>

Tenca records your microphone and system audio, turns conversations into searchable Markdown notes and keeps the audio and transcript on disk.

<table>
  <tr>
    <td width="50%">
      <img src="assets/screenshots/meeting.png" alt="Tenca meeting workspace with transcript, notes and audio">
    </td>
    <td width="50%">
      <img src="assets/screenshots/chat.png" alt="Meeting chat with a streamed answer and clickable timestamp citations">
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="assets/screenshots/summary.png" alt="Meeting summary rendered as a structured brief">
    </td>
    <td width="50%">
      <img src="assets/screenshots/settings.png" alt="Transcription settings and local model list">
    </td>
  </tr>
</table>

## Features

- Microphone and system audio capture: CoreAudio process tap on macOS, WASAPI loopback on Windows, and PipeWire or PulseAudio monitor on Linux.
- Local transcription through a shared [stt-bridge](https://github.com/Marmanvii/stt-bridge) engine, or OpenAI, Deepgram and any OpenAI-compatible endpoint.
- Streaming transcription while recording, or batch transcription of the full stereo recording when you stop.
- Speaker labels (`Them 1`, `Them 2`) for remote participants on local engines, with per-speaker filter counts; Deepgram diarization runs on batch transcriptions.
- Speaker echo is filtered from the microphone channel, so conversations played through speakers are not attributed to `You`.
- Live notes while recording, timestamped transcript, searchable meeting library and playback highlight.
- Right-click a meeting in the sidebar or Meetings list to open it, rename it, reveal its file, copy its Markdown or delete it.
- Markdown summaries from any OpenAI-compatible chat model, with built-in and custom summary presets, OpenRouter and Ollama endpoint presets and an optional auto-summarize toggle.
- Chat with a meeting: ask questions about the transcript, notes and summary; answers stream in and timestamp citations seek the audio.
- Native menu bar or tray control, floating recording bar, in-app updates with optional automatic checks and update notifications, and uninstall.
- Each meeting is one Markdown file and its WAV recording in `~/Documents/Tenca`.

## Install

Download the latest release from [GitHub Releases](https://github.com/Marmanvii/tenca/releases/latest). Every release includes `sha256sums.txt`.

### macOS

Requires macOS 14.2 or later on Apple silicon.

```bash
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
```

With Homebrew:

```bash
brew trust marmanvii/tap
brew install --cask marmanvii/tap/tenca
```

### Windows

Run `Tenca-windows-x86_64-setup.exe`. It installs under `%LOCALAPPDATA%\Programs\Tenca` for the current user without admin rights. The portable `Tenca-windows-x86_64.zip` is also available. The Windows build uses the Microsoft Visual C++ runtime (VC++ 2015-2022 Redistributable x64).

### Linux

```bash
curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
```

Or download the AppImage or tar.gz from the latest release. The local engine runs natively in Rust, with Metal acceleration on macOS where supported. Linux builds require glibc 2.38 or newer.

To remove Tenca and its settings, use **Uninstall** in Settings. On Windows, the Installed apps entry also removes the app and shortcuts.

## How it works

Meetings stay in `~/Documents/Tenca`. Tenca manages a shared local engine through the headless `stt-bridge` library: models load when a meeting starts and release after idle, and Settings can point Tenca at an external endpoint instead. Native Rust backends support Cohere Transcribe, Parakeet TDT, Whisper and Qwen3-ASR models, plus an optional lightweight TinyASR model for English, Spanish, Italian and Portuguese, with no Python environment needed. Downloaded models stay cached and load offline; the diarizer model used for speaker labels is fetched in the background and used once cached, so a slow Hugging Face connection does not stall a meeting. The diarizer unloads with the transcription model.

## Build

```bash
cargo run
```

On macOS, run `./scripts/make-app.sh` to create `dist/Tenca.app` so the system audio permission attaches to Tenca. Packaging scripts for Linux and Windows live in `scripts/`.

## License

Tenca is licensed under the GNU General Public License v3.0 or later. See [LICENSE](LICENSE).

Copyright (C) 2026 Marmanvii.

---

Named after the tenca, the Chilean mockingbird that imitates other birds. Roadmap and milestones live in the [Tenca Roadmap](https://github.com/users/Marmanvii/projects/1).
