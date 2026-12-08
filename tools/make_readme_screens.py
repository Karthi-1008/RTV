#!/usr/bin/env python3
"""Frame the real TV screenshots and build the walkthrough GIF.

Run from anywhere:  python3 tools/make_readme_screens.py
Needs: pip install pillow
Reads recon/shots/*.png (1280x720 captures from the TCL C06).
Writes docs/assets/screens/*.png and docs/assets/walkthrough.gif.

Only screenshots with no personal photos, no third-party film frames and no
account details are listed here. Keep it that way when adding more.
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
SHOTS = ROOT / "recon/shots"
OUT = ROOT / "docs/assets/screens"
OUT.mkdir(parents=True, exist_ok=True)
FONT = ROOT / "android/app/src/main/res/font"
BG, SURF, RAISED, HAIR = (12, 13, 15), (20, 22, 25), (27, 30, 35), (39, 43, 49)
TXT, TXT2, ACC = (237, 234, 228), (157, 163, 170), (224, 164, 88)

def font(name, size):
    return ImageFont.truetype(str(FONT / name), size)

def bezel(shot, scale=0.75, pad=14, margin=4):
    """Screen in a TV bezel with a stand, transparent background."""
    sw, sh = int(1280 * scale), int(720 * scale)
    W, H = sw + 2 * pad + 2 * margin, sh + 2 * pad + 34 + 2 * margin
    S = 2
    tv = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    d = ImageDraw.Draw(tv)
    x0, y0 = margin * S, margin * S
    x1, y1 = (margin + sw + 2 * pad) * S, (margin + sh + 2 * pad) * S
    d = ImageDraw.Draw(tv)
    d.rounded_rectangle((x0, y0, x1, y1), 20 * S, fill=RAISED, outline=HAIR, width=2 * S)
    # stand
    cx = (x0 + x1) // 2
    d.polygon([(cx - 36 * S, y1), (cx + 36 * S, y1), (cx + 46 * S, y1 + 22 * S), (cx - 46 * S, y1 + 22 * S)], fill=RAISED, outline=HAIR)
    d.rounded_rectangle((cx - 80 * S, y1 + 20 * S, cx + 80 * S, y1 + 28 * S), 4 * S, fill=RAISED, outline=HAIR, width=S)
    d.ellipse((cx - 3 * S, y1 - 9 * S, cx + 3 * S, y1 - 3 * S), fill=ACC)
    tv = tv.resize((W, H), Image.LANCZOS)
    img = Image.open(SHOTS / f"{shot}.png").convert("RGB").resize((sw, sh), Image.LANCZOS)
    mask = Image.new("L", (sw, sh), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, sw - 1, sh - 1), 8, fill=255)
    tv.paste(img, (margin + pad, margin + pad), mask)
    return tv

GALLERY = [
    ("browse", "v2_browse"),
    ("media-grid", "v17_media_folder"),
    ("list-actions", "v3_list"),
    ("image-viewer", "v9_20mp_info"),
    ("text-viewer", "v15_text_info"),
    ("honest-error", "v10_tenbit"),
]

STEPS = [
    ("v2_browse", "Browse real storage", "Internal storage and USB volumes, at their real paths", ["L", "U", "R", "D"]),
    ("v2_actions", "Actions, one press away", "Sort, order, layout, rescan and storage", ["MENU"]),
    ("v3_list", "Grid or dense list", "Tamil, Arabic and emoji names stay readable", ["R", "OK"]),
    ("v17_media_folder", "Typed glyphs at a glance", "Video, image, text and folder, before a preview lands", ["D", "R"]),
    ("v3_10k", "10,000 files in one folder", "The native listing takes 128 ms", ["D"]),
    ("v9_20mp_info", "Full-screen image viewer", "DETAILS shows decoded size, source and zoom", ["OK", "MENU"]),
    ("v15_text_info", "Paged text preview", "UTF-8 and UTF-16 detection, binary refused with a reason", ["U", "D"]),
    ("v10_tenbit", "Honest errors", "Names the stream this TV cannot decode", ["BACK"]),
]

def key_chip(d, x, y, k, f):
    """Draw a key at (x, y) top-left; returns its width."""
    if k in "LURD" and len(k) == 1:
        d.rounded_rectangle((x, y, x + 34, y + 34), 9, fill=RAISED, outline=ACC, width=2)
        cx, cy = x + 17, y + 17
        pts = {"U": [(cx - 7, cy + 4), (cx + 7, cy + 4), (cx, cy - 8)], "D": [(cx - 7, cy - 4), (cx + 7, cy - 4), (cx, cy + 8)],
               "L": [(cx + 4, cy - 7), (cx + 4, cy + 7), (cx - 8, cy)], "R": [(cx - 4, cy - 7), (cx - 4, cy + 7), (cx + 8, cy)]}[k]
        d.polygon(pts, fill=ACC)
        return 34
    w = int(d.textlength(k, font=f)) + 28
    d.rounded_rectangle((x, y, x + w, y + 34), 17, fill=RAISED, outline=ACC, width=2)
    d.text((x + 14, y + 17), k, font=f, fill=TXT, anchor="lm")
    return w

def walkthrough():
    W, H, sw, sh = 880, 590, 800, 450
    f_title, f_sub = font("plex_cond_semibold.ttf", 28), font("plex_cond_regular.ttf", 17)
    f_key = font("plex_cond_semibold.ttf", 15)
    f_mono = font("plex_mono_regular.ttf", 13)
    frames = []
    for i, (shot, title, sub, keys) in enumerate(STEPS):
        im = Image.new("RGB", (W, H), BG)
        d = ImageDraw.Draw(im)
        d.rectangle((0, 0, 5, 64), fill=ACC)
        d.text((40, 20), title, font=f_title, fill=TXT, anchor="lm")
        d.text((40, 52), sub, font=f_sub, fill=TXT2, anchor="lm")
        # keys, right-aligned
        total = sum((34 if (k in "LURD" and len(k) == 1) else int(d.textlength(k, font=f_key)) + 28) + 8 for k in keys) - 8
        kx = W - 40 - total
        for k in keys:
            kx += key_chip(d, kx, 22, k, f_key) + 8
        scr = Image.open(SHOTS / f"{shot}.png").convert("RGB").resize((sw, sh), Image.LANCZOS)
        d.rounded_rectangle((36, 86, 36 + sw + 8, 86 + sh + 8), 10, fill=RAISED, outline=HAIR, width=2)
        im.paste(scr, (40, 90))
        # progress
        for j in range(len(STEPS)):
            cx = W // 2 - (len(STEPS) - 1) * 14 + j * 28
            d.ellipse((cx - 4, 562, cx + 4, 570), fill=ACC if j == i else HAIR)
        d.text((W - 40, 566), f"{i+1}/{len(STEPS)}  ·  real screenshots, TCL C06", font=f_mono, fill=TXT2, anchor="rm")
        frames.append(im)
    seq, dur = [], []
    for i, fr in enumerate(frames):
        seq.append(fr); dur.append(3000 if i == 0 else 2400)
        nxt = frames[(i + 1) % len(frames)]
        for a in (0.33, 0.66):
            seq.append(Image.blend(fr, nxt, a)); dur.append(70)
    pal = [im.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE) for im in seq]
    pal[0].save(OUT.parent / "walkthrough.gif", save_all=True, append_images=pal[1:], duration=dur, loop=0, optimize=True, disposal=1)
    frames[0].save(OUT.parent / "walkthrough-poster.png", optimize=True)

if __name__ == "__main__":
    for name, shot in GALLERY:
        im = bezel(shot)
        im.save(OUT / f"{name}.png", optimize=True)
        print("  screens/%s.png" % name, (OUT / f"{name}.png").stat().st_size // 1024, "KB")
    walkthrough()
    print("  walkthrough.gif", (OUT.parent / "walkthrough.gif").stat().st_size // 1024, "KB")
