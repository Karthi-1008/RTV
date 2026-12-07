"""Measures the preview area of the browser grid in a TV screenshot.

Screenshots cannot be eyeballed in every session, so the check is numeric: a
cell whose preview decoded has real pixel variance, a placeholder glyph on a
flat surface does not. Run from the project root:

    py -3 tools/check_grid_pixels.py /tmp/grid.png
"""
import sys

from PIL import Image, ImageStat

path = sys.argv[1] if len(sys.argv) > 1 else "/tmp/grid.png"
image = Image.open(path).convert("RGB")
width, height = image.size

# Geometry mirrors BrowserScreen: 48 dp gutter, 236 dp rail, 1 dp divider,
# 20 dp gap, 4 columns of ~224 px, cells 202 px tall with a 108 px preview.
left = 305
top = 110
cell_w = 224
cell_h = 202
preview_h = 108
columns = max(1, (width - left - 48) // cell_w)

print(f"image {width}x{height} columns={columns}")
for row in range(2):
    for column in range(columns):
        x0 = left + column * cell_w + 6
        y0 = top + row * (cell_h + 10) + 6
        x1 = x0 + cell_w - 18
        y1 = y0 + preview_h - 12
        if x1 >= width or y1 >= height:
            continue
        box = image.crop((x0, y0, x1, y1))
        stat = ImageStat.Stat(box)
        stddev = sum(stat.stddev) / 3.0
        mean = sum(stat.mean) / 3.0
        print(
            f"cell r{row}c{column} mean={mean:6.1f} stddev={stddev:6.1f} "
            f"{'PREVIEW' if stddev > 12 else 'flat'}"
        )
