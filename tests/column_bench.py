"""Measures the click-to-mask-a-column feature on drawn BOQ and bill tables. All data is made up.

Usage: python tests/column_bench.py <dahodo-shot.exe> [folder for the pictures]
Prints how many figures in the chosen column stayed visible and how many other cells were touched.
"""

import itertools
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

from PIL import Image, ImageDraw, ImageFont

sys.stdout.reconfigure(encoding="utf-8")  # sample text is Vietnamese

EXE = os.path.abspath(sys.argv[1])
OUT = sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()
os.makedirs(OUT, exist_ok=True)
FONTS = {"segoe": ("segoeui.ttf", "segoeuib.ttf"), "calibri": ("calibri.ttf", "calibrib.ttf"),
         "arial": ("arial.ttf", "arialbd.ttf"), "times": ("times.ttf", "timesbd.ttf")}
ROWS = [("1", "Đèn âm trần 9W", "cái", "20", 185000, 3700000), ("2", "Ray nam châm 1m", "thanh", "12", 420000, 5040000),
        ("3", "Đèn thả bàn ăn", "bộ", "2", 3250000, 6500000), ("4", "Tủ bếp gỗ MDF", "md", "8,5", 4800000, 40800000),
        ("5", "Sàn gỗ kỹ thuật", "m2", "126", 1150000, 144900000), ("6", "Vận chuyển", "gói", "1", 0, 800000)]
TOTALS = [("Tổng cộng", 201740000), ("VAT 8%", 16139200), ("Tổng thanh toán", 217879200)]
HEAD = ("STT", "Hạng mục", "ĐVT", "KL", "Đơn giá", "Thành tiền")
WIDTH = (3, 11, 4.5, 4, 8, 9)
MONEY = {"dot": lambda v: f"{v:,}".replace(",", "."), "comma": lambda v: f"{v:,}", "space": lambda v: f"{v:,}".replace(",", " "),
         "dong": lambda v: f"{v:,}".replace(",", ".") + " đ"}
THEMES = {"grid": ("white", (30, 30, 30), (190, 190, 190)), "plain": ("white", (20, 20, 20), None), "dark": ((24, 26, 30), (235, 235, 235), (60, 64, 72))}


def draw(font, px, money, theme, align):
    """Returns the picture and every cell as (row, column, text, ink box)."""
    bg, ink, line = THEMES[theme]
    reg, bold = (ImageFont.truetype("C:/Windows/Fonts/" + f, px) for f in FONTS[font])
    x = [px]
    for w in WIDTH:
        x.append(int(x[-1] + w * px))
    row_h = int(px * 1.9)
    fmt = lambda v: MONEY[money](v) if v else "-"
    grid = [HEAD] + [r[:4] + (fmt(r[4]), fmt(r[5])) for r in ROWS] + [("", t, "", "", "", fmt(v)) for t, v in TOTALS]
    top = px * 4
    img = Image.new("RGB", (x[-1] + px, top + row_h * len(grid) + px), bg)
    d = ImageDraw.Draw(img)
    d.text((px, px), "BOQ mẫu số 01, ngày 28/12/2026", font=bold, fill=ink)
    cells = []
    for r, row in enumerate(grid):
        y = top + r * row_h
        f = bold if r == 0 or r > len(ROWS) else reg
        for c, text in enumerate(row):
            if line:
                d.rectangle((x[c], y, x[c + 1], y + row_h), outline=line)
            if not text:
                continue
            w = d.textlength(text, font=f)
            how = "l" if c in (1, 2) else "c" if r == 0 else align
            tx = {"l": x[c] + px * 0.4, "r": x[c + 1] - px * 0.4 - w, "c": (x[c] + x[c + 1] - w) / 2}[how]
            d.text((tx, y + px * 0.3), text, font=f, fill=ink)
            cells.append((r, c, text, d.textbbox((tx, y + px * 0.3), text, font=f)))
    return img, cells


def run(case):
    (font, px, money, theme, align), (col, row) = case
    name = "-".join(map(str, (font, px, money, theme, align, col, row)))
    img, cells = draw(font, px, money, theme, align)
    src, dst = f"{OUT}/{name}.png", f"{OUT}/{name}-out.png"
    img.save(src)
    b = next(b for r, c, _, b in cells if (r, c) == (row, col))
    res = subprocess.run([EXE, "--test-redact", src, dst, str(int((b[0] + b[2]) / 2)), str(int((b[1] + b[3]) / 2))],
                         capture_output=True, text=True, timeout=60)
    if res.returncode:
        return name, [("crash", res.stderr[:80])], [], 0
    a, z = img.load(), Image.open(dst).convert("RGB").load()
    leaks, extra, total = [], [], 0
    for r, c, text, (x0, y0, x1, y1) in cells:
        pts = [(x, y) for x in range(int(x0), int(x1)) for y in range(int(y0), int(y1))]
        same = sum(a[p] == z[p] for p in pts) / len(pts)
        if c == col and r > 0 and text != "-":
            total += 1
            # A hidden figure keeps none of its shape; allow a sliver of padding.
            if same > 0.35:
                leaks.append((r, text, round(same, 2)))
        elif same < 0.97 and text != "-":
            extra.append((r, c, text, round(same, 2)))
    return name, leaks, extra, total


looks = list(itertools.product(("segoe", "calibri", "arial", "times"), (13, 18, 30), ("dot", "space"), ("grid",), ("r",)))
looks += list(itertools.product(("segoe", "arial"), (14, 24), ("comma", "dong"), ("plain", "dark"), ("r",)))
looks += list(itertools.product(("calibri",), (15, 26), ("dot",), THEMES, ("c", "l")))
clicks = [(4, 0), (4, 3), (5, 1), (5, 7)]
cases = [(look, clicks[k]) for i, look in enumerate(looks) for k in ((i % 2) * 2, (i % 2) * 2 + 1, (i % 2) * 2 - 2)]
with ThreadPoolExecutor(6) as pool:
    results = list(pool.map(run, cases))
figures = sum(r[3] for r in results)
leaked = sum(len(r[1]) for r in results)
touched = sum(len(r[2]) for r in results)
for name, leaks, extra, _ in results:
    if leaks or extra:
        print(name, "VISIBLE" if leaks else "", leaks[:3], "TOUCHED" if extra else "", extra[:3])
print(f"clicks {len(results)}  figures {figures}  still visible {leaked}  other cells touched {touched}")
sys.exit(1 if leaked else 0)
