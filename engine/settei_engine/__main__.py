"""Settei engine: the app starts this process and talks to it in JSON lines.

    python -m settei_engine          (the app runs it through `uv run --project engine`)

Each request is one line on stdin: {"id": 1, "cmd": "split", ...}. Answers are one line on
stdout: {"id": 1, "ok": {...}} or {"id": 1, "error": "..."}; long commands also send
{"id": 1, "progress": "..."} lines first. Commands run one at a time, in order.

Commands (paths are absolute):
  hello                            -> {"version", "models": {...}, "fal_key": bool}
  split  {image, project}          run i-See-through and create the project folder
  open   {project}                 load the picture into Segment Anything (once per project)
  sam    {x, y, pick}              one click -> mask file (raw bytes, 1 = selected) in
                                   <project>/.cache/sam.mask; pick steps through SAM's guesses
  export {project}                 cleanup -> <project>/export/ (+ report)
  fill   {project, tags}           Nano Banana -> <project>/filled/

Models live in $SETTEI_MODELS (default: ../models next to this package):
  i-see-through/   body.onnx head.onnx refiner.onnx (+ MANIFEST.json)
  sam21-tiny/      sam2.1_hiera_tiny.{encoder,decoder}.onnx
Everything the libraries print goes to stderr, so stdout carries only answers.
"""
import json
import os
import sys
import tempfile
import traceback
from pathlib import Path

import numpy as np
from PIL import Image

from . import fill, project
from .sam import Sam

VERSION = 1
MODELS = Path(os.environ.get("SETTEI_MODELS") or Path(__file__).resolve().parents[2] / "models")
OUT = sys.stdout
sys.stdout = sys.stderr  # stray prints from libraries must not break the protocol


def send(msg: dict) -> None:
    OUT.write(json.dumps(msg, ensure_ascii=False) + "\n")
    OUT.flush()


class Engine:
    def __init__(self) -> None:
        self.sam: Sam | None = None
        self.project: Path | None = None
        self.size = (0, 0)
        self.limit = 0

    def hello(self, _: dict) -> dict:
        seethrough = MODELS / "i-see-through"
        sam = MODELS / "sam21-tiny"
        return {"version": VERSION, "fal_key": fill.has_key(), "models": {
            "i-see-through": all((seethrough / f).exists() for f in ("body.onnx", "head.onnx", "refiner.onnx")),
            "sam": all((sam / f"sam2.1_hiera_tiny.{p}.onnx").exists() for p in ("encoder", "decoder"))}}

    def split(self, req: dict, progress) -> dict:
        from i_seethrough.cli import main as seethrough  # imported late: only this command needs it
        out = Path(req["project"])
        if (out / "settei.json").exists():
            raise RuntimeError(f"There is already a project at {out}")
        progress("Splitting the picture into layers (about 10 s)")
        out.mkdir(parents=True, exist_ok=True)
        split_dir = out / "split"
        if split_dir.exists():  # a split from an earlier attempt that did not finish
            import shutil
            shutil.rmtree(split_dir)
        code = seethrough([req["image"], "--models-dir", str(MODELS / "i-see-through"), "-o", str(split_dir),
                           "--no-depth", "--no-thumb", "--quiet"])
        if code:
            raise RuntimeError(f"i-See-through failed (exit {code}); see the engine log")
        return project.create(out, Path(req["image"]), split_dir)

    def open(self, req: dict, progress) -> dict:
        p = Path(req["project"])
        if self.sam is None:
            progress("Loading Segment Anything")
            self.sam = Sam(MODELS / "sam21-tiny")
        progress("Reading the picture for Segment Anything")
        src = np.array(Image.open(p / "source.png").convert("RGBA"))
        a = src[..., 3:4] / 255
        self.sam.set_image((src[..., :3] * a + 255 * (1 - a)).astype(np.uint8))
        self.project = p
        self.size = (src.shape[1], src.shape[0])
        self.limit = int((src[..., 3] > project.VISIBLE).sum()) // 3  # one click never takes the whole figure
        return {}

    def sam_click(self, req: dict, _) -> dict:
        if self.sam is None or self.project is None:
            raise RuntimeError("open a project first")
        guesses = self.sam.predict([(req["x"], req["y"])], [1], self.limit)
        mask = guesses[req.get("pick", 0) % len(guesses)]
        path = self.project / ".cache" / "sam.mask"
        path.parent.mkdir(exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:  # the app never sees half a file
            f.write(mask.astype(np.uint8).tobytes())
        os.replace(f.name, path)
        return {"file": str(path), "px": int(mask.sum()), "guesses": len(guesses)}

    def export(self, req: dict, progress) -> dict:
        progress("Cleaning up the layers")
        return project.export(Path(req["project"]))

    def fill(self, req: dict, progress) -> dict:
        return fill.fill_project(Path(req["project"]), req["tags"], progress)


def main() -> None:
    engine = Engine()
    commands = {"hello": lambda r, _: engine.hello(r), "split": engine.split, "open": engine.open,
                "sam": engine.sam_click, "export": engine.export, "fill": engine.fill}
    for line in sys.stdin:
        if not line.strip():
            continue
        req = json.loads(line)
        rid = req.get("id")
        try:
            run = commands[req["cmd"]]
            send({"id": rid, "ok": run(req, lambda text: send({"id": rid, "progress": text}))})
        except Exception as e:  # report and keep serving: one bad request must not kill the editor
            traceback.print_exc()
            send({"id": rid, "error": str(e) or type(e).__name__})


if __name__ == "__main__":
    main()
