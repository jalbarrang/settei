"""Unpack a project's i-See-through split (made by the Python engine), for core/tests/split_parity.rs.

    uv run --project engine python -I tools/parity/split_vectors.py PROJECT.settei /tmp/settei-parity
"""
import io
import json
import sys
import zipfile
from pathlib import Path

project, out = Path(sys.argv[1]), Path(sys.argv[2]) / "split"
out.mkdir(parents=True, exist_ok=True)
meta = json.loads((project / "split" / "layers.json").read_text())
z = zipfile.ZipFile(project / "split" / "layers.zip")
(out / "canvas.png").write_bytes(z.read(meta["source"]))
tags = [l["tag"] for l in meta["layers"] if not l["empty"]]
for tag in tags:
    (out / f"{tag}.png").write_bytes(z.read(f"layers/{tag}.png"))
image = json.loads((project / "settei.json").read_text())["image"]
(out / "split.json").write_text(json.dumps({"image": image, "tags": tags}))
