#!/usr/bin/env python3
"""Generate the README visuals for Vaultline into docs/assets/.

Run from anywhere:  python3 tools/make_readme_assets.py

Needs:  pip install fonttools brotli pillow
Reads:  android/app/src/main/res/font/*.ttf   (IBM Plex, bundled in the app)
        recon/shots/*.png                     (real screenshots from the TV)
Writes: docs/assets/*.svg, *.png, *.gif

Every SVG is self-contained (fonts are subset and embedded, no external
requests, no scripts) so it animates inside a GitHub README <img>.
Every animation is switched off under prefers-reduced-motion and the static
state is the finished state, so nothing is lost for those readers.

Numbers on the charts come from README.md / STATUS.md / docs/*.md. When a
measurement changes, change it here and re-run.
"""
import base64
import logging
import html
import io
import re
import textwrap
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

logging.getLogger('fontTools').setLevel(logging.ERROR)
ROOT = Path(__file__).resolve().parent.parent
FONTS = ROOT / "android/app/src/main/res/font"
OUT = ROOT / "docs/assets"
OUT.mkdir(parents=True, exist_ok=True)

# --- Vaultline design tokens (android/.../ui/VaultDesign.kt) ------------------
BG, SURF, RAISED, SUNK, HAIR = "#0C0D0F", "#141619", "#1B1E23", "#08090A", "#272B31"
TXT, TXT2, MUTED = "#EDEAE4", "#9DA3AA", "#6B7177"
ACC, ACCD, DANGER, OK = "#E0A458", "#7A5A32", "#D9605A", "#7FB069"


def esc(s):
    return html.escape(str(s), quote=False)


# --- font embedding -----------------------------------------------------------
_FONT_FILES = {
    "VL Cond 400": FONTS / "plex_cond_regular.ttf",
    "VL Cond 600": FONTS / "plex_cond_semibold.ttf",
    "VL Mono 400": FONTS / "plex_mono_regular.ttf",
}


def _subset_b64(path, chars):
    opts = subset.Options()
    opts.layout_features = ["kern", "liga"]
    opts.notdef_outline = True
    opts.flavor = "woff2"
    font = TTFont(path)
    s = subset.Subsetter(opts)
    s.populate(text=chars)
    s.subset(font)
    buf = io.BytesIO()
    font.flavor = "woff2"
    font.save(buf)
    return base64.b64encode(buf.getvalue()).decode()


def font_css(chars):
    css = []
    for key, path in _FONT_FILES.items():
        fam, weight = key.rsplit(" ", 1)
        css.append(
            f"@font-face{{font-family:'{fam}';font-weight:{weight};font-display:swap;"
            f"src:url(data:font/woff2;base64,{_subset_b64(path, chars)}) format('woff2')}}"
        )
    css.append(
        ".c{font-family:'VL Cond','IBM Plex Sans Condensed','Arial Narrow',Arial,sans-serif;font-weight:400}"
        ".cb{font-family:'VL Cond','IBM Plex Sans Condensed','Arial Narrow',Arial,sans-serif;font-weight:600}"
        ".m{font-family:'VL Mono','IBM Plex Mono',ui-monospace,Menlo,Consolas,monospace;font-weight:400}"
    )
    return "".join(css)


def kf(name, stops):
    return f"@keyframes {name}{{" + "".join(f"{p:.3f}%{{{c}}}" for p, c in stops) + "}"


def pc(t, d):
    return t / d * 100


def T(x, y, s, cls="c", size=14, fill=TXT, anchor="start", extra=""):
    a = f' text-anchor="{anchor}"' if anchor != "start" else ""
    return f'<text x="{x}" y="{y}" class="{cls}" font-size="{size}" fill="{fill}"{a} {extra}>{esc(s)}</text>'


def write_svg(name, w, h, body, css="", title="", desc="", bg=True, radius=18):
    text = "".join(re.findall(r"<text[^>]*>(.*?)</text>", body, flags=re.S))
    text = html.unescape(re.sub(r"<[^>]+>", "", text))
    chars = "".join(sorted(set(text + " .0123456789")))
    fonts = font_css(chars) if text.strip() else ""
    bgrect = ""
    if bg:
        bgrect = (
            f'<rect width="{w}" height="{h}" rx="{radius}" fill="{BG}"/>'
        )
    border = (
        f'<rect x=".5" y=".5" width="{w-1}" height="{h-1}" rx="{radius}" fill="none" stroke="{HAIR}"/>'
        if bg
        else ""
    )
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}" '
        f'role="img" aria-labelledby="t d"><title id="t">{esc(title)}</title><desc id="d">{esc(desc)}</desc>'
        f"<style>{fonts}text{{font-kerning:normal}}{css}"
        "@media (prefers-reduced-motion:reduce){*{animation:none!important}}</style>"
        f"{bgrect}{body}{border}</svg>"
    )
    (OUT / name).write_text(svg, encoding="utf-8")
    print(f"  {name:22s} {len(svg)/1024:6.1f} KB")


def dots_pattern(pid="dots"):
    return (
        f'<pattern id="{pid}" width="24" height="24" patternUnits="userSpaceOnUse">'
        f'<circle cx="2" cy="2" r="1" fill="#1d2025"/></pattern>'
    )


def folder_glyph(x, y, stroke=TXT2, sw=1):
    return (
        f'<path transform="translate({x},{y})" d="M0,2h6l2,2.2h10v11h-18z" fill="none" '
        f'stroke="{stroke}" stroke-width="{sw}" stroke-linejoin="round"/>'
    )


def logo_mark(x, y, s, glow=False):
    """The launcher icon (android/.../drawable/ic_launcher.xml), scaled."""
    return (
        f'<g transform="translate({x},{y}) scale({s})">'
        f'<rect width="108" height="108" rx="22" fill="{BG}" stroke="{HAIR}" stroke-width="1.5"/>'
        f'<path fill="{ACC}" d="M22,30h26l7,10h31v40h-64z"/>'
        f'<path fill="{BG}" d="M29,47h50v26h-50z"/>'
        f'<path fill="{ACC}" d="M38,53h32v4h-32z M38,61h22v4h-22z"/></g>'
    )


# =============================================================================
# D-pad glyph with per-key flash animation
# =============================================================================
def dpad(cx, cy, R, uid, flashes, cycle):
    """flashes: {'U'|'D'|'L'|'R'|'OK': [t, t, ...]} seconds within `cycle`."""
    k = R * 0.22
    shapes = {
        "U": f"{cx-k*1.5},{cy-R*.42} {cx+k*1.5},{cy-R*.42} {cx},{cy-R*.8}",
        "D": f"{cx-k*1.5},{cy+R*.42} {cx+k*1.5},{cy+R*.42} {cx},{cy+R*.8}",
        "L": f"{cx-R*.42},{cy-k*1.5} {cx-R*.42},{cy+k*1.5} {cx-R*.8},{cy}",
        "R": f"{cx+R*.42},{cy-k*1.5} {cx+R*.42},{cy+k*1.5} {cx+R*.8},{cy}",
    }
    g = [
        f'<circle cx="{cx}" cy="{cy}" r="{R}" fill="{SURF}" stroke="{HAIR}" stroke-width="1.5"/>',
        f'<circle cx="{cx}" cy="{cy}" r="{R-5}" fill="none" stroke="#1d2025"/>',
    ]
    css = []
    for key, pts in shapes.items():
        g.append(f'<polygon points="{pts}" fill="{MUTED}" opacity=".55" stroke-linejoin="round"/>')
        g.append(f'<polygon class="{uid}{key}" points="{pts}" fill="{ACC}" opacity="0" stroke="{ACC}" stroke-width="2" stroke-linejoin="round"/>')
        ts = flashes.get(key, [])
        if ts:
            stops = [(0, "opacity:0")]
            for t in sorted(ts):
                stops += [(pc(max(t - 0.08, 0), cycle), "opacity:0"), (pc(t, cycle), "opacity:1"), (pc(t + 0.4, cycle), "opacity:0")]
            stops.append((100, "opacity:0"))
            css.append(kf(f"{uid}{key}k", stops))
            css.append(f".{uid}{key}{{animation:{uid}{key}k {cycle}s linear infinite}}")
    g.append(f'<circle cx="{cx}" cy="{cy}" r="{R*.3}" fill="{RAISED}" stroke="{HAIR}"/>')
    g.append(T(cx, cy + R * .1, "OK", "cb", R * .26, TXT, "middle"))
    return "".join(g), "".join(css)


