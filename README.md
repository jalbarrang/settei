# Settei

Settei is a desktop app that splits one anime-style illustration into editable layers (hair,
face, clothes…). You fix the split by clicking and painting, then export a PSD. Optionally,
Nano Banana paints the parts hidden behind other layers.

It is for people who rig characters (Live2D, Spine, puppet animation) or edit
illustrations and want a layered file without cutting every part by hand. Everything runs
on your computer, except the optional Nano Banana step.

## How it works

1. **Split (optional).** Open a picture. Settei shows it right away without running a model.
   Click **Split layers…** to choose the i-See-through model folder, then **Run split** when you
   want up to 24 labelled layers on your CPU in about 3 s. Skip it to build layers by hand.
   Pictures with a plain one-colour background (most JPEGs) get the background cut first.
2. **Fix.** Every visible pixel belongs to one layer. Click a part and Segment Anything
   outlines it; press Enter to move it to the active layer. Or paint with the brush. Make new
   layers for parts the model has no label for (tail, cape, ponytail).
3. **Export.** Cleanup moves outlines with their parts, fills holes, and paints a little under
   each layer so parts can move. Settei writes `layers.psd`, a zip of PNGs, and a report page.
4. **Hidden parts (optional).** Nano Banana Pro (on fal.ai, paid) paints what is hidden, such
   as hair behind the head. Settei only takes the hidden pixels from it, so the visible art
   stays yours.

## Stack

- **Rust** 1.99.1, pinned in `rust-toolchain.toml`.
- **[Rune](https://github.com/anomalyco/rune)** for the window and UI (GPU drawn, native file
  dialogs, keychain access).
