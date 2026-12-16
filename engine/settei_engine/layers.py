"""Cleanup steps that make every layer of a split usable on its own.

A layer list is [(tag, RGBA uint8 array)], back to front. export.py builds it from
the user's owner map, then runs, in order:
  1. specks   drop loose bits (< 60 px and < 10% of the layer)
  2. copies   a back layer repeating a front layer's paint gets its own colours
              (inpainted) inside its own shape, and is cleared outside it
  3. outlines thin outline strokes next to a changed layer go to the layer whose
              colour they border, so a moving part takes its outline along
  4. holes    visible source pixels no layer paints go to the nearby layer with the
              closest colour
  5. under    every layer is painted GROW px further under the layers in front,
              and layers behind a changed layer are completed under it
"""
import io
import json
import zipfile
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from psd_tools import PSDImage
from psd_tools.api.layers import PixelLayer
from scipy import ndimage

SOLID = 128  # alpha that counts as painted
GROW = 6  # px each layer extends under the layers in front of it
Layer = tuple[str, np.ndarray]  # (tag, RGBA uint8), kept back to front


def solid(img: np.ndarray) -> np.ndarray:
    return img[..., 3] > SOLID


def owners(layers: list[Layer]) -> np.ndarray:
    """Index of the front-most layer painting each pixel (-1 = none)."""
    own = np.full(layers[0][1].shape[:2], -1)
    for i, (_, img) in enumerate(layers):
        own[solid(img)] = i
    return own


def inpaint_into(img: np.ndarray, where: np.ndarray, known: np.ndarray) -> None:
    """Paint `where` in img with colours spread from the `known` pixels (in place)."""
    if not where.any():
        return
    rgb = cv2.inpaint(np.ascontiguousarray(img[..., :3]), ((~known) * 255).astype(np.uint8), 5, cv2.INPAINT_TELEA)
    img[where, :3] = rgb[where]
    img[where, 3] = 255


def drop_specks(layers: list[Layer]) -> None:
    for _, img in layers:
        m = img[..., 3] > 0
        lab, n = ndimage.label(m, structure=np.ones((3, 3)))
        if n < 2:
            continue
        sizes = ndimage.sum(m, lab, range(1, n + 1))
        small = (sizes < 60) & (sizes < 0.1 * m.sum())
        img[np.isin(lab, 1 + np.nonzero(small)[0])] = 0


def fix_copies(layers: list[Layer]) -> list[str]:
    """Back layers that repeat front paint get their own colours, or lose it."""
    log = []
    for i, (tag, img) in enumerate(layers):
        copy = np.zeros(img.shape[:2], bool)
        for front_tag, front in layers[i + 1:]:
            both = solid(img) & solid(front)
            same = both & (front[..., 3] >= 250) & (np.abs(img[..., :3].astype(int) - front[..., :3].astype(int)).mean(-1) < 10)
            if same.sum() > 200:
                copy |= same
                log.append(f"{tag} repeated {front_tag} ({int(same.sum())} px)")
        if not copy.any():
            continue
        own = solid(img) & ~copy
        shape = ndimage.binary_fill_holes(ndimage.binary_closing(own, iterations=3))
        inpaint_into(img, copy & shape, own)
        img[copy & ~shape] = 0
    return log


def give_outlines(src: np.ndarray, layers: list[Layer], parts: set[str]) -> int:
    """Move visible thin outline pixels to or from the new parts, to the layer owning the
    nearest coloured pixel. Limited to parts: elsewhere thin white things (fingers, frills)
    would look like outline too."""
    hsv = cv2.cvtColor(np.ascontiguousarray(src[..., :3]), cv2.COLOR_RGB2HSV_FULL).astype(float) / 255
    alpha = src[..., 3] > 0
    line = alpha & ((hsv[..., 1] < 0.3) | (hsv[..., 2] < 0.35))
    thin = (line & ~ndimage.binary_opening(line, iterations=3)) | (alpha & (src[..., 3] < 200))
    own = owners(layers)
    coloured = alpha & ~thin & (own >= 0)
    dist, (iy, ix) = ndimage.distance_transform_edt(~coloured, return_indices=True)
    new = own[iy, ix]
    is_part = np.array([t in parts for t, _ in layers] + [False])  # last entry: own == -1
    move = thin & (dist <= 8) & (new >= 0) & (new != own) & (is_part[new] | is_part[own])
    for i, (_, img) in enumerate(layers):
        take = move & (new == i)
        img[take] = src[take]
        # Clear the stroke from layers in front of its new owner, or they'd cover it.
        for _, other in layers[i + 1:]:
            other[take] = 0
    return int(move.sum())