# =============================================================================
# hero.svg
# =============================================================================
def tv_screen(uid, cycle=9.0, animated=True):
    """Mini reconstruction of the browse screen (432x243 bezel) in local coords."""
    names = [[".atvtools", ".tvcc", "Android", "com.tcl.ttvs"], ["Documents", "Download", "Movies", "Music"]]
    path = [(0, 0), (1, 0), (2, 0), (2, 1), (1, 1), (0, 1)]
    hold, move = 1.3, 0.2
    step = cycle / len(path)
    g = [
        f'<rect width="432" height="243" rx="14" fill="{RAISED}" stroke="{HAIR}"/>',
        f'<rect x="8" y="8" width="416" height="227" rx="6" fill="{BG}"/>',
        '<g transform="translate(8,8)">',
        f'<rect x="14" y="12" width="2" height="14" fill="{ACC}"/>',
        T(22, 24, "Internal storage", "cb", 12, TXT),
        T(402, 22, "GRID · NAME · 13 items", "m", 6.5, TXT2, "end"),
        T(12, 44, "STORAGE", "cb", 6, TXT2, extra='letter-spacing="1.2"'),
    ]
    for i, (a, b) in enumerate([("Internal storage", "934 MB free"), ("USB drive", "NTFS · 31 GB free")]):
        y = 50 + i * 34
        g.append(f'<rect x="12" y="{y}" width="84" height="28" rx="3" fill="{SURF}" stroke="{HAIR}"/>')
        g.append(T(18, y + 12, a, "c", 8, TXT))
        g.append(T(18, y + 22, b, "m", 5.5, TXT2))
    for r in range(2):
        for c in range(4):
            x, y = 108 + c * 76, 44 + r * 72
            g.append(f'<rect x="{x}" y="{y}" width="68" height="64" rx="3" fill="{SURF}" stroke="{HAIR}"/>')
            g.append(folder_glyph(x + 8, y + 9))
            g.append(T(x + 8, y + 42, names[r][c], "c", 9, TXT))
            g.append(T(x + 8, y + 56, "FOLDER", "cb", 5.5, MUTED, extra='letter-spacing="1"'))
    # focus ring
    g.append(
        f'<rect class="{uid}ring" x="107" y="43" width="70" height="66" rx="4" fill="{ACC}" fill-opacity=".09" '
        f'stroke="{ACC}" stroke-width="1.6"/>'
    )
    g.append(f'<rect x="0" y="198" width="416" height="1" fill="{HAIR}"/>')
    g.append(T(14, 214, "FOLDER · .atvtools", "m", 6.5, TXT2))
    g.append(T(402, 214, "OK OPEN   MENU   BACK", "m", 6.5, TXT2, "end"))
    g.append("</g>")
    css = []
    stops = []
    for i, (c, r) in enumerate(path):
        t0 = i * step
        stops.append((pc(t0, cycle) if i else 0, f"transform:translate({c*76}px,{r*72}px)"))
        stops.append((pc(t0 + step - 0.2, cycle), f"transform:translate({c*76}px,{r*72}px)"))
    stops.append((100, "transform:translate(0px,0px)"))
    css.append(kf(f"{uid}ringk", stops))
    css.append(f".{uid}ring{{animation:{uid}ringk {cycle}s cubic-bezier(.5,0,.2,1) infinite}}")
    # key flashes: moves R,R,D,L,L,U happen at the end of each state
    dirs = ["R", "R", "D", "L", "L", "U"]
    flashes = {}
    for i, d in enumerate(dirs):
        flashes.setdefault(d, []).append((i + 1) * step - 0.2)
    return "".join(g), "".join(css), flashes, cycle


def build_hero():
    uid = "h"
    tv, tvcss, flashes, cycle = tv_screen(uid)
    pad, padcss = dpad(736, 382, 40, "hp", flashes, cycle)
    chips = ["RUST CORE", "KOTLIN + COMPOSE", "1 GB RAM"]
    cx, chip_svg = 56, []
    for s in chips:
        w = len(s) * 8.4 + 30
        chip_svg.append(f'<rect x="{cx}" y="334" width="{w:.0f}" height="28" rx="14" fill="{SURF}" stroke="{HAIR}"/>')
        chip_svg.append(f'<circle cx="{cx+14}" cy="348" r="3" fill="{ACC}"/>')
        chip_svg.append(T(cx + 24, 352.5, s, "m", 11.5, TXT, extra='letter-spacing=".8"'))
        cx += w + 10
    body = (
        f"<defs>{dots_pattern()}"
        f'<radialGradient id="glow" cx="50%" cy="50%" r="50%"><stop offset="0" stop-color="{ACC}" stop-opacity=".22"/><stop offset="1" stop-color="{ACC}" stop-opacity="0"/></radialGradient>'
        f'<clipPath id="r"><rect width="1000" height="440" rx="18"/></clipPath></defs>'
        '<g clip-path="url(#r)"><rect width="1000" height="440" fill="url(#dots)"/>'
        f'<ellipse class="glow" cx="736" cy="190" rx="330" ry="230" fill="url(#glow)"/></g>'
        f'<g class="in1">{logo_mark(56,62,.55)}</g>'
        f'<g class="in2">{T(56,158,"ANDROID TV  ·  FILE MANAGER","m",12,ACC,extra="letter-spacing=\"3\"")}'
        f'{T(52,238,"Vaultline","cb",84,TXT,extra="letter-spacing=\"-1.5\"")}</g>'
        f'<g class="in3">{T(56,278,"A fast, D-pad-first file manager with a Rust core","c",23,TXT2)}'
        f'{T(56,308,"and a thin Kotlin shell. Built for a 1 GB TV.","c",23,TXT2)}</g>'
        f'<g class="in4">{"".join(chip_svg)}</g>'
        f'{T(56,404,"v0.1.0  ·  Apache-2.0  ·  verified on a TCL C06 (MT5867, Android 11)","m",11.5,MUTED)}'
        f'<g class="tv">'
        f'<g transform="translate(520,56)">{tv}'
        f'<path d="M190,243h52l8,22h-68z" fill="{RAISED}" stroke="{HAIR}"/>'
        f'<rect x="150" y="265" width="132" height="6" rx="3" fill="{RAISED}" stroke="{HAIR}"/></g></g>'
        f'<g class="in5">{pad}{T(796,376,"ARROWS + OK","cb",15,ACC,extra="letter-spacing=\"1.5\"")}'
        f'{T(796,396,"that is the whole interface","c",13,TXT2)}</g>'
    )
    css = (
        tvcss + padcss +
        kf("up", [(0, "opacity:0;transform:translateY(14px)"), (100, "opacity:1;transform:none")]) +
        kf("pop", [(0, "opacity:0;transform:translateY(18px) scale(.97)"), (100, "opacity:1;transform:none")]) +
        kf("breathe", [(0, "opacity:.75"), (50, "opacity:1"), (100, "opacity:.75")]) +
        ".in1{animation:up .7s .05s both}.in2{animation:up .7s .2s both}.in3{animation:up .7s .35s both}"
        ".in4{animation:up .7s .5s both}.in5{animation:up .7s .9s both}"
        ".tv{animation:pop .9s .3s cubic-bezier(.2,.7,.2,1) both;transform-box:fill-box}"
        ".glow{animation:breathe 5s ease-in-out infinite}"
    )
    write_svg("hero.svg", 1000, 440, body, css,
              "Vaultline: a D-pad-first file manager for Android TV",
              "Animated banner. A TV screen shows the Vaultline folder grid while a copper focus ring hops between folders, driven by the arrow keys of a D-pad below it.")


