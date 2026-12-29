"""Out of the pictures of Blender: the wallpapers to publish, small ones for the program, and the list of their sizes and sums.

    python tools/finish.py <folder with lake-day.png …> <folder for the wallpapers> .

After that a release with a new name gets the wallpapers, and `FROM` in `crates/shell/src/papers.rs` that name. It has to be a pre-release:
the program takes the latest real one for a new version of itself.
"""
import sys, hashlib, pathlib, numpy as np
from PIL import Image
src, out, repo = map(pathlib.Path, sys.argv[1:4]); out.mkdir(exist_ok=True)
import cv2
NAMES = [("waves", "silk"), ("glow", "pearls"), ("dunes", "dunes"), ("peaks", "lake"), ("petals", "bloom"), ("ribbons", "ribbons")]
rng = np.random.default_rng(1); rows = []
for name, scene in NAMES:
    pair = []
    for part, view in (("day", "day"), ("evening", "night")):
        a = cv2.imdecode(np.fromfile(src / f"{scene}-{view}.png", np.uint8), cv2.IMREAD_UNCHANGED)[:, :, 2::-1].astype("f4") / 257
        assert a.shape == (2160, 3840, 3), a.shape
        # Grain finer than one step of brightness, or there would be bands in the sky and on the silk. Below 95 JPEG drops it again.
        a = a + rng.normal(0, 0.8, a.shape[:2] + (1,)).astype("f4") + rng.uniform(-0.5, 0.5, a.shape).astype("f4")
        im = Image.fromarray(np.clip(a + 0.5, 0, 255).astype("u1")); pair.append(im)
        f = out / f"{name}-{part}.jpg"; im.save(f, quality=95, subsampling=0, optimize=True, progressive=True)
        b = f.read_bytes(); rows.append((f.name, len(b), hashlib.sha256(b).hexdigest())); print(f.name, len(b) // 1024, "KB")
    d, n = [np.asarray(p.resize((480, 270), Image.LANCZOS)).copy() for p in pair]
    for y in range(270):
        x = 480 * 11 // 20 + (270 - y) // 4 - 34; d[y, x:] = n[y, x:]
    Image.fromarray(d).save(repo / f"crates/shell/res/papers/{name}.jpg", quality=88, optimize=True)
(repo / "crates/shell/src/papers.in").write_text("// Made by tools/finish.py.\nconst PRINTS: &[Print] = &[\n" + "".join(f'    Print {{ name: "{n}", size: {s}, sum: "{h}" }},\n' for n, s, h in rows) + "];\n", encoding="utf-8", newline="\n")
print("all", sum(r[1] for r in rows) // 1024 // 1024, "MB")