- **[ONNX Runtime](https://onnxruntime.ai)** 1.31 through the `ort` crate, on the CPU, inside
  the app. `ort` downloads the runtime library at build time.
- `image` for PNG, JPEG and WebP, `zip` for the layer archive, `ureq` for fal.ai, and a
  small PSD writer of its own.
- Python is not needed to run Settei. The old Python engine in `engine/` is only the reference
  for the parity tests.

## Supported models

On first launch, click **Download models…** on the Welcome screen (or **Download…** in
**Settings** or the **Split into layers** panel). Settei shows each model's Hugging Face
source and licence terms for confirmation, downloads the pinned revision straight into
Settei's app settings folder, checks every model weight file against its SHA-256 hash, and
activates it automatically.

You can also download models yourself and open **Settings → Models → Choose folder…** for
each kind. Settei looks for `.onnx` files by name in that folder and one level down, and
checks each model's inputs and outputs when it loads it, so a wrong file gets a clear error
instead of a crash.

| Kind | What Settei looks for | Where to get it |
| --- | --- | --- |
| Layer split (optional) | i-See-through ONNX export: one file each with `body`, `head` and `refiner` in its name. Body and head take a `src` input, the refiner a `tile_in` input. | [Takenoko12345678/i-See-through](https://huggingface.co/Takenoko12345678/i-See-through) on Hugging Face |
| Click to select (required) | Segment Anything 2.1 ONNX export: one file with `encoder` and one with `decoder` in its name. The encoder takes `image`; the decoder takes `image_embed`, `high_res_feats_0/1`, `point_coords`, `point_labels`, `mask_input` and `has_mask_input`. | [vietanhdev/segment-anything-2.1-onnx-models](https://huggingface.co/vietanhdev/segment-anything-2.1-onnx-models) on Hugging Face |
| Hidden parts (optional) | Nano Banana Pro on fal.ai. Paste a fal.ai key in Settings; Settei keeps it in the system keychain, or reads `FAL_KEY`. | [fal.ai](https://fal.ai/models/fal-ai/nano-banana-pro/edit) |

Settei is tested with i-See-through v0.1.0 and Segment Anything 2.1 Hiera-Tiny (about 300 MB
together). The bigger Segment Anything 2.1 sizes use the same inputs and outputs, so they
should work too, only slower. Other exports work if they keep the same inputs and outputs.

Before you choose a folder, Settei uses `models/i-see-through` and `models/sam21-tiny` in this
repository, or the same subfolders of `SETTEI_MODELS`. Your choice is saved in
`settings.json` in the app's settings folder (`~/Library/Application Support/Settei` on macOS,
`%APPDATA%\Settei` on Windows, `~/.config/settei` on Linux).

## Build and run

You need macOS, Windows or Linux and [Rust](https://rustup.rs). The pinned toolchain installs
itself on the first build.

```sh
git clone https://github.com/jalbarrang/settei
cd settei
cargo run --release --bin settei
```

The first build takes a few minutes. On launch, click **Download models…** to fetch the
default models with one click, or choose existing model folders in Settings.

```sh
cargo test                   # unit, UI, parity and comment-lint tests
cargo test -- --ignored      # split, select and export with the real models (~1 min)
cargo clippy --workspace --all-targets
cargo lint-comments          # fails if any Rust source contains a comment
```

The Rust code has no comments; explanations live in `docs/`. Clippy runs with extra lints
in the workspace `Cargo.toml` and `clippy.toml`, modelled on
[anti-slop](https://github.com/dmmulroy/anti-slop): no unsafe code, no `Any` or untyped JSON,
typed structs instead of long argument lists or many bool flags, no `unwrap` outside tests,
and no placeholder names like `data` or `info`.

## Folder structure

```
settei/
├── Cargo.toml              workspace, lints, Rune pin and its [patch.crates-io] list
├── clippy.toml             lint settings: banned types and names, argument limits
├── rust-toolchain.toml     the Rust version Rune pins
├── .cargo/config.toml      cargo aliases, including the comment linter
├── app/                    the desktop app (Rust, Rune)
│   └── src/
│       ├── main.rs         entry point, keyboard shortcuts, headless scenes, tests
│       ├── state.rs        app state and every action the UI can take
│       ├── config.rs       saved settings: the model folders
│       ├── doc.rs          the document: layers, owner map, brush, undo, load/save
│       ├── render.rs       draws the canvas image (picture tinted by layer)
│       ├── engine.rs       the worker thread that runs settei-core
│       └── ui/             one file per screen area
├── core/                   settei-core: models and image work (Rust, ONNX Runtime)
│   ├── src/                one module per job, listed in docs/engine.md
│   └── tests/              parity tests against the Python reference, model and input checks
├── engine/                 the original Python engine, the reference for parity tests
├── tools/
│   ├── comment-lint/       Rust comment linter used by `cargo lint-comments`
│   └── parity/             scripts that write the Python reference results
├── docs/                   all other documentation
└── models/                 default model folder for development (not in git)
```

The app owns everything interactive (painting, selection display, undo, layout) so it stays
instant. `settei-core` owns the models and image work and runs on a worker thread, so long
jobs never block the window.

## Documentation

- [Architecture](docs/architecture.md): modules, document model, rendering, state and actions.
- [Controls](docs/controls.md): every mouse and keyboard shortcut.
- [Engine](docs/engine.md): the model worker, the `settei-core` modules, export cleanup and Nano Banana fill.
- [Project format](docs/project-format.md): what a `.settei` project file contains and how it is saved.
- [Development](docs/development.md): tests, parity checks, environment variables and toolchain pins.
- [Comment policy](docs/comment-policy.md): no comments in Rust code, and the linter that enforces it.

## Licences and privacy

- Settei's code is under the [MIT licence](LICENSE). Rune is MIT.
- The models are not part of Settei and keep their own licences. i-See-through uses the
  Open RAIL++-M and Open RAIL-M use restrictions inherited from See-through: read its model
  card before you use or share it. The Segment Anything 2.1 export is Apache 2.0.
- When you use Nano Banana, the picture around each chosen layer goes to fal.ai and Google.
  Settei asks fal not to keep it in the request history (`sync_mode`). Nothing else leaves
  your computer.