# =============================================================================
# tagline.svg  (typewriter, cycling)
# =============================================================================
def build_tagline():
    lines = [
        "10,000 entries listed in 128 ms (native core)",
        "96 MP JPEG on screen in 0.8 s, on a 1 GB TV",
        "every action reachable with arrows + OK",
        "24 MP AVIF in 1.1 s, down from 7.8 s",
    ]
    cw, x0, fs = 13.2, 66, 22
    win, D = 3.8, 3.8 * len(lines)
    body, css = [f'<rect x="2" y="2" width="996" height="60" rx="14" fill="{SURF}"/>',
                 T(30, 41, ">", "m", fs, ACC)], []
    for i, s in enumerate(lines):
        w = len(s) * cw
        s0 = i * win
        body.append(f'<g class="l{i}">{T(x0,41,s,"m",fs,TXT)}'
                    f'<g class="cv{i}"><rect x="{x0}" y="14" width="{w+30:.1f}" height="36" fill="{SURF}"/>'
                    f'<rect class="cur" x="{x0}" y="16" width="9" height="30" fill="{ACC}"/></g></g>')
        css.append(kf(f"l{i}k", [(0, "opacity:0"), (pc(s0, D) if i else 0.001, "opacity:0"), (pc(s0 + .05, D), "opacity:1"),
                                (pc(s0 + win - .45, D), "opacity:1"), (pc(s0 + win - .25, D), "opacity:0"), (100, "opacity:0")]))
        css.append(kf(f"cv{i}k", [(0, "transform:translateX(0)"), (pc(s0 + .1, D), "transform:translateX(0);animation-timing-function:steps(%d,end)" % len(s)),
                                 (pc(s0 + 1.9, D), f"transform:translateX({w:.1f}px)"), (100, f"transform:translateX({w:.1f}px)")]))
        css.append(f".l{i}{{opacity:{1 if i==0 else 0};animation:l{i}k {D}s linear infinite}}"
                   f".cv{i}{{transform:translateX({w:.1f}px);animation:cv{i}k {D}s linear infinite}}")
    css.append(kf("blink", [(0, "opacity:1"), (50, "opacity:1"), (50.01, "opacity:0"), (100, "opacity:0")]))
    css.append(".cur{animation:blink 1s linear infinite}")
    write_svg("tagline.svg", 1000, 64, "".join(body), "".join(css),
              "Vaultline in one line, cycling",
              "A typewriter line cycling through: 10,000 entries listed in 128 ms; 96 MP JPEG on screen in 0.8 s; every action reachable with arrows and OK; 24 MP AVIF in 1.1 s down from 7.8 s.", radius=14)


# =============================================================================
# features.svg
# =============================================================================
def icon(kind, x, y):
    s = f'stroke="{ACC}" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round"'
    paths = {
        "dpad": f'<circle cx="14" cy="14" r="11" {s}/><path d="M14 6v5M14 17v5M6 14h5M17 14h5" {s}/>',
        "grid": f'<rect x="3" y="3" width="9" height="9" rx="2" {s}/><rect x="16" y="3" width="9" height="9" rx="2" {s}/><rect x="3" y="16" width="9" height="9" rx="2" {s}/><rect x="16" y="16" width="9" height="9" rx="2" {s}/>',
        "expand": f'<path d="M4 10V4h6M18 4h6v6M24 18v6h-6M10 24H4v-6" {s}/><rect x="10" y="10" width="8" height="8" rx="1.5" {s}/>',
        "play": f'<rect x="3" y="5" width="22" height="18" rx="4" {s}/><path d="M12 10l6 4-6 4z" {s}/>',
        "info": f'<circle cx="14" cy="14" r="11" {s}/><path d="M14 13v6" {s}/><circle cx="14" cy="9.5" r=".6" {s}/>',
        "gear": f'<path d="M14 3l9 5v12l-9 5-9-5V8z" {s}/><circle cx="14" cy="14" r="3.5" {s}/>',
    }
    return f'<g transform="translate({x},{y})">{paths[kind]}</g>'


def build_features():
    cards = [
        ("dpad", "D-pad first", "Every action lives in an on-screen bar. No MENU key needed, because many TV remotes never send it.", "ARROWS + OK"),
        ("grid", "Previews everywhere", "Thumbnails for images, RAW, AVIF and video frames in grid and list, cached in RAM and on disk.", "JPEG 110 ms COLD"),
        ("expand", "Viewer up to 96 MP", "Scaled JPEG decode, EXIF orientation, zoom and pan with the D-pad. HEIC, AVIF and RAW too.", "96 MP IN 0.8 s"),
        ("play", "Hardware playback", "Media3 on the TV's own decoders. Resume, 10 s seek, sidecar .srt/.ass/.vtt subtitles.", "H.264 · HEVC · VP9 · AV1"),
        ("info", "Honest errors", "Names the stream the TV cannot decode and prints the ffmpeg fix, not a raw codec dump.", "10-BIT · 4:2:2 · 4K"),
        ("gear", "Rust core", "Listing, sorting and decoding in Rust behind a panic-contained JNI boundary.", "10K ENTRIES · 128 ms"),
    ]
    W, H, cw, ch, gap = 1000, 420, 300, 176, 20
    body, css = [], []
    for i, (ic, title, desc, metric) in enumerate(cards):
        c, r = i % 3, i // 3
        x, y = 30 + c * (cw + gap), 24 + r * (ch + gap)
        lines = textwrap.wrap(desc, 40)
        body.append(
            f'<g class="card" style="animation-delay:{.12*i:.2f}s">'
            f'<rect x="{x}" y="{y}" width="{cw}" height="{ch}" rx="14" fill="{SURF}" stroke="{HAIR}"/>'
            f'<rect x="{x}" y="{y+20}" width="3" height="28" fill="{ACC}"/>'
            f'{icon(ic, x+22, y+20)}'
            f'{T(x+62,y+41,title,"cb",20,TXT)}'
            + "".join(T(x + 22, y + 78 + j * 18, ln, "c", 14, TXT2) for j, ln in enumerate(lines))
            + f'{T(x+22,y+ch-18,metric,"m",12,ACC,extra="letter-spacing=\".8\"")}</g>'
        )
    css.append(kf("cardin", [(0, "opacity:0;transform:translateY(16px)"), (100, "opacity:1;transform:none")]))
    css.append(".card{animation:cardin .7s cubic-bezier(.2,.7,.2,1) both}")
    write_svg("features.svg", W, H, "".join(body), "".join(css),
              "Vaultline feature highlights",
              "Six cards: D-pad first, previews everywhere, viewer up to 96 megapixels, hardware playback, honest errors, and a Rust core.", bg=False)


