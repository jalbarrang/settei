"""Export one project with the Python engine, for core/tests/export_parity.rs.

Copies PROJECT to OUT/export-input.settei, adds a layer that takes part of the back hair
(so the "changed layer" steps run), then exports a second copy with the Python engine
into OUT/export-python.settei/export.

    uv run --project engine python -I tools/parity/export_vectors.py PROJECT.settei /tmp/settei-parity
"""
import json
import shutil
import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "engine"))
from settei_engine import project  # noqa: E402

src, out = Path(sys.argv[1]), Path(sys.argv[2])
inp, py = out / "export-input.settei", out / "export-python.settei"
for d in (inp, py):
    if d.exists():
        shutil.rmtree(d)
shutil.copytree(src, inp, ignore=shutil.ignore_patterns("export", "filled", ".cache", "nb"))
doc = json.loads((inp / "settei.json").read_text())
owner = np.array(Image.open(inp / "owner.png")).astype(np.int32) - 1
hair = next(l["id"] for l in doc["layers"] if l["name"] == "back hair")
ys, xs = np.nonzero(owner == hair)
cut = (owner == hair) & (np.arange(owner.shape[0])[:, None] > np.median(ys))
new_id = doc["next_id"]
doc["layers"].append({"id": new_id, "name": "hair tips", "colour": "#123456"})
doc["next_id"] += 1
owner[cut] = new_id
Image.fromarray((owner + 1).astype(np.uint8)).save(inp / "owner.png")
(inp / "settei.json").write_text(json.dumps(doc, indent=1))
shutil.copytree(inp, py)
summary = project.export(py)
(out / "export-python.json").write_text(json.dumps(summary))
print(summary)
