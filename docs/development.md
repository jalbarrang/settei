# Development

## Toolchain and workspace pins

- Rust is pinned to channel `1.99.1` in `rust-toolchain.toml`. Rune is a pre-release:
  Rune pins this toolchain, so bump both together.
- Every Rune dependency line in `Cargo.toml` must use the same git URL and `rev`, and the
  `[patch.crates-io]` list for `wgpu`, `wgpu-hal` and `naga` must match Rune's own root
  `Cargo.toml` at that revision.
- `[profile.dev.package."*"] opt-level = 2` and the same for `settei-core` keep pixel loops,
  the models and Rune fast in debug builds.
- `ort` is pinned to `=2.0.0-rc.15`. It downloads the ONNX Runtime library for your platform
  at build time.
- Only the parity scripts need Python: they run the old engine in `engine/` with
  [uv](https://docs.astral.sh/uv/) to write reference results.
- Put the models in `models/i-see-through` and `models/sam21-tiny` for development; the README
  lists where to download them. The app tests use these folders.
- Lints: `[workspace.lints]` in `Cargo.toml` and `clippy.toml`. Integration test files allow
  `unwrap` with a file-level `#![allow]`, because `allow-unwrap-in-tests` only covers `#[test]`
  functions, not test helpers.

## Commands

```sh
cargo run                 # run the desktop app
cargo run --release       # release build
cargo test                # unit, UI, parity and comment-lint tests
cargo test -- --ignored   # split, select and export with the real models (~1 min)
cargo lint-comments       # check Rust sources for comments
```

The linter also runs as part of `cargo test --workspace` through the
`workspace_rust_sources_have_no_comments` test in `tools/comment-lint`.

## Environment variables

| Variable | Purpose |
| --- | --- |
| `SETTEI_PROJECT` | Project file or legacy project folder used by the headless `editor` scene. |
| `SETTEI_NO_ENGINE` | Set to any value to skip starting the engine worker (for snapshots and UI-only runs). |
| `SETTEI_FIXTURE` | Fixture project for UI tests; defaults to `/tmp/settei-fixture/teio.settei`. |
| `SETTEI_MODELS` | Default model directory when no folder is chosen in Settings; defaults to `models/` in the workspace. |
| `SETTEI_SETTINGS_DIR` | Folder for `settings.json`; defaults to the platform's app settings folder. |
| `SETTEI_PARITY` | Folder with the Python reference results for the parity tests; defaults to `/tmp/settei-parity`. |
| `FAL_KEY` / `FAL_API_KEY` | fal.ai key fallback when the keychain has no saved key. |

## Headless snapshots

The `editor` scene opens the project in `SETTEI_PROJECT` and marks Segment Anything ready
without starting the engine:

```sh
SETTEI_NO_ENGINE=1 SETTEI_PROJECT=<dir> cargo run -- --snap out.png --scene editor
```

The `welcome` scene is also available. `cargo run -p settei -- --snap out.png --scene editor`
is equivalent.

## Tests

- `app/src/doc.rs` tests cover the document model: painting only visible pixels, erase
  leaving other layers alone, gap-free fast strokes, undo restoring pixels and layers, layer
  restacking stopping at the ends, opening a picture without creating a project, creating
  one `.settei` archive on the first `save_archive_to` (with `split/` included and derived
  `export/`/`filled/` excluded), Save As carrying the `split/` folder to the new archive,
  and legacy project folders still opening and saving in place. Its 4x4 fixture has the left
  half visible, the right half transparent, and layer 0 owning everything visible.
- `app/src/main.rs` UI tests run on a copy of a fixture project without an engine. The
  fixture is any project made by Settei at `SETTEI_FIXTURE` (default
  `/tmp/settei-fixture/teio.settei`), made by opening a picture in Settei once. If the fixture is
  missing, tests print a skip message and return. Tests cover opening/fitting, brush strokes
  staying unsaved until Save and undoing as one edit, right-click layer picking, and zoom
  keeping the picture point under the pointer. Opening a picture does not create a project,
  opening a `.settei` file or a picture next to one opens the archive project, and opening
  another item while the current document needs saving prompts first and saves before
  switching. The window point helper maps picture pixel coordinates to window coordinates
  using the canvas position, viewport size, pan and zoom.
- `engine_integration_tests` are ignored by default. With `cargo test -- --ignored`,
  `split_a_picture_into_a_new_project` opens the fixture's source picture as a new picture,
  saves it as a chosen `.settei` project file and checks the new archive project;
  `open_select_assign_and_export` opens the fixture, creates a new
  "ponytail" layer, clicks the middle pixel owned by "back hair", assigns the selection,
  exports, and checks the PSD, hole count and layer names. Both use the real models.
- `tools/comment-lint` tests the lexer (line, block, doc and nested block comments; comment
  markers inside strings, raw strings, byte strings and char literals are not comments) and
  scans the whole workspace for Rust comments.

## Parity with the Python engine

`settei-core` is a port of the Python engine in `engine/`. The tests in `core/tests/` compare
the two on real data. Each test reads reference results that a script in `tools/parity/`
writes, and skips with a message when they are missing.

```sh
P=/tmp/settei-parity
uv run --project engine python -I tools/parity/resize_vectors.py $P
uv run --project engine python -I tools/parity/split_vectors.py /tmp/settei-fixture/teio.settei $P
uv run --project engine python -I tools/parity/sam_vectors.py /tmp/settei-fixture/teio.settei $P
uv run --project engine python -I tools/parity/inpaint_vectors.py $P
uv run --project engine python -I tools/parity/export_vectors.py /tmp/settei-fixture/teio.settei $P
uv run --project engine python -I tools/parity/align_vectors.py LAYERS_DIR NB_DIR $P "back hair" topwear
cargo test -p settei-core --release -- --include-ignored --nocapture
```

`inpaint_vectors.py` needs `split_vectors.py` first. `align_vectors.py` uses a layer folder
and the `nb/<tag>-out.png` answers from an earlier paid Nano Banana run, so it makes no new
fal.ai call; `fill_parity.rs` looks for the Symboli Rudolf run in `../out/layers/`.

| Test | Compares | Result on Tokai Teio / Symboli Rudolf |
| --- | --- | --- |
| `resize_parity` | `resample.rs` with Pillow 13 (box, bilinear, Lanczos, RGBA and float) | byte-exact |
| `split_parity` | the model canvas, then all 19 layers with i-See-through | canvas byte-exact; 540 of about 290,000 solid pixels differ (ONNX Runtime 1.31 in Rust, 1.32 in Python) |
| `sam_parity` | OpenCV's resize, then 6 clicks with the Python engine | resize within 1 level; masks overlap 99.8% to 99.98% |
| `inpaint_parity` | `inpaint.rs` with OpenCV 5.1 `cv2.inpaint` (Telea) | byte-exact |
| `export_parity` | a full export with a new layer, with `project.export` | all 20 layers pixel-exact, same report numbers |
| `align_parity` | `align.rs` with the SIFT line-up | as close to the visible art as SIFT, or closer |
| `fill_parity` | the fill with saved answers, with the Python fill | back hair within 2.6%, topwear within 0.1% |

Exact matches depend on small details: Pillow runs the vertical pass first when the height
shrinks more than twice as much as the width; OpenCV 5.1 adds 0.5 before rounding in Telea
and its macOS arm64 build fuses multiply-adds, which `inpaint.rs` copies with `mul_add`.

## Comment policy and linter

Rust code contains no comments at all: no `//`, `///`, `//!`, or `/* */`. Code must be
self-documenting through names, types, enums, constants and small functions. Documentation
lives in `docs/`, not in the source. See [Comment policy](comment-policy.md).

The linter is `tools/comment-lint`:

- `cargo lint-comments` builds and runs `settei-comment-lint` against the workspace root.
- It uses `rustc_lexer` to tokenize every `.rs` file (skipping `target/`, `.git/`,
  `node_modules/`, `.venv/` and `__pycache__/`) and reports any `LineComment` or
  `BlockComment` token as `path:line:column: remove this line/block comment`.
- Pass paths after the alias to scan specific files or directories:
  `cargo lint-comments app/src tools/comment-lint/src`.
- Exit status is non-zero when any comment is found, so it works in scripts and CI.
- `cargo test --workspace` also runs the workspace scan test.
