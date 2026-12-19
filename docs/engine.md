# Engine

The engine does the model and image work. It is the `settei-core` crate in `core/`, and the
app runs it on one background thread (`app/src/engine.rs`). There is no Python or `uv` at
run time.

## Requests and replies

`Engine::spawn(fal_key, wake)` starts the worker thread. The app sends typed requests with
`Engine::send`, which returns a request id; the worker answers in order, one request at a
time.

| `EngineRequest` | What the worker does | `EngineResult` |
| --- | --- | --- |
| `Hello` | Checks which model files exist and whether a fal.ai key is set. | `Hello { split_model, segment_anything, fal_key_ready }` |
| `Split { image, project }` | Loads i-See-through once, splits the picture, rewrites the project folder with the model layers. | `Split` |
| `Open { image }` | Loads Segment Anything once and encodes the picture (`source.png` for a project, or the opened picture before its first save) on white. | `Opened` |
| `Select { x, y, pick }` | Runs the Segment Anything decoder for one click. `pick` steps through its guesses. | `Selection { mask_by_pixel }` |
| `Export { project }` | Builds layers from the owner map, cleans them up, writes `export/`. | `Exported(ExportSummary)` |
| `Fill { project, tags }` | Paints hidden parts of the named export layers with Nano Banana, writes `filled/`. | `Filled(FillSummary)` |

The `project` path in requests is the working folder. For a `.settei` archive project the app
unpacks the archive into a temporary working folder and repacks it on save; `Open { image }`
takes the picture path directly (`source.png` in that folder for a project, or the opened
picture before its first save). The app copies an archive project's finished `export/` or
`filled/` result beside the `.settei` file as `<project name>.export/` or
`<project name>.filled/`.

Replies arrive on `Engine::replies` as `EngineReply::Progress { text }` (status bar text)
or `EngineReply::Done { request_id, result }`. Each reply calls the wake function so the UI
redraws, and `State::process_engine_replies` drains the channel. `PendingJob` remembers why
each request was sent, and `State::finish_job` matches the job with its result. An error or a
panic inside a request becomes `Err(text)` for that request only; the worker keeps serving.

## Models

