"""Click amounts inside contract text (made up), also as a tilted, blurred scan, and measure what
stays readable. Usage: python tests/contract_bench.py <exe> [folder for the pictures]"""
import itertools, os, random, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from PIL import Image, ImageDraw, ImageFilter, ImageFont

sys.stdout.reconfigure(encoding="utf-8")  # sample text is Vietnamese

exe, out = os.path.abspath(sys.argv[1]), sys.argv[2] if len(sys.argv) > 2 else tempfile.mkdtemp()
os.makedirs(out, exist_ok=True)
random.seed(5)
AMOUNTS = [
    ("14.300.000.000", "Mười bốn tỷ, ba trăm triệu đồng"),
    ("5.120.000.000", "Năm tỷ, một trăm hai mươi triệu đồng"),
    ("735.500.000", "Bảy trăm ba mươi lăm triệu, năm trăm nghìn đồng"),
    ("1.250.000.000", "Một tỷ, hai trăm năm mươi triệu đồng"),
]
# ("price" and "words" belong to the clicked amount; everything else must stay readable)
PAGE = lambda a, w: [
    [("3.", ""), ("GIÁ TRỊ VÀ THANH TOÁN", "")],
    [("3.1  Giá trị Hợp đồng:", ""), (a, "price"), ("VND (đã gồm thuế GTGT 8%).", "")],
    [("(Bằng chữ:", ""), (w + "./.", "words"), (")", "skip")],
    [("a)  Giá trị này chỉ làm cơ sở để tạm ứng cho Bên B trong 30 ngày", ""), ],
    [("kể từ ngày 28/12/2026, theo Mục 2.2 và Đính kèm E của Hợp đồng.", "")],
    [("Hai Bên sẽ thống nhất giá trị quyết toán trong năm 2027.", "")],
]


def job(k):
    i, (a, w), (font, px), scan = k
    f = ImageFont.truetype("C:/Windows/Fonts/" + font, px)
    im = Image.new("RGB", (px * 40, px * 15), "white")
    d = ImageDraw.Draw(im)
    boxes, y = [], px
    for line in PAGE(a, w):
        x = px * 2
        for text, kind in line:
            d.text((x, y), text, font=f, fill=(25, 25, 25))
            boxes.append((kind, text, d.textbbox((x, y), text, font=f)))
            x += d.textlength(text + ("" if kind == "words" else " "), font=f)
        y += px * 2
    if scan:
        im = im.rotate(0.25, Image.BICUBIC, fillcolor="white").filter(ImageFilter.GaussianBlur(px / 45))
        noise = Image.effect_noise(im.size, 14).convert("RGB")
        im = Image.blend(im, noise, 0.06)
    name = f"{out}/{i}"
    im.save(name + ".png")
    x0, y0, x1, y1 = next(b for kind, _, b in boxes if kind == "price")
    bad = []
    for where, at in enumerate((0.08, 0.5, 0.97)):
        px_, py = int(x0 + (x1 - x0) * at), (y0 + y1) // 2
        res = f"{name}-{where}.png"
        subprocess.run([exe, "--test-redact", name + ".png", res, str(px_), str(py)], capture_output=True, timeout=60)
        p, q = im.load(), Image.open(res).convert("RGB").load()
        for kind, text, (a0, b0, a1, b1) in boxes:
            ink = [(xx, yy) for xx in range(int(a0), int(a1)) for yy in range(int(b0), int(b1)) if sum(p[xx, yy]) < 380]
            left = sum(p[c] == q[c] for c in ink) / len(ink)
            if kind in ("price", "words") and left > 0.03:
                bad.append(("visible", kind, round(left, 2)))
            if kind == "" and left < 0.96:
                bad.append(("touched", text[:22], round(left, 2)))
    return (font, px, "scan" if scan else "clean", a, bad)


fonts = [("times.ttf", 18), ("times.ttf", 24), ("times.ttf", 34), ("timesbd.ttf", 26), ("arial.ttf", 16), ("calibri.ttf", 22)]
jobs = [(i, *c) for i, c in enumerate(itertools.product(AMOUNTS, fonts, (False, True)))]
with ThreadPoolExecutor(6) as pool:
    rows = list(pool.map(job, jobs))
for r in rows:
    if r[-1]:
        print(*r)
count = lambda a, b="": sum(x[0] == a and x[1].startswith(b) for r in rows for x in r[-1])
print("clicks", len(jobs) * 3, " price visible", count("visible", "price"), " words visible", count("visible", "words"), " other text touched", count("touched"))