# =============================================================================
# perf.svg  (cold preview latency)
# =============================================================================
def build_perf():
    groups = [
        ("STILLS", [("JPEG", 110), ("PNG", 120), ("WebP", 116), ("GIF", 208)]),
        ("RAW", [("NEF", 145), ("CR2", 442)]),
        ("VIDEO FRAME", [("H.264", (299, 402)), ("HEVC", 346), ("MXF", 290), ("MPG", 530)]),
        ("LARGE", [("96 MP JPEG", 443)]),
        ("AVIF · OFF SCALE", [("AVIF", "off")]),
    ]
    x0, top, rh = 216, 116, 26
    body = [
        T(40, 46, "Cold preview latency", "cb", 26, TXT),
        T(40, 70, "First decode with nothing cached, on the TCL C06 (1 GB RAM, 32-bit ARM). Shorter is faster.", "c", 14.5, TXT2),
    ]
    body.append(f'<line x1="40" y1="84" x2="960" y2="84" stroke="{HAIR}"/>')
    css, idx, y = [], 0, top
    total_h = sum(len(g[1]) * rh + 12 for g in groups)
    for v in range(0, 700, 100):
        gx = x0 + v
        body.append(f'<line x1="{gx}" y1="{top-8}" x2="{gx}" y2="{top+total_h-12}" stroke="#1d2025"/>')
        body.append(T(gx, top - 14, f"{v}" + (" ms" if v == 600 else ""), "m", 11, TXT2, "middle"))
    for gname, items in groups:
        body.append(T(40, y + 17, gname, "m", 10.5, MUTED, extra='letter-spacing="1.6"'))
        for label, val in items:
            cy = y + 13
            delay = idx * 0.07
            body.append(T(x0 - 14, cy + 4.5, label, "c", 14, TXT, "end"))
            if val == "off":
                bw = 600
                body.append(f'<rect class="bar" style="animation-delay:{delay:.2f}s" x="{x0}" y="{cy-5}" width="{bw}" height="10" rx="4" fill="{ACC}"/>')
                body.append(f'<path class="val" style="animation-delay:{delay+.6:.2f}s" d="M{x0+bw-30},{cy+9} l12,-18 M{x0+bw-18},{cy+9} l12,-18" stroke="{BG}" stroke-width="4"/>')
                body.append(f'<g class="val" style="animation-delay:{delay+.5:.2f}s">{T(x0+bw+14,cy+4.5,"0.8–4.8 s","m",12.5,TXT)}</g>')
            elif isinstance(val, tuple):
                lo, hi = val
                body.append(f'<rect class="bar" style="animation-delay:{delay:.2f}s" x="{x0}" y="{cy-5}" width="{lo}" height="10" rx="4" fill="{ACC}"/>')
                body.append(f'<rect class="bar" style="animation-delay:{delay+.15:.2f}s" x="{x0+lo-4}" y="{cy-5}" width="{hi-lo+4}" height="10" rx="4" fill="{ACC}" opacity=".38"/>')
                body.append(f'<g class="val" style="animation-delay:{delay+.5:.2f}s">{T(x0+hi+10,cy+4.5,f"{lo}–{hi} ms","m",12.5,TXT)}</g>')
            else:
                body.append(f'<rect class="bar" style="animation-delay:{delay:.2f}s" x="{x0}" y="{cy-5}" width="{val}" height="10" rx="4" fill="{ACC}"/>')
                body.append(f'<g class="val" style="animation-delay:{delay+.5:.2f}s">{T(x0+val+10,cy+4.5,f"{val} ms","m",12.5,TXT)}</g>')
            y += rh
            idx += 1
        y += 12
    fy = y + 8
    notes = [
        ("1–2 ms", "from the memory LRU or the disk cache"),
        ("Remembered", "a file with no preview leaves a zero-byte marker"),
        ("Warm-ahead", "the next ~48 previews decode in the background"),
    ]
    for i, (h, t) in enumerate(notes):
        nx = 40 + i * 308
        body.append(f'<g class="val" style="animation-delay:{2.2+i*.15:.2f}s"><rect x="{nx}" y="{fy}" width="296" height="62" rx="12" fill="{SURF}" stroke="{HAIR}"/>'
                    f'{T(nx+16,fy+26,h,"cb",17,ACC)}{T(nx+16,fy+46,t,"c",13,TXT2)}</g>')
    H = fy + 62 + 28
    css.append(kf("grow", [(0, "transform:scaleX(0)"), (100, "transform:scaleX(1)")]))
    css.append(kf("fade", [(0, "opacity:0"), (100, "opacity:1")]))
    css.append(".bar{transform-box:fill-box;transform-origin:left center;animation:grow .9s cubic-bezier(.2,.7,.2,1) both}.val{animation:fade .5s both}")
    write_svg("perf.svg", 1000, H, "".join(body), "".join(css),
              "Cold preview latency on the TCL C06",
              "Horizontal bars of first-decode preview time: JPEG 110 ms, PNG 120, WebP 116, GIF 208, NEF 145, CR2 442, H.264 frame 299 to 402, HEVC 346, MXF 290, MPG 530, 96 megapixel JPEG 443, AVIF 0.8 to 4.8 seconds. Cached previews answer in 1 to 2 ms.")


# =============================================================================
# avif-race.svg
# =============================================================================
def build_avif():
    S = 0.105                        # px per ms
    x0, speed = 40, 2.0              # animation plays 2x real time
    segs = [("page load", 900, "#4b5159"), ("AV1 decode", 2026, ACCD), ("canvas + WebP", 3717, DANGER), ("other", 1155, "#33383f")]
    new_ms = 1084
    D = 7.798 / speed + 3.6
    body = [
        T(40, 44, "AVIF in the viewer", "cb", 26, TXT),
        T(40, 68, "A 4000×6000 (24 MP) file on the TCL C06, cold start. The bars fill at 2× real time.", "c", 14.5, TXT2),
        f'<line x1="40" y1="84" x2="960" y2="84" stroke="{HAIR}"/>',
    ]
    css = []

    def seg(i, tag, start, ms, y, h, color, name, label_dy):
        px = ms * S
        sx = x0 + start * S
        t0, t1 = start / 1000 / speed, (start + ms) / 1000 / speed
        css.append(kf(f"{tag}{i}", [(0, "transform:scaleX(0)"), (pc(t0, D), "transform:scaleX(0)"), (pc(t1, D), "transform:scaleX(1)"), (95, "transform:scaleX(1)"), (100, "transform:scaleX(1)")]))
        css.append(kf(f"{tag}l{i}", [(0, "opacity:0"), (pc(t1, D), "opacity:0"), (pc(t1 + .25, D), "opacity:1"), (95, "opacity:1"), (100, "opacity:1")]))
        css.append(f".{tag}{i}{{transform-box:fill-box;transform-origin:left center;animation:{tag}{i} {D}s linear infinite}}"
                   f".{tag}l{i}{{animation:{tag}l{i} {D}s linear infinite}}")
        out = f'<rect class="{tag}{i}" x="{sx+ (2 if start else 0):.1f}" y="{y}" width="{max(px-2,1):.1f}" height="{h}" rx="3" fill="{color}"/>'
        if name:
            ms_line = "" if name.startswith("cold") else T(sx + (2 if start else 0), y + h + 37, f"{ms:,} ms", "m", 12.5, TXT)
            out += f'<g class="{tag}l{i}">{T(sx+ (2 if start else 0),y+h+20,name,"c",13,TXT2)}{ms_line}</g>'
        return out

    yo, yn, bh = 140, 290, 40
    body.append(T(40, yo - 18, "BEFORE  ·  hidden page decodes, canvas re-encodes to WebP, Kotlin rebuilds a Bitmap", "m", 11, TXT2, extra='letter-spacing="1"'))
    body.append(T(40, yn - 18, "NOW  ·  a black page with one <img>, served straight from disk", "m", 11, ACC, extra='letter-spacing="1"'))
    start = 0
    for i, (n, ms, col) in enumerate(segs):
        body.append(seg(i, "o", start, ms, yo, bh, col, n, 0))
        start += ms
    body.append(seg(0, "n", 0, new_ms, yn, bh, ACC, "cold start, three fresh launches: 987 / 1,083 / 1,084 ms", 0))
    # totals
    tot_o = pc(7.798 / speed, D)
    css.append(kf("tot_o", [(0, "opacity:0"), (tot_o, "opacity:0"), (tot_o + .6, "opacity:1"), (95, "opacity:1"), (100, "opacity:1")]))
    tot_n = pc(new_ms / 1000 / speed, D)
    css.append(kf("tot_n", [(0, "opacity:0;transform:translateY(6px)"), (tot_n, "opacity:0;transform:translateY(6px)"), (tot_n + 1.2, "opacity:1;transform:none"), (95, "opacity:1;transform:none"), (100, "opacity:1;transform:none")]))
    css.append(f".tot_o{{animation:tot_o {D}s linear infinite}}.tot_n{{animation:tot_n {D}s linear infinite}}")
    ex = x0 + 7798 * S
    body.append(f'<g class="tot_o">{T(ex+12,yo+27,"7,798 ms","cb",20,TXT)}</g>')
    body.append(f'<g class="tot_n">{T(x0+new_ms*S+18,yn+28,"1,084 ms","cb",20,ACC)}'
                f'{T(x0+new_ms*S+120,yn+28,"7.2× faster","cb",20,TXT)}</g>')
    # playhead
    ph_w = 7798 * S
    css.append(kf("ph", [(0, "transform:translateX(0);opacity:1"), (pc(7.798 / speed, D), f"transform:translateX({ph_w:.1f}px);opacity:1"), (pc(7.798 / speed, D) + .5, f"transform:translateX({ph_w:.1f}px);opacity:0"), (100, "opacity:0")]))
    css.append(f".ph{{animation:ph {D}s linear infinite;opacity:0}}")
    body.append(f'<line class="ph" x1="{x0}" y1="108" x2="{x0}" y2="{yn+bh+6}" stroke="{TXT}" stroke-opacity=".28" stroke-dasharray="3 4"/>')
    # axis
    ay = yn + bh + 56
    body.append(f'<line x1="{x0}" y1="{ay}" x2="{x0+8000*S}" y2="{ay}" stroke="{HAIR}"/>')
    for s in range(0, 9, 2):
        gx = x0 + s * 1000 * S
        body.append(f'<line x1="{gx}" y1="{ay}" x2="{gx}" y2="{ay+5}" stroke="{MUTED}"/>')
        body.append(T(gx, ay + 20, f"{s} s", "m", 11, TXT2, "middle"))
    # stat cards
    cy = ay + 40
    stats = [("104.7 → 90.3 MB", "peak PSS with the picture on screen"), ("175 ms", "reopening while the page is alive"), ("No size cap", "the old path stopped at 1920×1088")]
    for i, (h, t) in enumerate(stats):
        nx = 40 + i * 308
        body.append(f'<rect x="{nx}" y="{cy}" width="296" height="62" rx="12" fill="{SURF}" stroke="{HAIR}"/>{T(nx+16,cy+26,h,"cb",17,ACC)}{T(nx+16,cy+46,t,"c",13,TXT2)}')
    H = cy + 62 + 28
    css.append(f".grp{{animation:gl {D}s linear infinite}}" + kf("gl", [(0, "opacity:0"), (1.5, "opacity:1"), (95, "opacity:1"), (100, "opacity:0")]))
    inner = "".join(body)
    # bars/labels fade as a whole at loop end
    write_svg("avif-race.svg", 1000, H, f'<g class="grp">{inner}</g>', "".join(css).replace(f".grp{{animation:gl {D}s linear infinite}}", f".grp{{animation:gl {D}s linear infinite}}"),
              "AVIF viewer: 7,798 ms before, 1,084 ms now",
              "Two bars race for a 4000 by 6000 AVIF. The old canvas path takes 7,798 ms in four stages. The new WebView image path takes 1,084 ms, 7.2 times faster, and peak memory drops from 104.7 to 90.3 MB.")


