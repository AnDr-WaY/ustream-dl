#!/usr/bin/env python3
"""Convert Opencast auto-caption VTT files to timestamped plain text for LLM analysis.
Usage: vtt2txt.py FILE.vtt [FILE2.vtt ...]   (or a directory: every *.vtt inside)
Writes <name>.txt next to each file and prints a coverage table."""
import glob, os, re, sys

def ts(s):
    h, m, rest = s.split(":"); return int(h) * 3600 + int(m) * 60 + float(rest)

def fmt(sec):
    sec = int(sec); return f"{sec//3600:02d}:{(sec%3600)//60:02d}:{sec%60:02d}"

def parse(path):
    cues = []
    for block in open(path, encoding="utf-8", errors="replace").read().split("\n\n"):
        lines = block.strip().splitlines()
        for i, l in enumerate(lines):
            if "-->" in l:
                a, b = l.split("-->")
                txt = re.sub(r"<[^>]+>", "", " ".join(x.strip() for x in lines[i+1:]).strip())
                if txt: cues.append((ts(a.strip()), ts(b.strip()), txt))
                break
    return cues

def convert(path):
    cues = parse(path)
    if not cues: return None
    out = [f"# {os.path.basename(path)}  cues {len(cues)}, words {sum(len(t.split()) for *_, t in cues)}"]
    para, pstart, last_end = [], None, None
    for a, b, t in cues:
        if pstart is None: pstart = a
        if last_end is not None and (a - last_end > 20 or a - pstart > 40) and para:
            out.append(f"[{fmt(pstart)}] " + " ".join(para)); para, pstart = [], a
        para.append(t); last_end = b
    if para: out.append(f"[{fmt(pstart)}] " + " ".join(para))
    op = os.path.splitext(path)[0] + ".txt"
    open(op, "w", encoding="utf-8").write("\n".join(out))
    return len(cues), sum(len(t.split()) for *_, t in cues), os.path.getsize(op), op

args = [a for a in sys.argv[1:]]
files = []
for a in args:
    files += sorted(glob.glob(os.path.join(a, "*.vtt"))) if os.path.isdir(a) else [a]
for f in files:
    r = convert(f)
    print(f"{os.path.basename(f):55s} -> " + (f"cues {r[0]} words {r[1]} {r[2]//1024} KB" if r else "NO CUES"))
