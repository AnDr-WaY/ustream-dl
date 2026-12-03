#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
opencast-dl — download lectures (video / audio / subtitles) from an Opencast server,
e.g. U:Stream of Universität Wien (ustream.univie.ac.at). No login, no ffmpeg, no deps.

Works only where recordings are publicly readable (anonymous access).

USAGE
  opencast-dl.py <URL>                      # one lecture: video 720p + subtitles
  opencast-dl.py --all <URL>                # ALL lectures of the course (series) that URL belongs to
  opencast-dl.py --audio --subs <URL>       # mp3 + vtt only
  opencast-dl.py --video 1080p --all <URL>  # full course in 1080p
  opencast-dl.py --list [--all] <URL>       # show what is available, download nothing

URL may be a video link (…/paella8/ui/watch.html?id=EVENT-ID, …/live/EVENT-ID),
a course link (…/paella8/ui/index.html?series=SERIES-ID), or just a bare ID.

Python 3.8+ (Windows: python.org → "Add python.exe to PATH", then: python opencast-dl.py <URL>)
"""
import argparse, json, os, re, sys, time, urllib.parse, urllib.error, urllib.request
from concurrent.futures import ThreadPoolExecutor, as_completed

try:
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")  # py3.7+, helps on Windows
except Exception:
    pass

UUID_RE = re.compile(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
DEFAULT_BASE = "https://ustream.univie.ac.at"
UA = {"User-Agent": "opencast-dl/1.0 (python-urllib)"}
BAD_CHARS = re.compile(r'[<>:"/\\|?*\x00-\x1f]')


# ---------------------------------------------------------------- HTTP / API
def http_get(url, headers=None, timeout=60):
    req = urllib.request.Request(url, headers=dict(UA, **(headers or {})))
    return urllib.request.urlopen(req, timeout=timeout)

def http_json(url, retries=5):
    """Opencast's search backend is known to hiccup (HTTP 500 for a few minutes) — retry with backoff."""
    last = None
    for attempt in range(1, retries + 1):
        try:
            with http_get(url, timeout=30) as r:
                raw = r.read()
            break
        except urllib.error.HTTPError as e:
            last = e
            if e.code < 500 or attempt == retries:
                raise
            wait = 3 * attempt
            print(f"  server error {e.code} from the catalogue (Opencast hiccup), retrying in {wait}s…", file=sys.stderr)
            time.sleep(wait)
        except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as e:
            last = e
            if attempt == retries:
                raise
            time.sleep(3 * attempt)
    else:
        raise SystemExit(f"ERROR: catalogue unavailable: {last}")
    txt = raw.decode("utf-8", "replace").lstrip()
    if not txt.startswith("{"):
        hint = "the server answered with a login page" if "saml" in txt.lower() or "login" in txt.lower() else "unexpected non-JSON answer"
        raise SystemExit(f"ERROR: {hint} for {url}\nThis Opencast instance does not allow anonymous access to this resource. "
                         "The tool cannot use your browser login; it only works with publicly readable recordings.")
    return json.loads(txt)

def search(base, **params):
    return http_json(f"{base}/search/episode.json?{urllib.parse.urlencode(params)}")

def aslist(x):
    return [] if x is None else (x if isinstance(x, list) else [x])


# ---------------------------------------------------------------- URL parsing
def parse_target(arg, base_opt):
    s = arg.strip()
    if "://" not in s:                                   # bare id
        uid = UUID_RE.search(s)
        if not uid:
            raise SystemExit("ERROR: not a URL and not an Opencast ID (UUID)")
        return (base_opt or DEFAULT_BASE), None, uid.group(0).lower()
    p = urllib.parse.urlsplit(s)
    host, path, q = p.netloc.lower(), p.path.lower(), urllib.parse.parse_qs(p.query)
    base = f"{p.scheme}://{p.netloc}"
    if "moodle" in host or "/mod/" in path:
        raise SystemExit("Moodle links need a Moodle login, which this tool does not do.\n"
                         "Open the lecture in Moodle, then copy the URL of the video page itself — it lives on the "
                         "streaming server, e.g. https://ustream.univie.ac.at/paella8/ui/watch.html?id=… "
                         "(open the video in a new tab / copy the link of the player).")
    m = UUID_RE.search(s)
    if not m:
        raise SystemExit("ERROR: no Opencast ID (UUID) found in that URL")
    kind = None
    if "series" in q or "/series/" in path or "series.json" in path:
        kind = "series"
    elif "id" in q or "/live/" in path or "/watch/" in path or "theodul" in path:
        kind = "event"
    return base, kind, m.group(0).lower()