# =============================================================================
# architecture.svg
# =============================================================================
def box(x, y, w, h, title, sub="", dashed=False, accent=False, fill=SURF):
    st = f'stroke="{ACC if accent else HAIR}"' + (' stroke-dasharray="4 4"' if dashed else "")
    out = f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="10" fill="{fill}" {st}/>'
    out += T(x + 14, y + 25, title, "cb", 14.5, TXT)
    for i, ln in enumerate(sub if isinstance(sub, list) else ([sub] if sub else [])):
        out += T(x + 14, y + 44 + i * 16, ln, "c", 12.5, TXT2)
    return out


def build_arch():
    W, H = 1000, 590
    body = [f"<defs>{dots_pattern()}</defs>", f'<rect width="{W}" height="{H}" rx="18" fill="url(#dots)"/>']
    css = []
    # --- Kotlin band
    body.append(f'<rect x="30" y="30" width="660" height="200" rx="14" fill="{RAISED}" fill-opacity=".55" stroke="{HAIR}"/>')
    body.append(T(48, 56, "KOTLIN SHELL", "m", 11.5, ACC, extra='letter-spacing="2.5"') + T(196, 56, "android/app  ·  Activity, storage, Media3, drawing", "c", 13, TXT2))
    kb = [("Compose TV UI", ["Browser, viewers, settings", "own focus model"]),
          ("Media3 player", ["hardware decode, resume", "subtitles, codec messages"]),
          ("ThumbnailStore", ["memory LRU + disk cache", "warm-ahead pass"]),
          ("WebPhoto", ["WebView <img> for AVIF", "HiddenWebAvif for previews"])]
    for i, (t, s) in enumerate(kb):
        body.append(box(46 + i * 160, 76, 150, 80, t, s))
    body.append(box(46, 168, 150, 48, "StorageRepository", ""))
    body.append(box(206, 168, 150, 48, "MediaFormats", ""))
    body.append(T(372, 190, "one routing table decides the", "c", 12.5, TXT2) + T(372, 206, "grid, the list and the viewer", "c", 12.5, TXT2))
    # --- bridge: ffi
    body.append(f'<rect x="30" y="262" width="660" height="56" rx="12" fill="{SURF}" stroke="{ACC}"/>')
    body.append(T(48, 286, "vaultline-ffi", "cb", 16, TXT) + T(160, 286, "the only JNI surface", "c", 13.5, ACC))
    body.append(T(48, 305, "JSON for listings  ·  packed pixels for images  ·  catch_unwind on every entry point  ·  all calls bounded", "c", 12.5, TXT2))
    # --- Rust band
    body.append(f'<rect x="30" y="350" width="660" height="206" rx="14" fill="{RAISED}" fill-opacity=".55" stroke="{HAIR}"/>')
    body.append(T(48, 376, "RUST CORE", "m", 11.5, ACC, extra='letter-spacing="2.5"') + T(168, 376, "crates/  ·  no Android types, testable on a laptop", "c", 13, TXT2))
    rc = [("vaultline-vfs", ["VirtualFs trait,", "OS-backed impl,", "mount fs type"]),
          ("vaultline-fs", ["classify, natural sort,", "listing, search,", "size formatting"]),
          ("vaultline-image", ["bounded decode, scaled JPEG,", "RAW preview, AVIF container,", "thumbnails"])]
    rx_ = [46, 232, 418]
    for (t, s), x in zip(rc, rx_):
        body.append(box(x, 396, 170, 94, t, s))
    body.append(box(604 - 0, 396, 72, 94, "", "", dashed=True))
    body.append(T(640, 432, "bench", "cb", 13, TXT, "middle") + T(640, 450, "on-device", "c", 11.5, TXT2, "middle") + T(640, 466, "timing", "c", 11.5, TXT2, "middle"))
    body.append(T(48, 530, "vaultline-fs depends on vfs · ffi depends on vfs, fs and image · bench on vfs and fs", "c", 12.5, TXT2))
    # connectors ffi -> crates
    for x in (131, 317, 503):
        body.append(f'<path d="M{x},318 V396" stroke="{HAIR}" stroke-width="1.5" stroke-dasharray="3 3"/>')
    # --- Android platform column
    body.append(f'<rect x="730" y="30" width="240" height="334" rx="14" fill="{RAISED}" fill-opacity=".55" stroke="{HAIR}"/>')
    body.append(T(748, 56, "ANDROID PLATFORM", "m", 11.5, ACC, extra='letter-spacing="2.5"'))
    plat = [("MediaCodec", ["video frames, AV1 stills,", "hardware decoders"]),
            ("WebView (Chromium)", ["draws AVIF with its own", "decoder, no size ceiling"]),
            ("BitmapFactory", ["JPEG above 8 MP, HEIC"]),
            ("/storage volumes", ["internal + USB, real paths", "NTFS via kernel (read-only)"])]
    py = [72, 148, 224, 290]
    ph = [66, 66, 56, 64]
    for (t, s), y, h in zip(plat, py, ph):
        body.append(box(746, y, 208, h, t, s))
    body.append(f'<path d="M690,126 H716 V105 M716,126 V257 M716,181 H746 M716,105 H746 M716,252 H746 M716,322 H746" stroke="{HAIR}" stroke-width="1.5" fill="none"/>')
    body.append(f'<path d="M690,126 H746" stroke="{HAIR}" stroke-width="0"/>')
    # --- animated packets
    pk = []
    for i, x in enumerate((131, 317, 503)):
        pk.append(f'<circle class="pd" style="animation-delay:{i*.55:.2f}s" cx="{x}" cy="232" r="3.5" fill="{ACC}"/>')
        pk.append(f'<circle class="pu" style="animation-delay:{i*.55+.9:.2f}s" cx="{x+10}" cy="396" r="3" fill="{TXT2}"/>')
    # Kotlin -> ffi short links
    for x in (121, 281, 441, 601):
        body.append(f'<path d="M{x},232 V262" stroke="{HAIR}" stroke-width="1.5" stroke-dasharray="3 3"/>')
    for i, x in enumerate((121, 281, 441)):
        pk.append(f'<circle class="pa" style="animation-delay:{i*.5:.2f}s" cx="{x}" cy="232" r="3.5" fill="{ACC}"/>')
    pk.append(f'<circle class="pe" cx="716" cy="105" r="3.5" fill="{ACC}"/>')
    body.append("".join(pk))
    body.append(T(730, 392, "Rust owns listing, decoding and probing.", "cb", 14.5, TXT))
    body.append(T(730, 412, "Kotlin owns only what Android", "c", 14, TXT2) + T(730, 430, "requires: lifecycle, permissions,", "c", 14, TXT2) + T(730, 448, "MediaCodec/Media3 and drawing.", "c", 14, TXT2))
    body.append(f'<rect x="730" y="468" width="240" height="88" rx="12" fill="{SURF}" stroke="{HAIR}"/>')
    body.append(T(746, 494, "7.1 MB", "cb", 20, ACC) + T(746, 514, "release APK, armeabi-v7a only", "c", 13, TXT2))
    body.append(T(746, 536, "R8 shrinking, fat LTO, one ABI", "c", 13, TXT2))
    css.append(kf("dn", [(0, "opacity:0;transform:translateY(0)"), (10, "opacity:1"), (85, "opacity:1"), (100, "opacity:0;transform:translateY(120px)")]))
    css.append(kf("pe", [(0, "opacity:0;transform:translate(0,0)"), (10, "opacity:1"), (45, "opacity:1;transform:translate(0,0)"), (60, "opacity:1;transform:translate(0,76px)"), (100, "opacity:0;transform:translate(0,76px)")]))
    css.append(kf("dn2", [(0, "opacity:0;transform:translateY(0)"), (10, "opacity:1"), (85, "opacity:1"), (100, "opacity:0;transform:translateY(30px)")]))
    css.append(kf("up2", [(0, "opacity:0;transform:translateY(0)"), (10, "opacity:1"), (85, "opacity:1"), (100, "opacity:0;transform:translateY(-78px)")]))
    css.append(".pd{opacity:0;animation:dn 2.6s linear infinite}.pu{opacity:0;animation:up2 2.6s linear infinite}"
               ".pa{opacity:0;animation:dn2 1.6s linear infinite}.pe{opacity:0;animation:pe 2.2s ease-in-out infinite}")
    write_svg("architecture.svg", W, H, "".join(body), "".join(css),
              "Vaultline architecture",
              "Three layers. A Kotlin shell with Compose UI, Media3, thumbnail store and WebView paths. A single JNI surface, vaultline-ffi. A Rust core of vfs, fs and image crates. The shell also calls Android MediaCodec, WebView, BitmapFactory and storage volumes.")