The user can either download the default models in-app (from Welcome, Settings or the Split
layers panel, after confirming each model's licence) or choose one folder per model kind in
Settings (`app/src/config.rs` saves them in `settings.json`). In-app downloads go to
`models/i-see-through/` and `models/sam21-tiny/` inside `SETTEI_MODELS` or Settei's settings
folder, stream on a background thread with live progress and cancellation, verify pinned
SHA-256 hashes, and automatically save and activate the folder when finished. Without a
choice, Settei uses `i-see-through/` and `sam21-tiny/` inside `SETTEI_MODELS`, or inside
`models/` in the workspace. The layer split model is optional: opening a picture never runs
it, and the user runs it from the Split layers panel when they want to.

- Split: `split::find_models` looks for `.onnx` files with `body`, `head` and `refiner` in
  their names. The depth model is not used.
- Click to select: `sam::find_models` looks for one `encoder` and one `decoder` file.

`onnx::find_model_file` searches the folder and its direct subfolders and refuses a missing
or doubled match with a message. `onnx::load_checked_model` loads a model and checks its
input and output names against an `Interface`, so a wrong file fails with "cannot be used as
the … model: it has no input "src"". The Hello request only finds the files; the checks run
when a model first loads. Models run on the CPU through ONNX Runtime (the `ort` crate, which
downloads the runtime library at build time).

## Pictures without transparency

i-See-through expects a cut-out character. When every pixel of a picture is opaque (most
JPEGs), `background.rs` takes the median colour of the outer border. If at least 90% of the
border is within 30 of that colour, it floods inward from the border through pixels close to
it: closer than 24 becomes fully transparent, 24 to 48 fades in, and the flood stops at
anything further. Otherwise the split stops with "Settei needs a picture with a transparent or
plain one-colour background". Painting the background into layers was the old behaviour in
both engines: 36% of the Teio JPEG canvas belonged to no layer.

## settei-core modules

| Module | What it does |
| --- | --- |
| `split.rs` | i-See-through: the model canvas, the body and head models, the refiner tiles, colours taken from the source. |
| `background.rs` | Cuts a plain one-colour background out of a picture with no transparency, before the split. |
| `sam.rs` | Segment Anything 2.1: encode once per picture, decode per click, rank the guesses. |
| `project.rs` | Creates a project from a split, builds layer images from the owner map, runs the export. |
| `cleanup.rs` | The export cleanup steps (see below). |
| `report.rs` | Measures the export and writes `report/index.html` and `report.json`. |
| `fill.rs` | Nano Banana: crop, backdrop, fal.ai call, answer cache, line-up, taking only hidden pixels. |
| `align.rs` | Lines up a Nano Banana answer with the picture (scale, rotation, shift). |
| `inpaint.rs` | OpenCV's Telea inpainting, ported line by line. |
| `mask.rs` | Pixel masks: grow, shrink, close, open, fill holes, connected parts, nearest pixel. |
| `resample.rs` | Pillow's resize (box, bilinear, Lanczos), byte-exact. |
| `cv_resize.rs` | OpenCV's bilinear resize, used for the Segment Anything input. |
| `psd.rs` | A small layered PSD writer (8-bit RGB with alpha, raw channel data). |
| `picture.rs` | `Rgba` pictures, loading (PNG, JPEG, WebP, with EXIF rotation) and saving. |
| `onnx.rs` | One ONNX Runtime environment per process and model loading. |
| `download.rs` | Pinned Hugging Face model catalog, streaming HTTPS download, SHA-256 verification, safe zip extraction and cancellation. |

## Export cleanup

`project::export_project` runs these steps in order on the layer list, back to front:

1. **Specks.** Drop loose bits under 60 px and under 10% of the layer.
2. **Copies.** A back layer that repeats a front layer's paint gets its own colours
   (inpainted) inside its own shape, and is cleared outside it.
3. **Outlines.** Thin outline strokes next to a changed layer go to the layer whose colour
   they border, so a moving part takes its outline along.
4. **Holes.** Visible pixels no layer paints go to the nearby layer with the closest colour.
5. **Underpaint.** Every layer is painted 6 px further under the layers in front, and layers
   behind a changed layer are completed under it.
6. **Specks** again.

A layer counts as "changed" when the user added it or it gained more than 50 px.

## Translucent layers

Layers marked `translucent` in `settei.json` keep their own 0–255 alpha masks in
`masks/<id>.png` and do not compete for `owner.png`. During `project::export_project`:

1. Opaque layers run through the cleanup pipeline above first; `fill_holes_outside` skips
   unowned pixels that are already covered by a translucent layer.
2. **Background inpainting.** For each opaque layer behind a translucent layer, covered
   pixels are Telea-inpainted from the layer's surrounding uncovered pixels (preserving
   original alpha) when at least 20% and at least 16 pixels of that layer lie outside the
   translucent cover. Layers completely covered by a translucent overlay (such as irises
   behind glasses lenses) are kept intact instead of erased.
3. **Color unmixing.** Walking back to front, each translucent layer's effective alpha is
   `(mask / 255) * (opacity / 100)`. Over an opaque/composited background, RGB is unmixed
   from `source.png` using Tikhonov-regularized inversion
   `C_back + (C_src - C_back) * (a / (a^2 + 0.005))` so soft feather edges stay noise-free
   while compositing `translucent OVER background` reconstructs the source art.
4. **Front occlusion.** Translucent pixels behind an opaque layer in front are Telea-inpainted
   from the translucent layer's own visible pixels so foreground colours do not bleed in.

## Nano Banana fill

For each chosen layer, `fill.rs`:

1. Crops the picture around the layer (30% margin) and puts it on a flat backdrop colour the
   layer does not use (magenta, green, blue or white).
2. Asks Nano Banana Pro on fal.ai to remove everything except that layer and complete it.
   The request uses `sync_mode`, so fal returns the image inline and does not keep it in its
   request history. Answers are cached in `filled/nb/cache/` by a hash of the request, so
   asking again for an unchanged layer costs nothing.
3. Lines the answer up with the picture. `align.rs` searches scale (0.8 to 1.25), rotation
   (±4°) and shift on a 1/8 size copy, then refines at 1/2 and full size, comparing grey
   values on the pixels of the layer that are really seen. If the average difference is above
   30, the layer is skipped.
4. Under the layers in front, replaces the old guess with the answer, and drops it where the
   answer is empty. Visible pixels are never changed.

`HiddenPartPainter` is the trait for step 2. `NanoBanana { fal_key }` calls fal.ai; tests use
a painter that returns saved answers.

## fal.ai key

The key is stored under the keychain service `dev.settei.fal`. Reading checks the keychain
first, then `FAL_KEY`, then `FAL_API_KEY`, and ignores blank values. Writing an empty key
deletes the keychain entry. The app gives the key to the worker thread when it starts, and
saving a key in Settings restarts the worker. The key is only sent to fal.ai, over HTTPS.
