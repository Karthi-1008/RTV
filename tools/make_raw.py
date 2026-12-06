#!/usr/bin/env python3
"""Builds RAW-container fixtures for the embedded-preview path.

A camera RAW file is a TIFF/ISO-BMFF wrapper around a camera-rendered JPEG.
These fixtures reproduce exactly the property the viewer relies on: a real JPEG
preview somewhere inside a large binary container. They are synthetic (the IFD
blocks are padding, not a vendor sensor layout), so they test the preview
scanner, not a specific camera's metadata.
"""
import io
import sys
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parent.parent / "recon" / "raw"


def jpeg_of(width: int, height: int, quality: int = 88) -> bytes:
    image = Image.new("RGB", (width, height))
    pixels = image.load()
    for y in range(height):
        for x in range(width):
            pixels[x, y] = ((x * 255) // width, (y * 255) // height, (x + y) % 256)
    buffer = io.BytesIO()
    image.save(buffer, format="JPEG", quality=quality)
    return buffer.getvalue()


def write(path: Path, header: int, preview: bytes, tail: int) -> None:
    # Little-endian TIFF signature so the orientation reader has a real IFD0.
    tiff = bytearray(b"II*\x00")
    tiff += (8).to_bytes(4, "little")
    tiff += (1).to_bytes(2, "little")
    tiff += (0x0112).to_bytes(2, "little") + (3).to_bytes(2, "little")
    tiff += (1).to_bytes(4, "little") + (6).to_bytes(2, "little") + b"\x00\x00"
    tiff += (0).to_bytes(4, "little")
    tiff = tiff.ljust(header, b"\x00")
    path.write_bytes(bytes(tiff) + preview + b"\x00" * tail)
    print(f"{path.name}: {path.stat().st_size // 1024} KB (preview {len(preview) // 1024} KB)")


def main() -> int:
    OUT.mkdir(parents=True, exist_ok=True)
    # A 4000x3000 preview is what a full-frame camera writes; it exercises the
    # scaled decode as well as the scanner.
    write(OUT / "camera_preview.cr2", 64 * 1024, jpeg_of(4000, 3000), 2 * 1024 * 1024)
    write(OUT / "camera_preview.nef", 32 * 1024, jpeg_of(1600, 1200), 1024 * 1024)
    # A RAW with no preview at all must fail with a plain message, not a crash.
    (OUT / "no_preview.dng").write_bytes(b"II*\x00" + b"\x00" * (512 * 1024))
    print("no_preview.dng: 512 KB (no embedded JPEG)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