# =============================================================================
# controls.svg
# =============================================================================
def build_controls():
    W, H = 1000, 500
    step = 1.1
    bars = [
        ("BROWSER", ["UP", "SORT", "ORDER", "LAYOUT", "RESCAN", "SETTINGS"], "Go up a level, sort, flip order, switch grid and list, rescan, open settings."),
        ("IMAGE VIEWER", ["ZOOM", "DETAILS", "PREV", "NEXT", "CLOSE"], "OK zooms to 2×. Arrows pan. DETAILS shows decoded size, source and zoom."),
        ("VIDEO PLAYER", ["PLAY", "−10s", "+10s", "INFO", "CLOSE"], "Two DOWNs from playback focus the bar. Resume position is remembered."),
    ]
    body = [f"<defs>{dots_pattern()}</defs>", f'<rect width="{W}" height="{H}" rx="18" fill="url(#dots)"/>']
    css = []
    pad, padcss = dpad(135, 150, 58, "cp", {"R": [0.3 + i * step for i in range(12)]}, step * 6)
    css.append(padcss)
    body.append(f'<rect x="56" y="48" width="158" height="392" rx="44" fill="{SURF}" stroke="{HAIR}" stroke-width="1.5"/>')
    body.append(pad)
    body.append(f'<rect x="80" y="262" width="52" height="28" rx="14" fill="{RAISED}" stroke="{HAIR}"/>{T(106,281,"BACK","cb",11.5,TXT,"middle")}')
    body.append(f'<rect x="140" y="262" width="52" height="28" rx="14" fill="none" stroke="{MUTED}" stroke-dasharray="3 3"/>{T(166,281,"MENU","cb",11.5,TXT2,"middle")}')
    body.append(T(166, 308, "optional", "c", 11.5, TXT2, "middle"))
    for i in range(3):
        body.append(f'<rect x="{82+i*32}" y="330" width="22" height="22" rx="11" fill="{RAISED}" stroke="{HAIR}"/>')
    body.append(T(135, 392, "Arrows move focus.", "cb", 13, TXT, "middle") + T(135, 410, "OK acts. BACK steps out.", "c", 13, TXT2, "middle"))
    # action bars
    bx = 300
    for bi, (name, pills, desc) in enumerate(bars):
        y = 52 + bi * 120
        n = len(pills)
        cyc = n * step + 0.6
        body.append(T(bx, y, name, "m", 11.5, ACC, extra='letter-spacing="2.5"'))
        body.append(f'<rect x="{bx}" y="{y+12}" width="660" height="50" rx="12" fill="{SURF}" stroke="{HAIR}"/>')
        px = bx + 12
        for k, p in enumerate(pills):
            w = len(p) * 9.2 + 30
            body.append(f'<rect x="{px:.1f}" y="{y+21}" width="{w:.1f}" height="32" rx="8" fill="{RAISED}" stroke="{HAIR}"/>')
            body.append(T(px + w / 2, y + 42, p, "cb", 13, TXT, "middle", 'letter-spacing=".8"'))
            body.append(f'<rect class="f{bi}_{k}" x="{px-2:.1f}" y="{y+19}" width="{w+4:.1f}" height="36" rx="10" fill="{ACC}" fill-opacity=".12" stroke="{ACC}" stroke-width="2"/>')
            t0, t1 = k * step, (k + 1) * step
            css.append(kf(f"f{bi}_{k}", [(0, "opacity:0"), (pc(t0, cyc) if k else 0.001, "opacity:0"), (pc(t0 + .12, cyc), "opacity:1"), (pc(t1 - .05, cyc), "opacity:1"), (pc(t1 + .08, cyc), "opacity:0"), (100, "opacity:0")]))
            css.append(f".f{bi}_{k}{{opacity:{1 if k==0 else 0};animation:f{bi}_{k} {cyc:.2f}s linear infinite}}")
            px += w + 8
        body.append(T(bx, y + 84, desc, "c", 14, TXT2))
    body.append(f'<rect x="{bx}" y="398" width="660" height="50" rx="12" fill="none" stroke="{HAIR}" stroke-dasharray="4 4"/>')
    body.append(T(bx + 16, 428, "TEXT VIEWER", "m", 11.5, ACC, extra='letter-spacing="2.5"') + T(bx + 160, 428, "↑ ↓ page    ·    MENU info    ·    BACK close", "c", 14, TXT))
    write_svg("controls.svg", W, H, "".join(body), "".join(css),
              "Every action is reachable with arrows and OK",
              "A TV remote with a D-pad, OK, BACK and an optional MENU key, next to the on-screen action bars for the browser, image viewer and video player, with focus stepping across each button.")


# =============================================================================
# formats.svg
# =============================================================================
def chips_flow(items, x, y, maxx, delay0, css_idx):
    out, cx, cy = [], x, y
    for k, (label, kind) in enumerate(items):
        w = 30 + len(label) * 7.3
        if cx + w > maxx:
            cx, cy = x, cy + 36
        if kind == "ok":
            sh = f'<rect x="{cx:.1f}" y="{cy}" width="{w:.1f}" height="28" rx="14" fill="{ACC}" fill-opacity=".1" stroke="{ACC}" stroke-opacity=".7"/><circle cx="{cx+14:.1f}" cy="{cy+14}" r="3" fill="{ACC}"/>'
        elif kind == "part":
            sh = f'<rect x="{cx:.1f}" y="{cy}" width="{w:.1f}" height="28" rx="14" fill="none" stroke="{ACC}" stroke-opacity=".6" stroke-dasharray="3 3"/><circle cx="{cx+14:.1f}" cy="{cy+14}" r="3" fill="none" stroke="{ACC}"/>'
        else:
            sh = (f'<rect x="{cx:.1f}" y="{cy}" width="{w:.1f}" height="28" rx="14" fill="none" stroke="{DANGER}" stroke-opacity=".7" stroke-dasharray="3 3"/>'
                  f'<path d="M{cx+10:.1f},{cy+10} l8,8 M{cx+18:.1f},{cy+10} l-8,8" stroke="{DANGER}" stroke-width="1.6"/>')
        out.append(f'<g class="chip" style="animation-delay:{delay0+k*.035:.3f}s">{sh}{T(cx+26,cy+18.5,label,"m",12,TXT if kind!="no" else TXT2)}</g>')
        cx += w + 8
    return "".join(out), cy + 28


