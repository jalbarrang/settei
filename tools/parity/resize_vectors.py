"""Write Pillow resize results for random images, for core/tests/resize_parity.rs.

    uv run --project engine python tools/parity/resize_vectors.py /tmp/settei-parity
"""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
rng = np.random.default_rng(7)
cases = []
filters = {"box": Image.BOX, "bilinear": Image.BILINEAR, "lanczos": Image.LANCZOS}
for k, (w, h, nw, nh) in enumerate([(37, 23, 11, 40), (64, 64, 192, 384), (300, 200, 77, 51), (50, 90, 50, 31), (81, 162, 51, 102), (139, 114, 107, 11)]):
    rgba = rng.integers(0, 256, (h, w, 4), dtype=np.uint8)
    rgba[..., 3][rng.random((h, w)) < 0.3] = 0
    rgba[..., 3][rng.random((h, w)) < 0.3] = 255
    f = rng.random((h, w)).astype(np.float32) * 2 - 0.5
    (out / f"rgba{k}.bin").write_bytes(rgba.tobytes())
    (out / f"f{k}.bin").write_bytes(f.tobytes())
    for name, flt in filters.items():
        (out / f"rgba{k}-{name}.bin").write_bytes(np.asarray(Image.fromarray(rgba).resize((nw, nh), flt)).tobytes())
        (out / f"f{k}-{name}.bin").write_bytes(np.asarray(Image.fromarray(f, "F").resize((nw, nh), flt)).tobytes())
    cases.append({"id": k, "size": [w, h], "new_size": [nw, nh]})
(out / "cases.json").write_text(json.dumps(cases))
