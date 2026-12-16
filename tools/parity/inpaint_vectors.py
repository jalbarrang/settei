"""Write OpenCV Telea inpaint results, for core/tests/inpaint_parity.rs.

    uv run --project engine python -I tools/parity/inpaint_vectors.py /tmp/settei-parity
"""
import json
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

out = Path(sys.argv[1])
split = out / "split"
cases = []
for k, tag in enumerate(["topwear", "back hair", "face"]):
    img = np.array(Image.open(split / f"{tag}.png").convert("RGBA"))
    known = img[..., 3] > 128
    rng = np.random.default_rng(k)
    h, w = known.shape
    for _ in range(6):
        y, x = rng.integers(0, h - 40), rng.integers(0, w - 40)
        known[y:y + rng.integers(5, 40), x:x + rng.integers(5, 40)] = False
    rgb = np.ascontiguousarray(img[..., :3])
    res = cv2.inpaint(rgb, ((~known) * 255).astype(np.uint8), 5, cv2.INPAINT_TELEA)
    (out / f"inpaint{k}-rgb.bin").write_bytes(rgb.tobytes())
    (out / f"inpaint{k}-known.bin").write_bytes(known.astype(np.uint8).tobytes())
    (out / f"inpaint{k}-want.bin").write_bytes(res.tobytes())
    cases.append([w, h])
(out / "inpaint.json").write_text(json.dumps(cases))
print(cv2.__version__)