def fill_holes(src: np.ndarray, layers: list[Layer]) -> int:
    """Give each unpainted source pixel to a nearby layer (within 20 px) whose nearest
    visible colour matches best; distance breaks ties. Plain "nearest layer" would hand
    a glove to the stocking next to it."""
    own = owners(layers)
    holes = (src[..., 3] > SOLID) & (own < 0)
    if not holes.any():
        return 0
    rgb = src[..., :3].astype(np.float32)
    best = np.full(holes.shape, np.inf, np.float32)
    pick = np.full(holes.shape, -1)
    for i in range(len(layers)):
        vis = own == i
        if not vis.any():
            continue
        d, (iy, ix) = ndimage.distance_transform_edt(~vis, return_indices=True)
        score = np.abs(rgb - rgb[iy, ix]).mean(-1) + 3 * d
        score[d > 20] = np.inf
        better = holes & (score < best)
        best[better], pick[better] = score[better], i
    # Anything with no layer within 20 px goes to the nearest one.
    _, (iy, ix) = ndimage.distance_transform_edt(own < 0, return_indices=True)
    far = holes & (pick < 0)
    pick[far] = own[iy, ix][far]
    for i, (_, img) in enumerate(layers):
        take = holes & (pick == i)
        img[take] = src[take]
    return int(holes.sum())


def underpaint(layers: list[Layer], cut: dict[str, np.ndarray]) -> None:
    """Step 5; `cut` maps changed layer names to the pixels they own."""
    front = np.zeros(layers[0][1].shape[:2], bool)
    covers = []
    for _, img in reversed(layers):
        covers.append(front.copy())
        front |= solid(img)
    covers.reverse()
    names = [t for t, _ in layers]
    for i, (tag, img) in enumerate(layers):
        own = solid(img)
        grow = ndimage.binary_dilation(own, iterations=GROW) & covers[i] & ~own
        # Under a new part that moves, complete the layer's shape across the part.
        for name, m in cut.items():
            if name != tag and name in names and names.index(name) > i:
                shape = ndimage.binary_fill_holes(ndimage.binary_closing(own | m, iterations=12) & ~(m & ~ndimage.binary_dilation(own, iterations=12)))
                grow |= shape & m & ~own
        inpaint_into(img, grow, own)


def load(d: Path) -> tuple[np.ndarray, list[Layer]]:
    meta = json.loads((d / "layers.json").read_text())
    z = zipfile.ZipFile(d / "layers.zip")
    read = lambda n: np.array(Image.open(io.BytesIO(z.read(n))).convert("RGBA"))
    layers = [(l["tag"], read("layers/" + l["file"])) for l in meta["layers"] if not l["empty"]]
    return read(meta["source"]), layers


def save(out: Path, src: np.ndarray, layers: list[Layer]) -> None:
    out.mkdir(parents=True, exist_ok=True)
    h, w = src.shape[:2]
    rows = []
    psd = PSDImage.new("RGBA", (w, h))
    with zipfile.ZipFile(out / "layers.zip", "w", zipfile.ZIP_DEFLATED) as z:
        def put(name: str, arr: np.ndarray) -> None:
            buf = io.BytesIO()
            Image.fromarray(arr).save(buf, "PNG")
            z.writestr(name, buf.getvalue())

        put("src_img.png", src)
        for tag, img in layers:
            m = img[..., 3] > 0
            if not m.any():
                continue
            ys, xs = np.nonzero(m)
            bbox = [int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1]
            put(f"layers/{tag}.png", img)
            rows.append({"tag": tag, "file": f"{tag}.png", "pixels": int(m.sum()), "bbox": bbox,
                         "empty": False, "visible": True})
            crop = Image.fromarray(img).crop(bbox)
            psd.append(PixelLayer.frompil(crop, psd, tag, top=bbox[1], left=bbox[0]))
        meta = {"schema_version": 1, "width": w, "height": h, "stack_order": "back_to_front",
                "source": "src_img.png", "layers": rows}
        z.writestr("layers.json", json.dumps(meta, indent=1, ensure_ascii=False))
    (out / "layers.json").write_text(json.dumps(meta, indent=1, ensure_ascii=False))
    psd.save(out / "layers.psd")
