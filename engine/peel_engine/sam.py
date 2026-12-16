"""Click-to-select with Segment Anything 2.1 (tiny, ONNX, CPU).

    sam = Sam(Path("models/sam21-tiny"))
    sam.set_image(rgb)                       # ~1-2 s, once per image
    masks = sam.predict([(x, y)], [1])       # 1 = on the object, 0 = not on it; best first

Model: SAM 2.1 Hiera-Tiny ONNX export by vietanhdev (Hugging Face
vietanhdev/segment-anything-2.1-onnx-models, Apache 2.0), unzipped into models/sam21-tiny
(scripts/fetch-models.sh).
"""
from pathlib import Path

import cv2
import numpy as np
import onnxruntime as ort

SIZE = 1024
MEAN = np.array([0.485, 0.456, 0.406], np.float32)
STD = np.array([0.229, 0.224, 0.225], np.float32)


class Sam:
    def __init__(self, model_dir: Path):
        opts = ort.SessionOptions()
        opts.log_severity_level = 3  # hide a harmless shape-merge warning from the export
        run = lambda f: ort.InferenceSession(str(model_dir / f), opts, providers=["CPUExecutionProvider"])
        self.enc = run("sam2.1_hiera_tiny.encoder.onnx")
        self.dec = run("sam2.1_hiera_tiny.decoder.onnx")
        self.feats: dict | None = None
        self.size = (0, 0)

    def set_image(self, rgb: np.ndarray) -> None:
        """Encode once; every click after this only runs the small decoder."""
        h, w = rgb.shape[:2]
        self.size = (w, h)
        x = cv2.resize(rgb, (SIZE, SIZE), interpolation=cv2.INTER_LINEAR).astype(np.float32) / 255
        x = ((x - MEAN) / STD).transpose(2, 0, 1)[None]
        hr0, hr1, emb = self.enc.run(None, {"image": x})
        self.feats = {"image_embed": emb, "high_res_feats_0": hr0, "high_res_feats_1": hr1}

    def predict(self, points: list[tuple[int, int]], labels: list[int], limit_px: int | None = None) -> list[np.ndarray]:
        """SAM's guesses for the clicks as bool masks (h, w), best first. The best is the
        biggest confident guess under `limit_px` (so one click on a strand gives the whole
        tail, not the whole character). The editor's Tab key steps through the others."""
        w, h = self.size
        pts = np.array([[(x * SIZE / w, y * SIZE / h) for x, y in points]], np.float32)
        lab = np.array([labels], np.float32)
        masks, iou = self.dec.run(None, {
            **self.feats, "point_coords": pts, "point_labels": lab,
            "mask_input": np.zeros((1, 1, 256, 256), np.float32), "has_mask_input": np.zeros(1, np.float32)})
        out = []
        for m, score in zip(masks[0], iou[0]):
            if m.shape != (h, w):
                m = cv2.resize(m, (w, h), interpolation=cv2.INTER_LINEAR)
            out.append((m > 0, float(score)))
        limit = limit_px or h * w
        rank = lambda ms: (ms[0].sum() <= limit and ms[1] > 0.6, ms[0].sum() if ms[0].sum() <= limit else -ms[0].sum())
        return [m for m, _ in sorted(out, key=rank, reverse=True)]
