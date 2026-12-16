"""Write a Nano Banana answer and its SIFT line-up from the Python engine, for core/tests/align_parity.rs.

Uses a layer folder (layers.json + layers.zip) and the matching nb/<tag>-out.png answer
from an earlier paid run, so no new fal.ai call is made.

    uv run --project engine python -I tools/parity/align_vectors.py LAYERS_DIR NB_DIR /tmp/settei-parity TAG...
"""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from settei_engine import fill as nb  # noqa: E402
from settei_engine import layers as cl  # noqa: E402

layers_dir, nb_dir, out = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
cases = []
src, layers = cl.load(layers_dir)
names = [t for t, _ in layers]
for tag in sys.argv[4:]:
    i = names.index(tag)
    img = layers[i][1]
    own = cl.solid(img)
    front = np.zeros_like(own)
    for _, other in layers[i + 1:]:
        front |= cl.solid(other)
    ys, xs = np.nonzero(own)
    H, W = own.shape
    my, mx = int((ys.max() - ys.min()) * nb.MARGIN), int((xs.max() - xs.min()) * nb.MARGIN)
    y0, y1 = max(0, ys.min() - my), min(H, ys.max() + 1 + my)
    x0, x1 = max(0, xs.min() - mx), min(W, xs.max() + 1 + mx)
    crop = img[y0:y1, x0:x1]
    seen = cl.solid(crop) & ~front[y0:y1, x0:x1]
    bg = nb.pick_backdrop(crop[cl.solid(crop), :3])
    ref = nb.on_backdrop(src[y0:y1, x0:x1], bg)
    name = tag.replace(" ", "-")
    got = np.array(Image.open(nb_dir / f"{name}-out.png").convert("RGB").resize((x1 - x0, y1 - y0), Image.LANCZOS))
    warped, points = nb.align(ref, seen, got)
    k = len(cases)
    for suffix, arr in (("ref", ref), ("got", got), ("sift", warped), ("seen", seen.astype(np.uint8))):
        (out / f"align{k}-{suffix}.bin").write_bytes(np.ascontiguousarray(arr).tobytes())
    cases.append({"tag": tag, "size": [int(x1 - x0), int(y1 - y0)], "points": points})
    print(tag, cases[-1])
(out / "align.json").write_text(json.dumps(cases))
