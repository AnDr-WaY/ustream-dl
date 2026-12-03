<div align="center">

# UstreamDL

**Download lecture recordings from U:Stream / Opencast — video, mp3 and subtitles — without login.**  
Native app for macOS, Windows and Linux. No Python, no ffmpeg, no browser cookies.

[![Release](https://img.shields.io/github/v/release/AnDr-WaY/ustream-dl?style=flat-square)](https://github.com/AnDr-WaY/ustream-dl/releases)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-brightgreen?style=flat-square)](https://github.com/AnDr-WaY/ustream-dl/releases)
[![Built with Rune](https://img.shields.io/badge/UI-Rune%20%2B%20OpenCode%20theme-8A2BE2?style=flat-square)](https://github.com/anomalyco/rune)

**Русская версия: [README.ru.md](README.ru.md)**

<img src="docs/en/shot-list.png" alt="UstreamDL — list of lectures" width="100%">

</div>

## Contents

- [Why](#why) · [Features](#features) · [Install](#install) · [How to get the lectures](#how-to-get-the-lectures) · [Use it with your agent](#use-it-with-your-agent) · [Command line](#command-line) · [Building from source](#building-from-source) · [FAQ](#faq) · [License](#license)

## Why

Universities record lectures on Opencast servers (Universität Wien calls it **U:Stream**) and embed
the player in Moodle behind a login. The recordings themselves are usually readable without one —
the player just hides the download button. UstreamDL finds the course and fetches the files directly:
the mp4 (480p/720p/1080p), the audio-only mp3 (~80 MB per 90-minute lecture) and the
auto-generated subtitles (vtt, ~40 KB — a full verbatim transcript).

## Features

| | |
|---|---|
| 🔎 **Find a course by name** | type "Linear Algebra" → pick the course → all its lectures. No link needed. |
| 🔗 **Or paste a link** | to any lecture (`…/watch.html?id=…`, `…/live/…`) or course page (`…index.html?series=…`); "whole course" lists the whole course from one lecture. |
| 🧩 **Bookmarklet** | for recordings embedded in Moodle: one click copies the player link (`docs/bookmarklet.html`). |
| ⬇️ **Video / mp3 / vtt** | two selectors: *Video: none · 480p · 720p · 1080p* and *Audio & subtitles: nothing · mp3 · vtt · mp3 + vtt*. "none" + vtt = subtitles only. |
| 📅 **Date range** | calendar pickers, filters the course live. |
| ⏸ **Resume & parallel** | interrupted files keep `.part` and resume (HTTP Range); 1–6 parallel downloads; finished files are skipped. |
| 📁 **Folder picker** | native Finder / Explorer / zenity dialog next to the path field, plus "Open folder" (Finder / Explorer); default `~/Downloads/<course>`. |
| ⚙️ **Settings page** | interface language (RU / EN, follows the system language first, remembered afterwards) and updates.
| ⬆️ **In-app updates** | checks GitHub Releases on launch (can be turned off), "Update to vX.Y.Z" downloads the build for your platform, swaps the app and relaunches; one-click on macOS, Windows and Linux. |
| 🩺 **Resilient** | retries with backoff when the Opencast catalogue answers HTTP 500 (it does that for minutes at a time). |

| List | Progress |
|---|---|
| ![list](docs/en/shot-list.png) | ![progress](docs/en/shot-progress.png) |

## Install

Grab the right file from the [Releases](https://github.com/AnDr-WaY/ustream-dl/releases) page (~18 MB zipped, ~44 MB binary).

**macOS (Apple Silicon or Intel)** — `UstreamDL-macos-arm64.zip` / `UstreamDL-macos-intel.zip`  
Unpack, drag `UstreamDL.app` into **Applications**. The app is developer-signed, not notarized:
on first launch right-click → **Open** (once). Min. macOS 11.

**Windows** — `UstreamDL-windows-x64.zip`  
Unpack anywhere, run `UstreamDL.exe`. SmartScreen may warn ("unknown publisher") → *More info → Run anyway*. Portable, nothing is installed.

**Linux (x86_64)** — `UstreamDL-linux-x64.tar.gz`  
Unpack; run `./ustream-dl`. Needs `libxkbcommon0 libxkbcommon-x11-0 libwayland-client0` and a Vulkan driver
(`mesa-vulkan-drivers` or your GPU driver — otherwise Rune falls back to a CPU renderer). `INSTALL.txt` in the
archive explains the menu entry (`UstreamDL.desktop`).

## How to get the lectures

1. **Course name** — type it into "or by course name", press **Enter**, click **Open** next to the matching course.
2. **Link** — open a lecture in Moodle, open the player in a new tab, copy the address (`https://ustream.univie.ac.at/paella8/ui/watch.html?id=…`). Toggle **whole course** to get every lecture of that course.
3. **Bookmarklet** — open `docs/bookmarklet.html`, drag the button to the bookmarks bar. On a Moodle page with an embedded recording click it; the link is copied.

Plain Moodle links do not work (they need a login; the app has none and says so).

## Use it with your agent

Prefer not to click? Give the job to your coding agent. Everything it needs is in **[`agent-skill/`](agent-skill/)**:

- `agent-skill/PROMPT.md` — **a ready prompt**: paste it to Claude Code / OpenCode / Codex / Cursor as the first message. The agent asks you for the course, server, what to download and where, shows the lecture list, waits for your OK, downloads, and can turn subtitles into transcripts and exam-hint notes.
- `agent-skill/scripts/opencast-dl.py` — the same downloader as a **single-file Python CLI** (stdlib only, no login): `--search "name"`, `--series <id> --all`, `--audio --subs`, `--video 1080p`, `--from/--to`, resume.
- `agent-skill/SKILL.md` — the know-how (API details, pitfalls, transcript → exam-hints pipeline) to install as an agent skill.

Quick taste:

```sh
python3 agent-skill/scripts/opencast-dl.py --search "Introduction to Linear Algebra"   # find the course id
python3 agent-skill/scripts/opencast-dl.py --all --subs --series 0362928f-…            # all lecture transcripts (vtt)
python3 agent-skill/scripts/opencast-dl.py --all --audio --subs <url>                  # mp3 + vtt for the whole course
```

## Command line

The native app has the same headless commands:

```sh
ustream-dl --list <url> [--all]             # table of lectures
ustream-dl --courses "Linear Algebra"       # find courses by name
ustream-dl --get <url> <folder> --subs      # download without the window (also --audio, --video 720p, --all)
ustream-dl --self-update                     # same as the "Update now" button
```

## Building from source

```sh
cargo build --release
./target/release/ustream-dl                                  # opens the window
USTREAMDL_LANG=en ./target/release/ustream-dl -- --snap out.png --scene list   # headless screenshot
```

Rust + [Rune](https://github.com/anomalyco/rune) (pinned `dev` revision with the matching `[patch.crates-io]`), reqwest with rustls.
Releases are built by GitHub Actions for all three platforms (`.github/workflows/release.yml`).
Linux builds need `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev`. Live network test:
`cargo test --test live -- --ignored --nocapture`.

## FAQ

- **How big is it?** ~18 MB zipped, ~44 MB binary. A 90-minute lecture: ~400 MB at 720p, ~1.5 GB at 1080p, ~80 MB mp3, ~40 KB vtt.
- **Does it need my Moodle login?** No. It talks to the Opencast server directly; recordings at Univie are anonymously readable.
- **The list shows 0 minutes / nothing?** You pasted a live-stream link of a course with no recordings yet, or the catalogue hiccupped — press "Show" again.
- **Is it legal?** It downloads the same files the official player streams, with the same access. Use for your own studies.

## License

MIT — see [LICENSE](LICENSE). The UI framework Rune is MIT © Anomaly.
