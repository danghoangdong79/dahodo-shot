"""Does Auto-Redact notice that prices are left in the picture, and stay quiet when there are none?
All text is made up. Usage: python tests/notice_bench.py <exe> [folder for the pictures]"""

import concurrent.futures as cf, itertools, os, subprocess, sys, tempfile
from PIL import Image, ImageDraw, ImageFont

sys.stdout.reconfigure(encoding="utf-8")  # sample text is Vietnamese

exe, out = os.path.abspath(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()
PRICES = {
    "quote": ["Hạng mục   SL   Đơn giá   Thành tiền", "Đèn âm trần 9W   20   185.000   3.700.000", "Ray nam châm 1m   12   420.000   5.040.000"],
    "quotation": ["Item   Qty   Unit price   Amount", "Recessed light 9W   20   7.50   150.00", "Dining pendant   2   95.00   190.00"],
    "contract": ["3.1 Giá trị Hợp đồng: 5.120.000.000 VND", "Thanh toán trong 30 ngày kể từ ngày nghiệm thu."],
    "chat": ["Điện thoại 0912 345 678", "Phí vận chuyển 500.000 đ mỗi chuyến"],
    "bill": ["Coffee   $4.50", "Total   $12.75"],
}
QUIET = {
    "log": ["2026-12-28 13:27:49 INFO build 1.2.3 finished in 18.42s", "Uploading build 214 (18.4 MB)", "ssh admin@203.0.113.42 -p 22"],
    "drawing": ["3700      2700", "PHÒNG NGỦ 1      BẾP", "D1 900x2200   BÀN TRÒN Ø800", "+3.700   +7.400"],
    "order": ["Đơn hàng DH-0001", "Điện thoại 0912 345 678", "Đèn âm trần 9W   20   cái", "Ray nam châm 1m   12   thanh"],
    "code": ["let ratio = width * 1.08 + 0.25;", "total: 214 files, 3 errors", "OPENAI_API_KEY=sk-proj-9a8b7c6d5e4f3a2b1c0d9e8f"],
    "schedule": ["Tuần 52: 22/12/2026 - 28/12/2026", "Tiến độ 75%   Còn 12 ngày", "Họp 09.30 - 11.00 phòng 1204"],
}
THEMES = [((13, 17, 23), (201, 209, 217)), ((255, 255, 255), (36, 41, 47))]


def run(case):
    (name, lines, want), font, px, theme = case
    bg, fg = THEMES[theme]
    im = Image.new("RGB", (px * 42, px * 2 * len(lines) + px * 2), bg)
    d, f = ImageDraw.Draw(im), ImageFont.truetype("C:/Windows/Fonts/" + font, px)
    for i, line in enumerate(lines):
        # Three spaces in a row stand for the next column.
        for c, part in enumerate(line.split("   ")):
            d.text((px + (px * 14 + (c - 1) * px * 9 if c else 0), px + i * px * 2), part.strip(), fg, font=f)
    src = f"{out}/{name}-{font}-{px}-{theme}.png"
    im.save(src)
    res = subprocess.run([exe, "--test-redact", src, src + ".out.png"], capture_output=True, text=True, timeout=60, check=True)
    return want, ("Prices left" in res.stdout) == want, os.path.basename(src)


texts = [(n, t, True) for n, t in PRICES.items()] + [(n, t, False) for n, t in QUIET.items()]
cases = itertools.product(texts, ("segoeui.ttf", "arial.ttf", "times.ttf", "consola.ttf"), (13, 18, 28), (0, 1))
with cf.ThreadPoolExecutor(4) as pool:
    results = list(pool.map(run, cases))
for want, ok, name in results:
    if not ok:
        print("missed" if want else "false alarm", name)
for want, label in ((True, "with prices"), (False, "without prices")):
    part = [ok for w, ok, _ in results if w == want]
    print(f"{label}: {sum(part)} of {len(part)} right")
