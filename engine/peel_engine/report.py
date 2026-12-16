"""Check how useful an i-See-through layer split is, before any animation.

report() measures a layer list; sheet() draws report/sheet.png (every layer on a checkerboard,
with its hidden part tinted, plus a panel of the problems found).

Per layer:
  px            painted pixels
  visible_px    pixels you see in the source (no layer in front)
  hidden_px     painted pixels covered by front layers (the "see-through" fill)
  specks        loose bits under 60 px and under 10% of the layer (dust)
  copies        front layers whose paint this layer repeats (mean colour diff < 10)
Overall:
  holes_px      source pixels no layer paints
  wrong_px      composite pixels that differ from the source (colour diff > 30)
  empty         layer tags the model left empty
"""
import io
import json
import zipfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage


def load_layers(d: Path):
    meta = json.loads((d / "layers.json").read_text())
    z = zipfile.ZipFile(d / "layers.zip")
    read = lambda name: np.array(Image.open(io.BytesIO(z.read(name))).convert("RGBA"))
    src = read(meta["source"])
    layers = [(l["tag"], read("layers/" + l["file"])) for l in meta["layers"] if not l["empty"]]
    return src, layers, [l["tag"] for l in meta["layers"] if l["empty"]]


def checker(h: int, w: int) -> np.ndarray:
    c = ((np.arange(h)[:, None] // 8 + np.arange(w)[None] // 8) % 2) * 30 + 200
    return np.repeat(c[..., None], 3, -1).astype(np.float32)


def report(src: np.ndarray, layers: list, empty: list) -> tuple[dict, dict]:
    h, w = src.shape[:2]
    solid = src[..., 3] > 128
    masks = [img[..., 3] > 128 for _, img in layers]
    out, extra = {}, {}
    front = np.zeros((h, w), bool)
    # Walk front to back so "front" holds what covers each layer.
    for i in reversed(range(len(layers))):
        tag, img = layers[i]
        m = masks[i]
        hidden = m & front
        any_paint = img[..., 3] > 0
        lab, n = ndimage.label(any_paint, structure=np.ones((3, 3)))
        sizes = ndimage.sum(any_paint, lab, range(1, n + 1)) if n else np.array([])
        specks = int(((sizes < 60) & (sizes < 0.1 * any_paint.sum())).sum()) if n > 1 else 0
        copies = []
        for j in range(i + 1, len(layers)):
            both = m & masks[j]
            if both.sum() > 200:
                diff = np.abs(img[both, :3].astype(int) - layers[j][1][both, :3].astype(int)).mean()
                if diff < 10:
                    copies.append(f"{layers[j][0]} ({int(both.sum())} px)")
        out[tag] = {"px": int(m.sum()), "visible_px": int((m & ~front).sum()),
                    "hidden_px": int(hidden.sum()), "specks": specks, "copies": copies}
        extra[tag] = hidden
        front |= m
    comp = np.zeros((h, w, 4), np.float32)
    for _, img in layers:
        a = img[..., 3:4] / 255
        comp[..., :3] = img[..., :3] * a + comp[..., :3] * (1 - a)
        comp[..., 3:4] = a + comp[..., 3:4] * (1 - a)
    holes = solid & ~front
    wrong = solid & (np.abs(comp[..., :3] - src[..., :3]).mean(-1) > 30) & ~holes
    summary = {"layers": len(layers), "empty": empty, "holes_px": int(holes.sum()),
               "wrong_px": int(wrong.sum()), "per_layer": dict(reversed(list(out.items())))}
    return summary, {"hidden": extra, "holes": holes, "wrong": wrong}


def sheet(src, layers, maps, path: Path) -> None:
    h, w = src.shape[:2]
    tw = 160
    th = int(h * tw / w)
    tiles = []
    # Problems panel: source with holes in red and wrong colours in magenta.
    p = src[..., :3].astype(np.float32) * 0.5 + 127
    p[maps["holes"]] = (255, 0, 0)
    p[maps["wrong"]] = (255, 0, 255)
    tiles.append(("problems", p))
    for tag, img in layers:
        a = img[..., 3:4] / 255
        t = img[..., :3] * a + checker(h, w) * (1 - a)
        hid = maps["hidden"][tag]
        t[hid] = t[hid] * 0.6 + np.array([0, 90, 255]) * 0.4  # blue tint = hidden fill
        tiles.append((tag, t))
    cols = 8
    rows = (len(tiles) + cols - 1) // cols
    canvas = Image.new("RGB", (cols * tw, rows * (th + 16)), "white")
    d = ImageDraw.Draw(canvas)
    for k, (tag, t) in enumerate(tiles):
        x, y = (k % cols) * tw, (k // cols) * (th + 16)
        canvas.paste(Image.fromarray(t.clip(0, 255).astype(np.uint8)).resize((tw, th)), (x, y + 16))
        d.text((x + 3, y + 2), tag, fill="black")
    canvas.save(path)
