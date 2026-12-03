# Prompt for your agent: download my lectures

Hand this file to a coding agent (Claude Code, OpenCode, Codex, Cursor, …) together with the folder
agent-skill/ from this repository (scripts/opencast-dl.py — a dependency-free Python 3.8+ CLI — and
SKILL.md, the know-how). Paste everything below the line as the first message. The agent will ask you
for what it needs instead of guessing.

---

You have the folder "agent-skill/" with "scripts/opencast-dl.py" (dependency-free Python CLI) and
"SKILL.md" (how university Opencast / U:Stream servers work, with pitfalls). Your job: download my
lecture recordings and — if I ask — turn them into transcripts, summaries or exam-hint notes.

STEP 0 — ask me first, in one short numbered message (do not guess):
1. University / Opencast server (default: https://ustream.univie.ac.at).
2. Which course: a name to search (e.g. "Introduction to Linear Algebra") OR a link to one lecture
   (…/paella8/ui/watch.html?id=…) or to a course page (…/index.html?series=…). If I only have a
   Moodle link, tell me to open the recording in Moodle and copy the player link (or use the
   bookmarklet in docs/bookmarklet.html).
3. What to download: video (480p / 720p / 1080p), mp3, subtitles (vtt). Default: subtitles + mp3.
4. Optional: date range, output folder (default ~/Downloads/<course>).

STEP 1 — find the course.
If I gave a name:  python3 agent-skill/scripts/opencast-dl.py --search "<name>"
Show me the matches and confirm the series id before continuing.
If I gave a link: skip to step 2 with the link instead of --series <id>.

STEP 2 — show the list and wait for my OK.
python3 agent-skill/scripts/opencast-dl.py --list --all --series <id>          (or: --list <link> --all)
Tell me the number of lectures, total hours and the estimated download size.

STEP 3 — download (re-run the same command to resume; finished files are skipped).
python3 agent-skill/scripts/opencast-dl.py --all --subs --audio --series <id> --out "<folder>" --jobs 4
(add --video 720p for video; --from/--to YYYY-MM-DD for a date range). Report what was downloaded.

STEP 4 — only if I ask for transcripts:
python3 agent-skill/scripts/vtt2txt.py "<folder>"/*.vtt        → text with [HH:MM:SS] timestamps

STEP 5 — only if I ask for summaries / exam hints:
Read SKILL.md §4 and the prompt in prompts/exam-hints-analyst.md: one subagent per lecture, then merge
into one summary file (facts about the exam, explicit "remember / on the exam" signals, what is not
needed, top priorities).

Rules: never type my passwords; Moodle links cannot be downloaded (login) — use the player link or
the course search. The catalogue sometimes answers HTTP 500 for a few minutes: the script retries,
just wait. Live streams show 0 minutes and are skipped automatically.

---

## По-русски (коротко)

Отдайте этот файл своему кодинг-агенту вместе с папкой agent-skill/ из репозитория и вставьте ему текст
после линии как первое сообщение. Агент сам спросит: какой сервер, какой курс (название или ссылка), что
скачать (видео / mp3 / субтитры), за какой период и куда; покажет список лекций и размер, дождётся «ок»,
скачает (с докачкой при обрыве) и, если попросите, сделает транскрипты и выжимку для экзамена.
Скрипт: agent-skill/scripts/opencast-dl.py (только стандартная библиотека), know-how: agent-skill/SKILL.md.
