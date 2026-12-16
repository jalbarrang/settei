# Comment policy

## Rule

Rust source files in this repository contain no comments. That includes line comments
(`//`), doc comments (`///`, `//!`), and block comments (`/* ... */`, including nested
blocks).

Code must be self-documenting. Prose documentation lives in `docs/`.

## Why

Comments duplicate intent that code can express, go stale when the code changes, and hide
unclear names or awkward control flow. The documents in `docs/` are reviewed and maintained
as the single home for architecture, controls, protocols and formats. This was applied to
the existing Rust code: every explanatory comment was removed, names and types were made
clearer, and the knowledge was moved here.

## What to do instead

- Rename values and methods until their purpose is obvious (`brush_radius`, `owner_by_pixel`,
  `record_undo_snapshot`, `move_layer_in_stack`).
- Use enums instead of boolean flags whose meaning at the call site is unclear
  (`BrushMode::Paint` / `BrushMode::Erase`, `SelectionChange::Replace` / `Add` / `Remove`,
  `LayerStackDirection::TowardFront` / `TowardBack`).
- Use small structs and newtypes for structured values (`PixelRect`, `SelectionPiece`,
  `ActiveStroke`, `ExportInfo`).
- Extract named constants for magic numbers (`VISIBLE_ALPHA_THRESHOLD`,
  `UNDO_HISTORY_LIMIT`, `MAX_CLICK_MOVEMENT_POINTS`, `CHECKERBOARD_CELL_SIZE`).
- Extract helper functions so the code reads like the explanation (`replace_file_atomically`,
  `process_engine_replies`, `rebuild_selection_mask`, `wait_until`).
- Keep tests descriptive: test names and assertion messages state the expected behavior.
- If behavior needs a paragraph, write it in `docs/` and link it from `docs/README.md`.

## Enforcement

`tools/comment-lint` is a workspace member and cargo alias:

```sh
cargo lint-comments
```

It tokenizes every `.rs` file with `rustc_lexer`, so comment markers inside string literals,
raw strings, byte strings and char literals are not false positives. It reports each comment
location and exits non-zero. Pass explicit paths to scan a subset:

```sh
cargo lint-comments app/src tools/comment-lint/src
```

The same scan runs as the `workspace_rust_sources_have_no_comments` test, so
`cargo test --workspace` fails if any Rust comment is added. Directories `target/`, `.git/`,
`node_modules/`, `.venv/` and `__pycache__/` are skipped.

Configuration files (`Cargo.toml`, `rust-toolchain.toml`) also follow the no-comment rule;
their explanations live in [Development](development.md).
