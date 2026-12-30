"""Measure Auto-Redact on synthetic text. All secrets are made up.

    pip install pillow
    python tests/redact_bench.py target/release/dahodo-shot.exe
"""

import collections
import concurrent.futures as cf
import pathlib
import subprocess
import sys
import tempfile

from PIL import Image, ImageChops, ImageDraw, ImageFont

sys.stdout.reconfigure(encoding="utf-8")  # sample text is Vietnamese

SECRETS = [
    "OPENAI_API_KEY=sk-proj-9a8b7c6d5e4f3a2b1c0d9e8f",
    "DB_PASSWORD=Tr0ub4dor-39x",
    "ssh admin@203.0.113.42 -p 22",
    "mail alice.dev@example.com now",
    "token: ghp_16C7e42F292c6912E7710c838347Ae178B4a",
    "call +84 912 345 678",
    "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
]
# Each line ends with the secret, so a mask that stops halfway counts as missed too.
VN_SECRETS = [
    "Điện thoại 0900 000 000",
    "Điện thoại 0333 000 999",
    "Điện thoại 028 3822 0000",
    "Điện thoại 0900.000.000",
    "Điện thoại 0912 345 678",
    "Điện thoại 0987 654 321",
    "Điện thoại 0905 111 222",
    "Điện thoại 0938000123",
    "Máy chủ 203.0.113.42",
    "Máy chủ 192.168.100.200",
    "Máy chủ 10.0.0.1",
]
HARMLESS = [
    "2026-12-28 13:27:49 INFO build 1.2.3 finished in 18.42s",
    "C:\\Projects\\dahodo\\target\\release\\app-v2.exe",
    "https://example.com/docs/getting-started?page=12",
    "let total = items.iter().map(|x| x.price * 1.08).sum();",
    "Total 1,250,000 VND  12.5%  Q4 2026  Room 1204B",
    "x86_64-pc-windows-msvc rustc 1.93.0 (2026-11-20)",
    "commit message: fix token parser for x2 layout",
    "The secret of good design is restraint",
]
VN_HARMLESS = [
    "Tổng 1.250.000.000",
    "Tổng 120.000.000",
    "Tổng 5.000.000",
    "Tổng 15.000.000",
    "Tổng 3.000.000",
    "Tổng 1.000.000",
    "Tổng 10.000.000",
    "Tổng 12.500.000",
    "Tổng 150.000",
    "Tổng 3,000,000",
    "Số dư +120.000.000 VND",
    "Ngày 02.12.2026 100",
]
FONTS = ["consola.ttf", "courbd.ttf", "segoeui.ttf", "arial.ttf"]
SIZES = [13, 16, 20, 28]
THEMES = [((13, 17, 23), (201, 209, 217)), ((255, 255, 255), (36, 41, 47))]


def run(exe, tmp, font, px, theme, lines, to_the_end):
    bg, fg = THEMES[theme]
    step = px * 1.9
    img = Image.new("RGB", (px * 48, int(step * len(lines)) + 20), bg)
    draw = ImageDraw.Draw(img)
    face = ImageFont.truetype(f"C:/Windows/Fonts/{font}", px)
    for i, text in enumerate(lines):
        draw.text((12, 12 + i * step), text, fg, font=face)
    name = f"{font}_{px}_{theme}_{len(lines)}_{lines[0][:4]}"
    src, out = tmp / f"{name}.png", tmp / f"{name}_out.png"
    img.save(src)
    subprocess.run([exe, "--test-redact", src, out], check=True, capture_output=True)
    diff = ImageChops.difference(img, Image.open(out).convert("RGB"))
    for i, text in enumerate(lines):
        top = int(12 + i * step)
        box = diff.crop((0, top, img.width, top + px)).getbbox()
        touched = box is not None
        if touched and to_the_end:
            start = 12 + face.getlength(text[: text.index(next(c for c in text if c.isdigit()))])
            touched = box[0] <= start + px * 0.35 and box[2] >= 12 + face.getlength(text) - px * 0.35
        yield text, f"{font} {px}px", touched


def main():
    exe = str(pathlib.Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory() as d, cf.ThreadPoolExecutor(6) as pool:
        groups = (
            ("missed", SECRETS, True, False),
            ("missed, Vietnamese", VN_SECRETS, True, True),
            ("masked by mistake", HARMLESS, False, False),
            ("masked by mistake, Vietnamese", VN_HARMLESS, False, False),
        )
        for title, lines, wanted, to_the_end in groups:
            jobs = [
                pool.submit(lambda *a: list(run(*a)), exe, pathlib.Path(d), f, px, t, lines, to_the_end)
                for f in FONTS for px in SIZES for t in range(2)
            ]
            results = [r for j in jobs for r in j.result()]
            bad = collections.defaultdict(list)
            for text, where, touched in results:
                if touched != wanted:
                    bad[text].append(where)
            print(f"{title}: {sum(map(len, bad.values()))} of {len(results)}")
            for text, where in bad.items():
                print(f"  {text}\n    {', '.join(sorted(set(where)))}")


if __name__ == "__main__":
    main()
