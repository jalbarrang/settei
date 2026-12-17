# Project format

A Settei project is a folder next to the source picture: opening `teio.png` creates
`teio.settei/` beside it the first time, with the picture and no layers yet. Opening the
picture again, or opening the folder directly, reopens the existing project. Edits save as
you go. Running the optional layer split rewrites the project with the model layers.

```
teio.settei/
├── settei.json     layers (id, name, colour, locked), back to front
├── source.png    the picture at the model's size (straight-alpha RGBA)
├── owner.png     which layer owns each pixel (layer id + 1, 0 = nobody)
├── split/        raw i-See-through output (only after Run split)
├── export/       layers.psd, layers.zip, layers.json, report/
└── filled/       export/ with hidden parts painted (optional)
```

## Files

- **`settei.json`** has this schema:

  ```json
  {
    "version": 1,
    "image": "/path/to/source.png",
    "width": 1024,
    "height": 1024,
    "next_id": 7,
    "layers": [
      {"id": 0, "name": "back hair", "colour": "#e6194b", "locked": false}
    ]
  }
  ```

  `layers` is ordered back to front. `id` is a `u16` layer id; `next_id` is the next unused
  id. `colour` is `#rrggbb`, the tint used for that layer in the editor. `locked` is optional
  (defaults to `false`); a locked layer rejects pixel edits and deletion. The Rust side reads
  and writes `settei.json` and `owner.png`; `settei-core` writes the remaining files.

- **`source.png`** is the picture at the model's canvas size in straight-alpha RGBA. A
  pixel is visible when its alpha is above `VISIBLE_ALPHA_THRESHOLD` (128), matching
  `settei_core::project::VISIBLE_ALPHA`.

- **`owner.png`** is an 8-bit grayscale image the same size as `source.png`. Each byte is
  layer id + 1 for the owning layer, or 0 for no layer. The Rust document uses `-1`
  (`NO_LAYER`) internally for "nobody owns this pixel". Only visible pixels are ever owned.

- **`split/`** is the raw i-See-through output, made when the optional layer split runs, kept
  so export can rebuild layer images:
  `layers.json` (the non-empty layers, back to front), `src_img.png` (the model canvas) and
  `layers/<tag>.png`. Projects made by the old Python engine keep the same `layers.json`
  next to a `layers.zip`; `settei-core` reads both.

- **`export/`** contains cleaned `layers.psd`, `layers.zip`, `layers.json`, and `report/`
  (`index.html` with one tile per layer, `tiles/` and `report.json`). The sidebar shows layer
  count, hole pixels and off-colour pixels from the export result and can reveal the PSD or
  open the report page.

- **`filled/`** is an export folder with hidden parts painted by Nano Banana, when that
  optional step runs. `filled/nb/` keeps each request (`<tag>-in.png`), answer
  (`<tag>-out.png`), lined-up answer (`<tag>-aligned.png`) and the paid answer cache.

## Loading and saving

`Doc::open` reads `settei.json`, `source.png` and `owner.png` and rejects a project whose
files disagree on dimensions. `Doc::save` writes both files through temporary files
(`.owner.png.tmp` and `.settei.json.tmp`) and renames them into place, so a crash never
leaves a half-written file.

The app records unsaved edits with `has_unsaved_changes`. It saves on brush release, after
selection assignment, layer edits, undo, export, and before opening another project.

## Ownership and export

Painting and selecting only change the owner map. At export `settei-core` turns the owner map
into layer images (`core/src/project.rs`): each model layer keeps its hidden
paint but loses pixels it showed and no longer owns, and pixels now owned by a layer in
front are cleared. Cleanup moves outlines with their parts, fills holes, and underpaints so
parts can move. Visible pixels with no owner are given to a look-alike neighbour during
export. The red unowned overlay and the sidebar warning at edit time are how the app shows
those pixels before export.
