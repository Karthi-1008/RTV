"""Generates the image fixtures the decoders are tested against.

Run from the project root: python tools/make_images.py recon/media
"""
import sys
from pathlib import Path

from PIL import Image, ImageDraw

out = Path(sys.argv[1] if len(sys.argv) > 1 else "recon/media")
out.mkdir(parents=True, exist_ok=True)


def chart(width: int, height: int) -> Image.Image:
    image = Image.new("RGB", (width, height), (18, 20, 24))
    draw = ImageDraw.Draw(image)
    for i in range(8):
        x = width * i // 8
        draw.rectangle(
            [(x, 0), (width * (i + 1) // 8, height)],
            fill=((i * 37) % 255, (i * 71) % 255, (i * 113) % 255),
        )
    draw.rectangle([width // 8, height // 3, width * 7 // 8, height * 2 // 3], outline=(255, 255, 255), width=max(2, width // 200))
    return image


base = chart(1920, 1080)
base.save(out / "pil_base.jpg", quality=90)
base.save(out / "pil_progressive.jpg", quality=90, progressive=True)

# iPhone-style 4:2:0 progressive at phone resolution.
chart(3024, 4032).save(out / "pil_phone_12mp.jpg", quality=92, progressive=True)
base.convert("CMYK").save(out / "pil_cmyk.jpg", quality=90)

# 16-bit per channel TIFF and a plain RGB TIFF. ffmpeg's TIFF was rejected by
# the tiff crate, so this checks whether that was the file or the decoder.
rgb16 = Image.new("RGB", (1280, 720))
rgb16.putdata([
    (i % 256, (i // 3) % 256, (i * 7) % 256) for i in range(1280 * 720)
])
rgb16.save(out / "pil_16bit.tiff")
base.save(out / "pil_rgb.tiff", compression="tiff_lzw")

# Above the 24 MP whole-decode ceiling: must produce the typed limit message.
chart(7000, 5000).save(out / "pil_35mp.png")

# Animated WebP (three frames) and animated GIF.
frames = [chart(640, 360) for _ in range(3)]
frames[0].save(out / "pil_anim.webp", save_all=True, append_images=frames[1:], duration=300, loop=0)
frames[0].save(out / "pil_anim.gif", save_all=True, append_images=frames[1:], duration=300, loop=0)

# 8-bit palette PNG with transparency.
rgba = Image.new("RGBA", (800, 600), (0, 0, 0, 0))
ImageDraw.Draw(rgba).ellipse([100, 100, 700, 500], fill=(224, 164, 88, 255))
rgba.save(out / "pil_alpha.png")

print("images written to", out)
