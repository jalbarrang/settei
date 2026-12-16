"""Write the Python engine's Segment Anything results, for core/tests/sam_parity.rs.

    uv run --project engine python -I tools/parity/sam_vectors.py PROJECT.settei /tmp/settei-parity
"""
import json
import sys
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from settei_engine import project  # noqa: E402
from settei_engine.sam import MEAN, SIZE, STD, Sam  # noqa: E402

src_dir, out = Path(sys.argv[1]), Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
src = np.array(Image.open(src_dir / "source.png").convert("RGBA"))
a = src[..., 3:4] / 255
rgb = (src[..., :3] * a + 255 * (1 - a)).astype(np.uint8)
h, w = rgb.shape[:2]
(out / "sam-rgb.bin").write_bytes(rgb.tobytes())
x = cv2.resize(rgb, (SIZE, SIZE), interpolation=cv2.INTER_LINEAR)
(out / "sam-resized.bin").write_bytes(x.tobytes())
sam = Sam(Path(__file__).resolve().parents[2] / "models" / "sam21-tiny")
sam.set_image(rgb)
limit = int((src[..., 3] > project.VISIBLE).sum()) // 3
ys, xs = np.nonzero(src[..., 3] > project.VISIBLE)
rng = np.random.default_rng(3)
clicks = []
for i in rng.choice(len(xs), 6, replace=False):
    cx, cy = int(xs[i]), int(ys[i])
    masks = sam.predict([(cx, cy)], [1], limit)
    (out / f"sam-click{len(clicks)}.bin").write_bytes(masks[0].astype(np.uint8).tobytes())
    clicks.append([cx, cy])
(out / "sam.json").write_text(json.dumps({"size": [w, h], "limit": limit, "clicks": clicks}))
