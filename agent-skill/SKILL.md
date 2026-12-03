---
name: opencast-lectures
description: Download lecture recordings, audio-only mp3 and auto-generated subtitles (VTT) from a university Opencast server such as U:Stream (ustream.univie.ac.at, Universität Wien) when the user has a Moodle course or a ustream link, then turn them into transcripts and analyze them (exam hints, summaries) with subagents. Use when user mentions Moodle lectures, U:Stream, LectureTube, Opencast, "скачать лекции", "транскрибировать лекцию", Hex/Whisper transcription of lectures, or wants exam hints from lecture recordings.
---

# Opencast / U:Stream lectures → transcripts → analysis

What I learned doing this for STEOP Math (34 lectures, 49 h) in one evening. Follow in order; skip steps that do not apply.

## 0. Key facts (do not rediscover)

- **U:Stream = Opencast** (paella8 player). Moodle embeds recordings through LTI (`mod/streamlti/launch.php?id=…`), so the Moodle URL is useless for downloading; the real object lives on `ustream.univie.ac.at`.
- Recordings series are usually **anonymous-readable** (ACL has ROLE_ANONYMOUS). Everything below works with plain curl, no cookies.
- Each event has **tracks**: `video/mp4` (480p/576p/720p/1080p), `audio/mpeg` (mp3 128 kbps, ~80 MB per 85 min), `text/vtt` (auto-captions, `generator:waas` = Whisper-as-a-Service, ~40 KB, 8–10k words per lecture). Download tags: `engage-download`; ignore `exclude-publish`.
- **Transcription is usually already done by the university** (the VTT). Check for VTT before running any ASR. VTT is verbatim with timestamps — enough for "find exam hints"; ASR (Hex/Whisper) only if VTT is missing or bad.
- API fields: `duration` and `size` are JSON **floats** (`3609130.0`) — parse as float. Live events have `live: true`, duration 1 ms, HLS/DASH only — filter them out.
- Search API hiccups: HTTP 500 `SearchException … ConnectException` for a few minutes — retry with backoff.
- Media URLs answer **303** → `media-0X.ustream.univie.ac.at` → 200; use `curl -L`. Browser-side fetch fails on CORS; use the shell.

## 1. Find the series / event id

- User has a **ustream link** (`…/paella8/ui/watch.html?id=<event>`, `/live/<event>`, `…/index.html?series=<series>`) → done.
- User has only **Moodle** (logged-in Chrome with the browse MCP):
  1. Open the course → the "Stream" activity (`mod/streamlti/view.php?id=…`) often prints a **Live Stream Link** `https://ustream.univie.ac.at/live/<uuid>` → that event's `mediapackage.series` is the course series.
  2. Embedded recording: the iframe src is `…/mod/streamlti/launch.php?id=<cmid>`; fetch it **from the page context** (same-origin, cookies): the auto-submit LTI form has `custom_id=<event uuid>` and `custom_tool=paella8/ui/watch.html`. Build `https://ustream.univie.ac.at/paella8/ui/watch.html?id=<uuid>`.
  3. No link at all — **search by course name**: `GET /search/episode.json?q=<course words>&limit=100` (multi-word works; **include live events** — each course has one live event titled after the course, e.g. "250131.1 VO Introduction to Linear Algebra (2026W)", whose `mediapackage.series` is the course) + per-word `GET /search/series.json?q=<word>&limit=200` (the series index only answers **single** words and is stale for new courses; the id sits in `dc.identifier[0]`, not `id`) → merge series ids → authoritative title via `series.json?id=<sid>` (`dc.title[0]`) → lecture count via `episode.json?sid=` minus live events. Rank by words matched, then newest. Ready-made: `scripts/opencast-dl.py --search "Linear Algebra"` → `--all --series <id>`; the Rust app has the same (`ustream-dl --courses "…"` and the «Найти курс» field).
- Moodle "Lecture N" resources are usually PDF slides, not video.

## 2. Catalogue and download

- List a series: `GET {base}/search/episode.json?sid=<series>&limit=200&offset=0` (paginate on `total`). Single event: `?id=<event>&limit=1`.
- Download (no auth): `curl -L` the track `url`. Range works → resume via `.part`.
- Ready CLI (stdlib Python, mac/linux/windows): `scripts/opencast-dl.py` — `<url>` (720p+vtt), `--all` (whole course), `--audio --subs`, `--video 1080p`, `--list`, `--from/--to`, `--jobs`, `--search "name"`, `--series <id>`. ~80 MB mp3 / 20 s per lecture at ~30 Mbit/s; 2.8 GB for 49 h of mp3.
- Also built: native Rust/Rune app **UstreamDL** (github.com/AnDr-WaY/ustream-dl, private; releases for macOS arm64/Intel, Windows, Linux) with the same logic, course search by name, date pickers, resume, "open folder". Headless CLI inside it: `ustream-dl --list <url> [--all]`, `ustream-dl --courses "name"`.

## 3. Transcripts

- VTT → text: `python3 scripts/vtt2txt.py dir/*.vtt` → `[HH:MM:SS] paragraph` files (~45 KB per 85-min lecture). Coverage 75–90 % is normal (gaps = pauses).
- If VTT is missing and ASR is needed — local **Hex** (`hex transcribe --model <id> --language en file.mp3`, works with the app stopped; do not run while Hex is downloading a model — the CLI blocks). Measured on M5, 85-min mp3: Parakeet Unified EN 103 s (~50x, clean text), Orukeet 120 s (~43x, verbatim with "uh"), Whisper large-v3-turbo ≈19x (≈4.5 min per lecture, 2.6 h for 49 h). Whisper-turbo ≈ Hex's "~19x". **Soniox** cloud: $0.10/h async (~28x, parallelizable), free credit on signup.
- ASR is almost never worth it when VTT exists; spend the time on analysis instead.

## 4. Analysis with subagents (what worked)

- One subagent per lecture, model GLM 5.3 Flash (`zai-coding-cn/glm-5.3-flash`); **max 8 concurrent** (harness limit), launch the rest as slots free up. ~7 % crash silently — relaunch under a new name (names must be unique: `lec-27b`); a transcript that fails 3× → split in halves.
- Prompt: `prompts/exam-hints-analyst.md` (explicit signals "on the exam / remember / you will get zero", hidden accents, what is NOT needed, exam format, definitions in the lecturer's words, glossary; Russian output, English quotes with timestamps; write report to a file, return a 5-line summary).
- Then a digest (grep the 🔴/⚪/📌 sections of all reports into one file, ~130 KB) → one synthesis subagent → `EXAM_SUMMARY.md` (fact sheet, grading rules, explicit signals by topic, not-needed list, top-15 priorities, index).
- 34 lectures × 9k words: ~35 min wall time, ~55k words of reports. Review the synthesis for math errors (I found one wrong example in ~4k words).
- For "I don't understand this fragment" follow-ups: a dedicated explainer subagent per batch — quote the transcript ±5–8 min around the timestamp, restate the theorem, worked example, typical mistakes.

## 5. Pitfalls

- Moodle URLs → login wall; `launch.php` form is the only bridge.
- Opencast search returns 500 for minutes; retry.
- Track JSON floats (`duration`, `size`).
- Live events in the series (duration 0) — filter.
- Parallel subagent names must be unique even after failures.
- When a bash tool call runs >2 min it gets promoted to a background job — run `cargo build` / long downloads with `run_in_background` and collect with `job_output`.