# ---------------------------------------------------------------- catalogue
def get_event(base, eid):
    d = search(base, id=eid, limit=1)
    res = aslist(d.get("result"))
    if not res:
        raise SystemExit(f"ERROR: event {eid} not found or not publicly readable on {base}")
    return res[0]

def series_title_of(ev):
    mp = ev.get("mediapackage") or {}
    return mp.get("seriestitle") or ev.get("seriestitle") or None

def search_courses(base, query):
    """Courses by name: episode full-text search (live events carry the course name), plus
    per-word series queries (the series index only answers single words), then authoritative
    titles and lecture counts per series. Returns [(series_id, title, count, latest_date)]."""
    stop = {"to", "of", "the", "and", "for", "in", "der", "die", "das", "und", "fur", "für", "mit", "vo", "ue", "ps"}
    words = [w.lower() for w in re.split(r"\W+", query) if len(w) >= 3 and w.lower() not in stop]
    latest = {}
    d = search(base, q=query.strip(), limit=100)
    for ev in aslist(d.get("result")):
        sid = (ev.get("mediapackage") or {}).get("series") or ev.get("series")
        if sid:
            latest[sid] = max(latest.get(sid, ""), (ev.get("mediapackage") or {}).get("start") or "")
    for w in words:
        d = http_json(f"{base}/search/series.json?q={urllib.parse.quote(w)}&limit=200")
        for s in aslist(d.get("result")):
            sid = s.get("id") or ((s.get("dc") or {}).get("identifier") or [None])[0]
            if sid:
                latest.setdefault(sid, "")
    hits = []
    for sid, lat in latest.items():
        d = http_json(f"{base}/search/series.json?id={sid}")
        res = aslist(d.get("result"))
        title = ((res[0].get("dc") or {}).get("title") or [sid])[0] if res else sid
        matched = sum(1 for w in words if w in title.lower())
        if words and matched == 0 and len(words) > 1:
            continue
        events = get_series_events(base, sid)
        events = [e for e in events if not e.get("live") and dur_sec(e) > 0]
        for e in events:
            lat = max(lat, (e.get("mediapackage") or {}).get("start") or "")
        hits.append((sid, title, len(events), lat[:10]))
    hits.sort(key=lambda h: h[3], reverse=True)                       # newest first
    hits.sort(key=lambda h: -sum(1 for w in words if w in h[1].lower()))  # stable: most words matched first
    return hits[:10]

def get_series_events(base, sid, limit=200):
    out, offset = [], 0
    while True:
        d = search(base, sid=sid, limit=limit, offset=offset)
        res = aslist(d.get("result"))
        out += res
        try:
            total = int(d.get("total", len(out)))
        except (TypeError, ValueError):
            total = len(out)
        offset += limit
        if not res or offset >= total:
            break
    out = [e for e in out if not e.get("live") and dur_sec(e) > 0]  # live streams are not recordings
    out.sort(key=lambda e: (e.get("mediapackage") or {}).get("start") or "")
    return out

def track_tags(t):
    return [str(x) for x in aslist((t.get("tags") or {}).get("tag"))]

def is_downloadable(t):
    tags = track_tags(t)
    return "engage-download" in tags and "exclude-publish" not in tags

def resolution(t):
    m = re.match(r"(\d+)x(\d+)", str((t.get("video") or {}).get("resolution") or ""))
    return (int(m.group(1)), int(m.group(2))) if m else (0, 0)