def build_formats():
    W = 1000
    body, y = [], 100
    body.append(T(40, 46, "What it opens", "cb", 26, TXT))
    body.append(T(40, 70, "Measured on the TCL C06. Anything the TV cannot decode is named as such, never a silent failure.", "c", 14.5, TXT2))
    lg = [("Supported", "ok", 40), ("Partial", "part", 168), ("Not on this TV", "no", 268)]
    for lab, kind, lx in lg:
        c = {"ok": ACC, "part": ACC, "no": DANGER}[kind]
        if kind == "ok":
            body.append(f'<circle cx="{lx+900-130}" cy="{54+0}" r="0"/>')
    # legend, top right
    lx = 640
    for lab, kind in [("supported", "ok"), ("partial", "part"), ("not on this TV", "no")]:
        if kind == "ok":
            body.append(f'<circle cx="{lx}" cy="58" r="4" fill="{ACC}"/>')
        elif kind == "part":
            body.append(f'<circle cx="{lx}" cy="58" r="4" fill="none" stroke="{ACC}"/>')
        else:
            body.append(f'<path d="M{lx-4},54 l8,8 M{lx+4},54 l-8,8" stroke="{DANGER}" stroke-width="1.6"/>')
        body.append(T(lx + 12, 62, lab, "c", 13, TXT2))
        lx += 52 + len(lab) * 6
    sections = [
        ("IMAGES", "preview + full-screen viewer", [("JPEG", "ok"), ("PNG", "ok"), ("GIF", "ok"), ("WebP", "ok"), ("BMP", "ok"), ("TIFF", "ok"), ("ICO", "ok"), ("TGA", "ok"), ("PNM", "ok"),
                                                      ("HEIC", "ok"), ("AVIF", "ok"), ("RAW · CR2 NEF ARW DNG ORF RW2", "ok"), ("JPEG XL", "no"), ("JPEG 2000", "no"), ("SVG", "no")]),
        ("VIDEO FRAMES", "thumbnails in grid and list", [("MP4", "ok"), ("M4V", "ok"), ("MOV", "ok"), ("MKV", "ok"), ("WebM", "ok"), ("TS", "ok"), ("FLV", "ok"), ("MPG", "ok"), ("MXF", "ok"),
                                                         ("AV1 video: glyph only", "part"), ("AVI: glyph only", "part")]),
        ("PLAYBACK", "Media3 on the TV's hardware decoders", [("H.264 8-bit, to 40 Mbps 1080p60", "ok"), ("HEVC Main10", "ok"), ("VP9", "ok"), ("AV1", "ok"), ("MPEG-2 / TS", "ok"), ("MPEG-4 ASP / AVI", "ok"),
                                                              ("AAC", "ok"), ("AC-3", "ok"), ("DTS: video plays, audio silent", "part"),
                                                              ("H.264 10-bit", "no"), ("H.264 4:2:2", "no"), ("4K / above 1080p", "no"), ("WMV / RealMedia", "no")]),
        ("TEXT", "paged preview", [(".txt", "ok"), (".md", "ok"), (".json", "ok"), (".log", "ok"), (".csv", "ok"), (".srt", "ok"), ("source code", "ok"), ("UTF-8 / UTF-16", "ok"), ("binary: refused with a reason", "part")]),
    ]
    k = 0
    for name, sub, items in sections:
        body.append(f'<rect x="40" y="{y}" width="3" height="16" fill="{ACC}"/>')
        body.append(T(54, y + 13, name, "m", 11.5, ACC, extra='letter-spacing="2.5"') + T(54 + len(name) * 9.6 + 16, y + 13, sub, "c", 13.5, TXT2))
        svg, y = chips_flow(items, 40, y + 28, 960, 0.15 + k * .05, k)
        body.append(svg)
        y += 26
        k += 3
    # conversion flow
    body.append(f'<line x1="40" y1="{y-6}" x2="960" y2="{y-6}" stroke="{HAIR}"/>')
    body.append(T(40, y + 24, "Cannot play it? Convert once on any machine with ffmpeg.", "cb", 17, TXT))
    fy = y + 44
    body.append(f'<rect x="40" y="{fy}" width="250" height="64" rx="12" fill="none" stroke="{DANGER}" stroke-opacity=".7" stroke-dasharray="4 4"/>'
                + T(56, fy + 27, "10-bit · 4:2:2 · 4K · DTS", "cb", 15, TXT) + T(56, fy + 47, "what the panel rejects", "c", 13, TXT2))
    body.append(f'<rect x="350" y="{fy}" width="300" height="64" rx="12" fill="{SURF}" stroke="{ACC}"/>'
                + T(366, fy + 27, "tools/convert-for-tv.sh movie.mkv", "m", 12.5, ACC) + T(366, fy + 47, "→ movie.tv.mp4, original frame rate kept", "c", 13, TXT2))
    body.append(f'<rect x="710" y="{fy}" width="250" height="64" rx="12" fill="{ACC}" fill-opacity=".1" stroke="{ACC}"/>'
                + T(726, fy + 27, "H.264 High · 8-bit 4:2:0", "cb", 15, TXT) + T(726, fy + 47, "≤ 1080p · AAC stereo · MP4", "c", 13, TXT2))
    for ax in (298, 658):
        body.append(f'<path d="M{ax},{fy+32} h44" stroke="{HAIR}" stroke-width="2"/><path d="M{ax+38},{fy+26} l8,6 l-8,6" stroke="{HAIR}" stroke-width="2" fill="none"/>')
        body.append(f'<circle class="flow" style="animation-delay:{(ax%7)*.1:.1f}s" cx="{ax}" cy="{fy+32}" r="3.5" fill="{ACC}"/>')
    H = fy + 64 + 30
    css = (kf("pop", [(0, "opacity:0;transform:translateY(8px)"), (100, "opacity:1;transform:none")]) +
           kf("flow", [(0, "opacity:0;transform:translateX(0)"), (15, "opacity:1"), (80, "opacity:1;transform:translateX(40px)"), (100, "opacity:0;transform:translateX(44px)")]) +
           ".chip{animation:pop .5s cubic-bezier(.2,.7,.2,1) both}.flow{opacity:0;animation:flow 1.6s linear infinite}")
    write_svg("formats.svg", W, H, "".join(body), css,
              "Formats Vaultline opens",
              "Chips grouped by images, video frames, playback and text, marked supported, partial or not supported on this TV, with the convert-for-tv.sh pipeline for streams the TV rejects.")


