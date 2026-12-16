"""A Settei project is a folder. The engine creates it from a picture; the app edits it.

    settei.json    {"version", "image", "width", "height", "next_id",
                  "layers": [{"id", "name", "colour"}]}   layers back to front
    source.png   the picture at the model's canvas size (RGBA)
    owner.png    8-bit map: layer id + 1 for every visible pixel, 0 = nobody
    split/       raw i-See-through output (layers.zip, layers.json, layers.psd)
    export/      cleaned layers (layers.psd, layers.zip, layers.json, report/)
    filled/      export/ with hidden parts painted by Nano Banana (optional)

The app owns settei.json and owner.png after creation and saves them as the user edits.
"""
import json
import shutil
from pathlib import Path

import numpy as np
from PIL import Image

from . import layers as cl
from . import report as rp

VISIBLE = cl.SOLID  # source alpha above this is a pixel some layer must own
PALETTE = ["#e6194b", "#3cb44b", "#ffe119", "#4363d8", "#f58231", "#911eb4", "#46f0f0", "#f032e6",
           "#bcf60c", "#fabebe", "#008080", "#e6beff", "#9a6324", "#fffac8", "#800000", "#aaffc3",
           "#808000", "#ffd8b1", "#000075", "#808080"]


def create(project: Path, image: Path, split_dir: Path) -> dict:
    """First state from the model's split: one layer per non-empty tag, each visible pixel
    owned by the front-most layer that paints it."""
    src, raw = cl.load(split_dir)
    project.mkdir(parents=True, exist_ok=True)
    Image.fromarray(src).save(project / "source.png")
    vis = src[..., 3] > VISIBLE
    owner = np.where(vis, cl.owners(raw), -1)
    Image.fromarray((owner + 1).astype(np.uint8)).save(project / "owner.png")
    doc = {"version": 1, "image": str(image), "width": int(src.shape[1]), "height": int(src.shape[0]),
           "next_id": len(raw),
           "layers": [{"id": i, "name": t, "colour": PALETTE[i % len(PALETTE)]} for i, (t, _) in enumerate(raw)]}
    (project / "settei.json").write_text(json.dumps(doc, indent=1, ensure_ascii=False))
    return doc


def build(project: Path) -> tuple[np.ndarray, list[cl.Layer], dict[str, np.ndarray]]:
    """Layer images from the owner map. A model layer keeps its hidden paint, minus paint
    at pixels it showed but lost (that was a copy of what is now someone else's) and
    at pixels now shown by a layer behind it (it would cover them). Returns the source,
    the layers and the "changed" layers (new, or gained > 50 px) with their pixels."""
    doc = json.loads((project / "settei.json").read_text())
    src, raw_list = cl.load(project / "split")
    raw = {i: img for i, (_, img) in enumerate(raw_list)}  # model layer ids are their split order
    raw_owner = cl.owners(raw_list)
    owner = np.array(Image.open(project / "owner.png")).astype(np.int32) - 1
    rank = {l["id"]: k for k, l in enumerate(doc["layers"])}
    own_rank = np.full(owner.shape, -1)
    for lid, k in rank.items():
        own_rank[owner == lid] = k
    out, changed = [], {}
    for l in doc["layers"]:
        lid = l["id"]
        img = raw[lid].copy() if lid in raw else np.zeros_like(src)
        mine = owner == lid
        lost = (raw_owner == lid) & ~mine if lid in raw else np.zeros_like(mine)
        behind = (own_rank >= 0) & (own_rank < rank[lid]) & ~mine
        img[lost | behind] = 0
        img[mine] = src[mine]
        out.append((l["name"], img))
        gained = mine & ((raw_owner != lid) if lid in raw else True)
        if gained.sum() > 50 or lid not in raw:
            changed[l["name"]] = mine
    return src, out, changed


def write_report(folder: Path) -> dict:
    src, layers, empty = rp.load_layers(folder)
    summary, maps = rp.report(src, layers, empty)
    (folder / "report").mkdir(exist_ok=True)
    (folder / "report" / "report.json").write_text(json.dumps(summary, indent=1, ensure_ascii=False))
    rp.sheet(src, layers, maps, folder / "report" / "sheet.png")
    return summary


def export(project: Path) -> dict:
    """Cleanup (layers.py steps) and write export/ with a report."""
    src, layers, changed = build(project)
    cl.drop_specks(layers)
    cl.fix_copies(layers)
    moved = cl.give_outlines(src, layers, set(changed))
    filled = cl.fill_holes(src, layers)
    cl.underpaint(layers, changed)
    cl.drop_specks(layers)
    out = project / "export"
    if out.exists():
        shutil.rmtree(out)
    cl.save(out, src, layers)
    summary = write_report(out)
    return {"folder": str(out), "layers": summary["layers"], "holes_px": summary["holes_px"],
            "wrong_px": summary["wrong_px"], "outline_px_moved": moved, "holes_filled_px": filled}