def pick_tracks(ev, video="720p", audio=False, subs=False, lang=None):
    """Return list of (kind, url, ext, size) for one event."""
    tracks = [t for t in aslist((ev.get("mediapackage") or {}).get("media", {}).get("track")) if is_downloadable(t)]
    picked = []
    vids = [t for t in tracks if t.get("mimetype") == "video/mp4"]
    auds = [t for t in tracks if t.get("mimetype") in ("audio/mpeg", "audio/mp3", "audio/mp4", "audio/m4a")]
    caps = [t for t in tracks if t.get("mimetype") in ("text/vtt", "application/x-subrip", "text/srt")]
    if video != "none" and vids:
        vids.sort(key=lambda t: resolution(t)[1])
        if video == "best":
            v = vids[-1]
        elif video == "worst":
            v = vids[0]
        else:
            target = int(re.sub(r"\D", "", video) or 720)
            v = next((t for t in vids if resolution(t)[1] == target), None)
            if v is None:  # nearest lower, else the smallest
                lower = [t for t in vids if resolution(t)[1] < target]
                v = lower[-1] if lower else vids[0]
        picked.append(("video", v["url"], ".mp4", v.get("size"), f"{resolution(v)[1]}p"))
    if audio and auds:
        picked.append(("audio", auds[0]["url"], ".mp3", auds[0].get("size"), "mp3"))
    if subs and caps:
        lang = lang or "en"
        caps.sort(key=lambda t: (f"lang:{lang}" not in track_tags(t), "archive" in track_tags(t)))
        c = caps[0]
        ext = ".vtt" if "vtt" in c.get("mimetype", "") else ".srt"
        picked.append(("subtitles", c["url"], ext, c.get("size"), next((t[5:] for t in track_tags(c) if t.startswith("lang:")), "?")))
    return picked

def dur_sec(ev):
    try:
        return int(float((ev.get("mediapackage") or {}).get("duration") or 0)) // 1000
    except ValueError:
        return 0

def safe_name(s, maxlen=110):
    s = BAD_CHARS.sub(" ", str(s or "")).replace("\n", " ")
    s = re.sub(r"\s+", " ", s).strip(" .")
    return s[:maxlen].rstrip(" .") or "untitled"

def describe(ev, i=None):
    mp = ev.get("mediapackage") or {}
    d = mp.get("start") or ""
    date = d[:10] if len(d) >= 10 else "????-??-??"
    title = safe_name(mp.get("title") or ev.get("dcTitle") or ev.get("id"))
    return date, title


# ---------------------------------------------------------------- download
def fmt_size(n):
    return f"{n/1e6:7.1f} MB" if n else "   ?  MB  "

def human_time(sec):
    return f"{sec//60:02d}:{sec%60:02d}" if sec is not None else "--:--"

def download(url, path, expected=None, retries=4, resume=True, quiet=False, label=""):
    if os.path.exists(path) and expected and os.path.getsize(path) == int(expected):
        if not quiet: print(f"  skipped (exists): {os.path.basename(path)}")
        return "skip"
    tmp = path + ".part"
    for attempt in range(1, retries + 1):
        try:
            have = os.path.getsize(tmp) if (resume and os.path.exists(tmp)) else 0
            headers = {"Range": f"bytes={have}-"} if have else {}
            with http_get(url, headers=headers) as r:
                if have and getattr(r, "status", 200) != 206:
                    have = 0
                cl = r.headers.get("Content-Length")
                total = (have + int(cl)) if cl else (int(expected) or 0 if expected else 0)
                done, t0, last = have, time.time(), 0.0
                with open(tmp, "ab" if have else "wb") as f:
                    while True:
                        chunk = r.read(1 << 16)
                        if not chunk:
                            break
                        f.write(chunk)
                        done += len(chunk)
                        if not quiet and time.time() - last > 0.4:
                            pct = f"{done/total*100:5.1f}%" if total else "  ?  %"
                            spd = (done - have) / max(time.time() - t0, 1e-6) / 1e6
                            eta = human_time(int((total - done) / max(spd * 1e6, 1))) if total and spd else "--:--"
                            sys.stdout.write(f"\r  {label[:40]:40s} {pct} {fmt_size(done)} {spd:5.1f} MB/s eta {eta} ")
                            sys.stdout.flush()
                            last = time.time()
                if not quiet:
                    sys.stdout.write("\r" + " " * 100 + "\r")
                if total and done != total and not quiet:
                    print(f"  warning: got {done} of {total} bytes for {os.path.basename(path)}")
                os.replace(tmp, path)
                if not quiet: print(f"  done: {os.path.basename(path)}  ({fmt_size(os.path.getsize(path))})")
                return "ok"
        except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as e:
            if attempt == retries:
                print(f"  FAILED: {os.path.basename(path)} — {e}")
                return "fail"
            time.sleep(2 * attempt)
    return "fail"


