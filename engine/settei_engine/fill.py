"""Paint the hidden parts of layers with Nano Banana Pro on fal.ai (paid per call).

fill_project() reads export/ and writes filled/ in the same format, plus
filled/nb/<tag>-{in,out,aligned}.png so each request and answer can be checked.
Answers are cached by the request's hash (nb/cache/), so asking again for an
unchanged layer costs nothing.

Per tag: the picture around the layer is sent on a flat colour the layer does
not use, asking to remove everything except the layer and complete it. The
answer is lined up with the picture by matching SIFT points on the layer's
visible part (scale + rotation + shift). Under the layers in front, the layer's
old guess is replaced by the answer, so the visible art stays exactly the source.

The fal.ai key comes from FAL_KEY (or FAL_API_KEY). Requests use sync_mode, so
fal returns the image inline and does not keep it in its request history.
"""
import base64
import hashlib
import io
import json
import os
import shutil
import urllib.request
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from scipy import ndimage

from . import layers as cl

ENDPOINT = "https://fal.run/fal-ai/nano-banana-pro/edit"

MARGIN = 0.3  # crop grows by this share of the layer size on each side
BACKDROPS = [(255, 0, 255), (0, 255, 0), (0, 0, 255), (255, 255, 255)]  # first one that fits wins
BG_DIST = 60  # answer pixels closer than this to the backdrop count as empty
MIN_POINTS = 12  # fewer matching points than this and the answer is not trusted

PROMPT = (
    "Edit this picture: remove everything except the character's {tag}. "
    "Remove these completely: {others}. "
    "Where they covered the {tag}, draw the hidden part of the {tag} so it is complete. "
    "Do not move, resize, rotate or redraw the {tag}: it must stay exactly where it is, same pose, "
    "same style and colours, same framing. Keep the flat {bg} background, no shadow."
)


def has_key() -> bool:
    return bool(os.environ.get("FAL_KEY") or os.environ.get("FAL_API_KEY"))


