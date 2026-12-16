# Peel

A desktop app that splits one anime-style illustration into editable layers (hair, face,
clothes…) and lets you fix the split by clicking and painting, then exports a PSD.
Optionally, Nano Banana paints the parts hidden behind other layers.

It is for people who rig characters (Live2D, Spine, puppet animation) or edit
illustrations, and want a layered file without cutting every part by hand.

## How it works

1. **Split.** Open a picture. [i-See-through](https://github.com/atemoyacode-sudo/i-See-through)
   splits it into up to 24 labelled layers on your CPU, in about 3 s.
2. **Fix.** Every visible pixel belongs to one layer. Click a part, and Segment Anything
   outlines it; press Enter to move it to the active layer. Or paint with the brush. Make new
   layers for parts the model has no label for (tail, cape, ponytail).
3. **Export.** Cleanup moves outlines with their parts, fills holes, and paints a little under
   each layer so parts can move. It writes `layers.psd`, a zip of PNGs, and a report.
4. **Hidden parts (optional).** Nano Banana Pro (fal.ai, paid) paints what is hidden, such as
   hair behind the head. Only hidden pixels are taken from it, so the visible art stays yours.

## Run it

Needs macOS, Windows or Linux and [Rust](https://rustup.rs) (the pinned toolchain installs
itself).

```sh
scripts/fetch-models.sh
cargo run --release
```

To turn on Nano Banana, open Settings and paste a fal.ai key. It is kept in the system
keychain, or Peel reads `FAL_KEY` from the environment.

## Documentation

All documentation lives in this folder:

- [Architecture](architecture.md): modules, document model, rendering, state and actions.
- [Controls](controls.md): every mouse and keyboard shortcut.
- [Engine](engine.md): the model worker, the `peel-core` modules, export cleanup and Nano Banana fill.
- [Project format](project-format.md): what a `.peel` folder contains and how it is saved.
- [Development](development.md): build, test, parity checks, environment variables and toolchain pins.
- [Comment policy](comment-policy.md): no comments in Rust code, and the linter that enforces it.

## Folder structure

```
peel/
├── Cargo.toml              workspace, Rune pin and its [patch.crates-io] list
├── rust-toolchain.toml     the Rust version Rune pins
├── .cargo/config.toml      cargo aliases, including the comment linter
├── app/                    the desktop app (Rust, Rune)
│   └── src/
│       ├── main.rs         entry point, keyboard shortcuts, headless scenes, tests
│       ├── state.rs        app state and every action the UI can take
│       ├── doc.rs          the document: layers, owner map, brush, undo, load/save
│       ├── render.rs       draws the canvas image (picture tinted by layer)
│       ├── engine.rs       the worker thread that runs peel-core
│       └── ui/             one file per screen area
│           ├── welcome.rs  first screen and model status
│           ├── toolbar.rs  tools, size, view, zoom, undo, export
│           ├── canvas.rs   picture, pointer and gesture handling
│           ├── sidebar.rs  layers, export results, Nano Banana
│           ├── status.rs   help, progress and errors
│           └── settings.rs fal.ai key
├── core/                   peel-core: models and image work (Rust, ONNX Runtime)
│   ├── src/                one module per job, listed in engine.md
│   └── tests/              parity tests against the Python reference
├── engine/                 the original Python engine, kept as the reference for parity tests
├── tools/
│   ├── comment-lint/       Rust comment linter used by `cargo lint-comments`
│   └── parity/             scripts that write the Python reference results
├── docs/                   all project documentation
├── models/                 downloaded by scripts/fetch-models.sh (not in git)
└── scripts/
    └── fetch-models.sh     download and verify the models
```

The app owns everything interactive (painting, selection display, undo, layout) so it
stays instant. `peel-core` owns the models and image processing, and runs on a worker thread
so long jobs never block the window.

## A project

Opening `teio.png` creates `teio.peel/` next to it. Opening the picture again, or the folder,
reopens it. Edits save as you go. See [Project format](project-format.md) for the full layout.

## Tests

```sh
cargo test                   # unit, UI and comment-lint tests
cargo test -- --ignored      # whole flow with the real models
cargo lint-comments          # fails if any Rust source contains a comment
```

The fixture is any project made by Peel, at `PEEL_FIXTURE` (default `/tmp/peel-fixture/teio.peel`).
Headless snapshots: `PEEL_NO_ENGINE=1 PEEL_PROJECT=<dir> cargo run -- --snap out.png --scene editor`.

## Licences and privacy

- Peel's code: Apache 2.0. Rune: MIT.
- i-See-through models: Open RAIL++-M and Open RAIL-M use restrictions, inherited from
  See-through. Read `models/i-see-through/MODEL_CARD.md` and `NOTICE` before you use or share them.
- Segment Anything 2.1 ONNX export: Apache 2.0.
- Everything runs on your computer, except Nano Banana: when you use it, the picture around
  each chosen layer is sent to fal.ai and Google. Peel asks fal not to keep it in the request
  history (`sync_mode`).