# =============================================================================
# roadmap.svg
# =============================================================================
def build_roadmap():
    W, H = 1000, 420
    phases = [("P0", "Recon", "done"), ("P1", "Foundations", "done"), ("P2", "Browse", "part"), ("P3", "Images", "part"),
              ("P4", "Video", "part"), ("P5", "Raw USB", "none"), ("P6", "File ops", "none"), ("P7", "Polish", "part")]
    xs = [76 + i * 121 for i in range(8)]
    ly = 104
    body = [f'<line x1="{xs[0]}" y1="{ly}" x2="{xs[-1]}" y2="{ly}" stroke="{HAIR}" stroke-width="3"/>']
    body.append(f'<line class="draw" x1="{xs[0]}" y1="{ly}" x2="{xs[1]}" y2="{ly}" stroke="{ACC}" stroke-width="3"/>')
    body.append(f'<line class="draw2" x1="{xs[1]}" y1="{ly}" x2="{xs[4]}" y2="{ly}" stroke="{ACC}" stroke-width="3" stroke-dasharray="6 6" opacity=".55"/>')
    lab = {"done": "Done", "part": "Partial", "none": "Not started"}
    for i, ((p, n, st), x) in enumerate(zip(phases, xs)):
        d = f"animation-delay:{.2+i*.12:.2f}s"
        g = f'<g class="node" style="{d}">'
        if st == "done":
            g += f'<circle cx="{x}" cy="{ly}" r="17" fill="{ACC}"/><path d="M{x-7},{ly} l5,5 l9,-10" stroke="{BG}" stroke-width="3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>'
        elif st == "part":
            g += (f'<circle cx="{x}" cy="{ly}" r="17" fill="{BG}" stroke="{ACC}" stroke-width="2.5"/>'
                  f'<circle cx="{x}" cy="{ly}" r="7" fill="none" stroke="{ACC}" stroke-width="14" stroke-dasharray="22 44" transform="rotate(-90 {x} {ly})" clip-path="none"/>'
                  f'<circle cx="{x}" cy="{ly}" r="14" fill="none" stroke="{BG}" stroke-width="3"/>')
        else:
            g += f'<circle cx="{x}" cy="{ly}" r="17" fill="{BG}" stroke="{MUTED}" stroke-width="2" stroke-dasharray="3 4"/>'
        g += T(x, ly + 44, p, "m", 12, ACC if st != "none" else TXT2, "middle", 'letter-spacing="1.5"')
        g += T(x, ly + 66, n, "cb", 16, TXT, "middle")
        g += T(x, ly + 85, lab[st], "c", 13, TXT2, "middle")
        g += "</g>"
        body.append(g)
    body.insert(0, T(40, 46, "Roadmap, with no optimism applied", "cb", 26, TXT) + T(40, 70, "Straight from STATUS.md. Partial means usable today, with gaps listed in the repo.", "c", 14.5, TXT2))
    # next up
    ny = 238
    body.append(T(40, ny, "NEXT UP", "m", 11.5, ACC, extra='letter-spacing="2.5"'))
    nxt = [("1", "Listing under 200 ms", "10k entries end-to-end is 252–340 ms today; the native part is 128 ms."),
           ("2", "Search UI", "The native search exists. Next is the UI, then an index crate."),
           ("3", "Tier-2 USB", "exFAT first. This TV's kernel cannot mount it and NTFS is read-only."),
           ("4", "File operations", "Copy, move, delete with progress, cancel and resume.")]
    for i, (n, h, t) in enumerate(nxt):
        x = 40 + i * 232
        lines = textwrap.wrap(t, 27)
        body.append(f'<g class="node" style="animation-delay:{1.2+i*.12:.2f}s"><rect x="{x}" y="{ny+16}" width="220" height="138" rx="12" fill="{SURF}" stroke="{HAIR}"/>'
                    f'{T(x+16,ny+46,n,"m",20,ACC)}{T(x+44,ny+46,h,"cb",16,TXT)}'
                    + "".join(T(x + 16, ny + 76 + j * 18, ln, "c", 13.5, TXT2) for j, ln in enumerate(lines)) + "</g>")
    css = (kf("nd", [(0, "opacity:0;transform:translateY(10px)"), (100, "opacity:1;transform:none")]) +
           kf("dr", [(0, "transform:scaleX(0)"), (100, "transform:scaleX(1)")]) +
           ".node{animation:nd .6s cubic-bezier(.2,.7,.2,1) both}"
           ".draw,.draw2{transform-box:fill-box;transform-origin:left center;animation:dr .9s .1s ease-out both}.draw2{animation-delay:.5s;animation-duration:1.2s}")
    write_svg("roadmap.svg", W, H, "".join(body), css,
              "Vaultline roadmap",
              "Phases P0 to P7. Recon and Foundations are done. Browse, Images, Video and Polish are partial. Raw USB and File operations are not started. Next up: listing under 200 ms, search UI, Tier 2 USB, file operations.")


# =============================================================================
# divider.svg, footer.svg, logo.svg
# =============================================================================
def build_divider():
    body = (f'<defs><linearGradient id="g" x1="0" x2="1"><stop offset="0" stop-color="{ACC}" stop-opacity="0"/><stop offset=".5" stop-color="{ACC}"/><stop offset="1" stop-color="{ACC}" stop-opacity="0"/></linearGradient></defs>'
            f'<rect x="0" y="7" width="1000" height="2" rx="1" fill="{HAIR}"/>'
            f'<rect class="sweep" x="-220" y="6" width="220" height="4" rx="2" fill="url(#g)"/>')
    css = kf("sw", [(0, "transform:translateX(0)"), (100, "transform:translateX(1220px)")]) + ".sweep{animation:sw 4.5s cubic-bezier(.4,0,.2,1) infinite}"
    write_svg("divider.svg", 1000, 16, body, css, "", "", bg=False)


def build_footer():
    body = (f'<rect width="1000" height="96" rx="18" fill="{BG}"/>'
            f'<g class="pulse">{logo_mark(40,24,.46)}</g>'
            + T(104, 50, "Vaultline", "cb", 24, TXT) + T(104, 72, "Browse, preview and play from the couch. Apache-2.0.", "c", 14.5, TXT2)
            + T(960, 50, "Rust core", "m", 12, ACC, "end", 'letter-spacing="1.5"') + T(960, 72, "Kotlin shell · built for 1 GB RAM", "c", 14.5, TXT2, "end"))
    css = kf("pl", [(0, "opacity:.7"), (50, "opacity:1"), (100, "opacity:.7")]) + ".pulse{animation:pl 3.6s ease-in-out infinite}"
    write_svg("footer.svg", 1000, 96, body, css, "Vaultline footer", "Vaultline: browse, preview and play from the couch. Apache-2.0.")


def build_logo():
    s = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 108 108" width="256" height="256" role="img" aria-label="Vaultline logo">'
         f'<rect width="108" height="108" rx="22" fill="{BG}"/><path fill="{ACC}" d="M22,30h26l7,10h31v40h-64z"/>'
         f'<path fill="{BG}" d="M29,47h50v26h-50z"/><path fill="{ACC}" d="M38,53h32v4h-32z M38,61h22v4h-22z"/></svg>')
    (OUT / "logo.svg").write_text(s)
    print("  logo.svg")


# =============================================================================
# social preview (static SVG -> PNG is rendered by render_assets step)
# =============================================================================
def build_social():
    uid = "s"
    tv, _, _, _ = tv_screen(uid)
    body = (
        f"<defs>{dots_pattern()}<radialGradient id=\"gl\"><stop offset=\"0\" stop-color=\"{ACC}\" stop-opacity=\".26\"/><stop offset=\"1\" stop-color=\"{ACC}\" stop-opacity=\"0\"/></radialGradient></defs>"
        f'<rect width="1280" height="640" fill="{BG}"/><rect width="1280" height="640" fill="url(#dots)"/>'
        f'<ellipse cx="930" cy="320" rx="420" ry="300" fill="url(#gl)"/>'
        f'{logo_mark(80,92,.7)}'
        f'{T(80,234,"ANDROID TV  ·  FILE MANAGER","m",16,ACC,extra="letter-spacing=\"4\"")}'
        f'{T(72,336,"Vaultline","cb",118,TXT,extra="letter-spacing=\"-2\"")}'
        f'{T(80,396,"A fast, D-pad-first file manager","c",34,TXT2)}{T(80,440,"with a Rust core. Built for a 1 GB TV.","c",34,TXT2)}'
        f'<g transform="translate(80,500)">'
        + "".join(f'<rect x="{x}" y="0" width="{w}" height="40" rx="20" fill="{SURF}" stroke="{HAIR}"/><circle cx="{x+20}" cy="20" r="4" fill="{ACC}"/>{T(x+34,25,s,"m",15,TXT)}'
                  for x, w, s in [(0, 168, "RUST CORE"), (180, 232, "KOTLIN + COMPOSE"), (424, 140, "1 GB RAM")])
        + "</g>"
        f'<g transform="translate(700,150) scale(1.2)">{tv}<path d="M190,243h52l8,22h-68z" fill="{RAISED}" stroke="{HAIR}"/><rect x="150" y="265" width="132" height="6" rx="3" fill="{RAISED}" stroke="{HAIR}"/></g>'
    )
    write_svg("social-preview.svg", 1280, 640, body, "", "Vaultline", "Social preview card", bg=False)


if __name__ == "__main__":
    print("writing SVGs to", OUT)
    build_hero(); build_tagline(); build_features(); build_perf(); build_avif(); build_arch()
    build_controls(); build_formats(); build_roadmap(); build_divider(); build_footer(); build_logo(); build_social()