def call(prompt: str, images: list[bytes]) -> bytes:
    """Nano Banana Pro edit: PNG images in (the first sets the aspect ratio), PNG out."""
    key = os.environ.get("FAL_KEY") or os.environ.get("FAL_API_KEY")
    if not key:
        raise RuntimeError("No fal.ai key: add one in Settings")
    urls = ["data:image/png;base64," + base64.b64encode(b).decode() for b in images]
    body = json.dumps({"prompt": prompt, "image_urls": urls, "num_images": 1, "aspect_ratio": "auto",
                       "resolution": "1K", "output_format": "png", "sync_mode": True}).encode()
    req = urllib.request.Request(ENDPOINT, data=body, method="POST", headers={
        "Authorization": "Key " + key, "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=300) as resp:
        url = json.load(resp)["images"][0]["url"]
    if url.startswith("data:"):
        return base64.b64decode(url.split(",", 1)[1])
    with urllib.request.urlopen(url, timeout=120) as r:
        return r.read()


def png(arr: np.ndarray) -> bytes:
    buf = io.BytesIO()
    Image.fromarray(arr).save(buf, "PNG")
    return buf.getvalue()


def pick_backdrop(rgb: np.ndarray) -> tuple[int, int, int]:
    """First backdrop colour the layer barely uses (< 1% of its pixels near it)."""
    def clash(c):
        return (np.linalg.norm(rgb.astype(float) - c, axis=1) < 2 * BG_DIST).mean()
    return next((c for c in BACKDROPS if clash(c) < 0.01), min(BACKDROPS, key=clash))


def on_backdrop(img: np.ndarray, bg) -> np.ndarray:
    a = img[..., 3:4] / 255
    return (img[..., :3] * a + np.array(bg) * (1 - a)).astype(np.uint8)


def align(ref: np.ndarray, mask: np.ndarray, got: np.ndarray) -> tuple[np.ndarray | None, int]:
    """Warp `got` onto `ref` using SIFT points inside `mask`; returns (warped or None, inlier count)."""
    sift = cv2.SIFT_create()
    grey = lambda x: cv2.cvtColor(x, cv2.COLOR_RGB2GRAY)
    k1, d1 = sift.detectAndCompute(grey(ref), (mask * 255).astype(np.uint8))
    k2, d2 = sift.detectAndCompute(grey(got), None)
    if d1 is None or d2 is None or len(k1) < 8 or len(k2) < 8:
        return None, 0
    pairs = [m for m, n in cv2.BFMatcher().knnMatch(d1, d2, k=2) if m.distance < 0.75 * n.distance]
    if len(pairs) < 8:
        return None, len(pairs)
    a = np.float32([k1[m.queryIdx].pt for m in pairs])
    b = np.float32([k2[m.trainIdx].pt for m in pairs])
    warp, inl = cv2.estimateAffinePartial2D(b, a, ransacReprojThreshold=3)
    if warp is None:
        return None, 0
    h, w = ref.shape[:2]
    return cv2.warpAffine(got, warp, (w, h), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE), int(inl.sum())


def fill(src: np.ndarray, layers: list[cl.Layer], i: int, nb_dir: Path) -> dict:
    tag, img = layers[i]
    own = cl.solid(img)
    front = np.zeros_like(own)
    for _, other in layers[i + 1:]:
        front |= cl.solid(other)
    ys, xs = np.nonzero(own)
    H, W = own.shape
    my, mx = int((ys.max() - ys.min()) * MARGIN), int((xs.max() - xs.min()) * MARGIN)
    y0, y1 = max(0, ys.min() - my), min(H, ys.max() + 1 + my)
    x0, x1 = max(0, xs.min() - mx), min(W, xs.max() + 1 + mx)
    crop = img[y0:y1, x0:x1]
    seen = cl.solid(crop) & ~front[y0:y1, x0:x1]  # what is really seen of the layer
    bg = pick_backdrop(crop[cl.solid(crop), :3])
    ref = on_backdrop(src[y0:y1, x0:x1], bg)
    name = tag.replace(" ", "-")
    Image.fromarray(ref).save(nb_dir / f"{name}-in.png")

    bg_name = {(255, 255, 255): "white", (0, 255, 0): "green", (255, 0, 255): "magenta", (0, 0, 255): "blue"}[bg]
    names = [t for t, _ in layers]
    prompt = PROMPT.format(tag=tag, bg=bg_name, others=", ".join(n for n in names if n != tag))
    request = png(ref)
    cached = nb_dir / "cache" / (hashlib.sha256(request + prompt.encode()).hexdigest()[:16] + ".png")
    if not cached.exists():
        cached.parent.mkdir(parents=True, exist_ok=True)
        cached.write_bytes(call(prompt, [request]))
    data = cached.read_bytes()
    (nb_dir / f"{name}-out.png").write_bytes(data)
    got = np.array(Image.open(io.BytesIO(data)).convert("RGB").resize((x1 - x0, y1 - y0), Image.LANCZOS))
    got, inliers = align(ref, seen, got)
    if got is None or inliers < MIN_POINTS:
        return {"tag": tag, "skipped": f"could not line up the answer ({inliers} matching points)"}
    Image.fromarray(got).save(nb_dir / f"{name}-aligned.png")

    # What the answer paints: not backdrop, and joined to the layer's own shape.
    paint = np.linalg.norm(got.astype(float) - bg, axis=2) > BG_DIST
    paint = ndimage.binary_opening(paint, iterations=2)
    lab, _ = ndimage.label(paint)
    keep = np.unique(lab[seen & paint])
    paint = np.isin(lab, keep[keep > 0])
    paint = ndimage.binary_erosion(paint, iterations=2)  # edge pixels are mixed with the backdrop colour

    # Replace the old guess under the layers in front with the answer; drop it where the answer is empty.
    hidden = front[y0:y1, x0:x1]
    crop[hidden & ~paint] = 0
    new = paint & hidden
    crop[new, :3] = got[new]
    crop[new, 3] = 255
    match = np.abs(got[seen].astype(int) - ref[seen]).max(-1)
    return {"tag": tag, "backdrop": bg_name, "points": inliers, "added_px": int(new.sum()),
            "median_diff_on_kept": float(np.median(match))}


def fill_project(project: Path, tags: list[str], progress) -> dict:
    """Fill `tags` in export/ and write filled/. `progress(text)` reports each step."""
    src, layers = cl.load(project / "export")
    names = [t for t, _ in layers]
    out = project / "filled"
    nb_dir = out / "nb"
    keep_cache = nb_dir / "cache"
    if out.exists():  # keep paid answers, drop the rest
        for p in out.iterdir():
            if p != nb_dir:
                shutil.rmtree(p) if p.is_dir() else p.unlink()
    nb_dir.mkdir(parents=True, exist_ok=True)
    keep_cache.mkdir(exist_ok=True)
    log = []
    for k, t in enumerate(tags):
        progress(f"Painting hidden {t} ({k + 1}/{len(tags)})")
        log.append(fill(src, layers, names.index(t), nb_dir))
    cl.save(out, src, layers)
    return {"folder": str(out), "layers": log}