# ---------------------------------------------------------------- main
def main():
    ap = argparse.ArgumentParser(prog="opencast-dl", description="Download lectures (video/audio/subtitles) from an Opencast server such as U:Stream (Uni Vienna). Anonymous access only.",
                                 epilog="Examples:\n  %(prog)s https://ustream.univie.ac.at/paella8/ui/watch.html?id=…\n  %(prog)s --all --audio --subs https://ustream.univie.ac.at/paella8/ui/watch.html?id=…\n  %(prog)s --list --all https://ustream.univie.ac.at/paella8/ui/index.html?series=…",
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--all", action="store_true", help="download every lecture of the course/series this URL belongs to")
    ap.add_argument("--video", metavar="Q", default="720p", help="video quality: 480p, 720p, 1080p, best, worst, or none (default: 720p)")
    ap.add_argument("--audio", action="store_true", help="also download audio-only mp3")
    ap.add_argument("--subs", action="store_true", help="also download subtitles (vtt)")
    ap.add_argument("--no-video", action="store_true", help="no video (shortcut for --video none)")
    ap.add_argument("--lang", default="en", help="preferred subtitle language tag (default: en)")
    ap.add_argument("--out", metavar="DIR", help="output directory (default: ./<course title>)")
    ap.add_argument("--from", dest="date_from", metavar="YYYY-MM-DD", help="--all: only lectures on/after this date")
    ap.add_argument("--to", dest="date_to", metavar="YYYY-MM-DD", help="--all: only lectures on/before this date")
    ap.add_argument("--jobs", type=int, default=3, metavar="N", help="parallel downloads (default: 3)")
    ap.add_argument("--list", action="store_true", help="only show what is available")
    ap.add_argument("--search", metavar="QUERY", help="find courses by name instead of a URL, e.g. --search 'Linear Algebra'; prints series ids to use with --series")
    ap.add_argument("--series", metavar="ID", help="treat the argument as a course (series) id and list/download all its lectures")
    ap.add_argument("--base", default=DEFAULT_BASE, help=f"server base URL when a bare ID is given (default: {DEFAULT_BASE})")
    ap.add_argument("url", nargs="?", help="video URL, course (series) URL, or a bare ID")
    a = ap.parse_args()
    if a.search:
        hits = search_courses(a.base, a.search)
        if not hits:
            raise SystemExit(f"Nothing found for '{a.search}'. Try fewer words.")
        print(f"{'lectures':>8}  {'latest':10s}  series id                            title")
        for sid, title, n, latest in hits:
            print(f"{n:8d}  {latest:10s}  {sid}  {title}")
        print(f"\nUse: opencast-dl.py --all --series <series id>")
        return
    if a.series:
        m = UUID_RE.search(a.series)
        if not m:
            raise SystemExit("ERROR: --series needs a series id (UUID)")
        base, kind, uid = a.base, "series", m.group(0).lower()
    elif not a.url:
        ap.error("a URL (or --search QUERY) is required")
    else:
        base, kind, uid = parse_target(a.url, a.base)
    if a.no_video:
        a.video = "none"
    if a.video == "none" and not (a.audio or a.subs):
        a.subs = True   # something has to be downloaded
    if not (a.subs or a.audio):
        a.subs = True   # subtitles come along with video by default

    print(f"Server: {base}")
    series_title, events = None, []
    if kind == "series":
        series_title = None
        events = get_series_events(base, uid)
        if not events:
            raise SystemExit("ERROR: series is empty or not publicly readable")
        series_title = series_title_of(events[0]) or uid
        print(f"Course:  {series_title}  ({len(events)} lectures)")
    else:
        # an event; a bare id may also turn out to be a series
        try:
            ev = get_event(base, uid)
        except SystemExit:
            if kind is not None:
                raise
            events = get_series_events(base, uid)
            if not events:
                raise
            series_title = series_title_of(events[0]) or uid
            print(f"Course:  {series_title}  ({len(events)} lectures)")
            finish(a, [(ev_, *describe(ev_), pick_tracks(ev_, a.video, a.audio, a.subs, a.lang)) for ev_ in events], series_title)
            return
        if a.all:
            sid = series_of(base, ev)
            if not sid:
                raise SystemExit("ERROR: this video belongs to no series; drop --all")
            events = get_series_events(base, sid)
            series_title = series_title_of(ev) or series_title_of(events[0] if events else {}) or sid
            print(f"Course:  {series_title}  ({len(events)} lectures)")
        else:
            events = [ev]
            series_title = series_title_of(ev)

    if a.date_from or a.date_to:
        events = [e for e in events if (not a.date_from or describe(e)[0] >= a.date_from) and (not a.date_to or describe(e)[0] <= a.date_to)]

    rows = []
    for ev in events:
        date, title = describe(ev)
        rows.append((ev, date, title, pick_tracks(ev, a.video, a.audio, a.subs, a.lang)))
    finish(a, rows, series_title)


def finish(a, rows, series_title):
    if a.list:
        print(f"\n{'#':>3}  {'date':10s} {'min':>4s}  {'title':60s} tracks")
        for i, (ev, date, title, picks) in enumerate(rows, 1):
            tr = ", ".join(f"{k} {note}" for k, *_x, note in picks) or "nothing downloadable"
            print(f"{i:>3}  {date:10s} {dur_sec(ev)//60:4d}  {title[:60]:60s} {tr}")
        tot = sum(dur_sec(e) for e, *_ in rows) / 3600
        print(f"\n{len(rows)} lectures, {tot:.1f} h. Quality requested: video={a.video}, audio={a.audio}, subs={a.subs}.")
        return

    outdir = a.out or safe_name(series_title or describe(events[0])[0] + " " + describe(events[0])[1])
    os.makedirs(outdir, exist_ok=True)
    multi = len(rows) > 1
    print(f"Output:  {os.path.abspath(outdir)}\n")

    jobs = []
    for i, (ev, date, title, picks) in enumerate(rows, 1):
        if not picks:
            if dur_sec(ev) > 0 or not multi:
                print(f"  skipped (nothing downloadable): {date} {title}")
            continue
        stem = f"{i:02d}_{date}_{title}" if multi else f"{date}_{title}"
        for kname, url, ext, size, _note in picks:
            jobs.append((url, os.path.join(outdir, stem + ext), size, f"[{i}/{len(rows)}] {kname[:5]}"))

    if not jobs:
        raise SystemExit("Nothing to download with these options (try --video best or --audio).")
    total_bytes = sum(int(j[2] or 0) for j in jobs)
    print(f"{len(jobs)} files, ~{total_bytes/1e9:.2f} GB\n")
    t0 = time.time()
    results = {"ok": 0, "skip": 0, "fail": 0}
    if a.jobs <= 1:
        for url, path, size, label in jobs:
            results[download(url, path, size, quiet=False, label=label)] += 1
    else:
        with ThreadPoolExecutor(max_workers=max(1, a.jobs)) as ex:
            futs = {ex.submit(download, u, p, s, True, True, label): (p, label) for u, p, s, label in jobs}
            for f in as_completed(futs):
                p, label = futs[f]
                r = f.result(); results[r] += 1
                print(f"  {'OK  ' if r != 'fail' else 'FAIL'} {label[:12]:12s} {os.path.basename(p)}")
    print(f"\nFinished in {human_time(int(time.time() - t0))}: ok={results['ok']} skipped={results['skip']} failed={results['fail']}")
    for tmp in [j[1] + ".part" for j in jobs if os.path.exists(j[1] + ".part")]:
        print(f"  incomplete (re-run to resume): {os.path.basename(tmp)}")
    sys.exit(1 if results["fail"] else 0)


if __name__ == "__main__":
    main()
