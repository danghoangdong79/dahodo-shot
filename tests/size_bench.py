"""Do sizes and product codes in a BOQ survive Auto-Redact? All values are made up.
Usage: python tests/size_bench.py <exe>"""
import collections, concurrent.futures as cf, itertools, os, subprocess, sys, tempfile
from PIL import Image, ImageChops, ImageDraw, ImageFont

sys.stdout.reconfigure(encoding="utf-8")  # sample text is Vietnamese

exe, out = os.path.abspath(sys.argv[1]), tempfile.mkdtemp()
LINES = [
    "L3100*W600*H850mm", "L2950xW150xH2700mm", "KT: L1850xD450xH900mm", "Kích thước: 2400x600x2700mm",
    "W2400xD600xH2700", "D3100xR450xC2650mm", "DxRxC: 1200x550x850mm", "(L)3100x(W)600x(H)850mm",
    "KT tổng thể: L4250 x W620 x H2780mm", "3.100x450x2.650mm", "L=3100mm, W=600mm, H=850mm", "2400W x 600D x 2700H mm",
    "Khung thép hộp 30x60x1.4mm sơn tĩnh điện", "Ø600xH750mm, chân inox Ø50x1.2mm", "Gỗ MDF chống ẩm dày 18mm, cao 2700mm",
    "L1200*D550*H850/900mm", "KT:2x(L1450xW450xH2100)mm", "Kính 8mm, 1450x2100x8mm", "Mã: MFC-AC-4041-ST9-18mm", "Hoàn thiện: MT-09, MT-06, WD-12A",
]
FONTS = ("calibri.ttf", "segoeui.ttf", "arial.ttf", "times.ttf")


def run(case):
    font, px, dark = case
    bg, fg = ((24, 26, 30), (230, 230, 230)) if dark else ((255, 255, 255), (20, 20, 20))
    f = ImageFont.truetype("C:/Windows/Fonts/" + font, px)
    im = Image.new("RGB", (px * 28, px * 2 * len(LINES) + px), bg)
    d, boxes = ImageDraw.Draw(im), []
    for i, text in enumerate(LINES):
        d.text((px, px // 2 + i * px * 2), text, fg, font=f)
        boxes.append(d.textbbox((px, px // 2 + i * px * 2), text, font=f))
    src = f"{out}/{font}-{px}-{dark}.png"
    im.save(src)
    subprocess.run([exe, "--test-redact", src, src + ".out.png"], capture_output=True, timeout=60, check=True)
    res = Image.open(src + ".out.png").convert("RGB")
    return [(text, case) for text, b in zip(LINES, boxes) if ImageChops.difference(im.crop(b), res.crop(b)).getbbox()]


cases = list(itertools.product(FONTS, (13, 16, 18, 20, 24, 28), (0, 1)))
with cf.ThreadPoolExecutor(4) as pool:
    bad = [hit for part in pool.map(run, cases) for hit in part]
for text, n in collections.Counter(t for t, _ in bad).most_common():
    print(f"{n:3} of {len(cases)}  {text}")
print(f"masked by mistake: {len(bad)} of {len(cases) * len(LINES)}")
