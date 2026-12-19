# Project format

A Settei project is one `.settei` file: a zip archive such as `teio.settei` holding the
picture, its layers and optional split output. Opening `teio.png` shows the picture without
creating a project. The first manual save asks where to put the project file, like
Photoshop's Save As, and writes `teio.settei` with the picture and no layers yet. If a
`teio.settei` file or legacy `teio.settei/` folder already sits beside the picture, opening
the picture or the project directly opens it. Edits stay in memory until you save. Running
the optional layer split rewrites the project with the model layers.

```
teio.settei (zip archive)
├── settei.json     layers (id, name, colour, locked, translucent, opacity), back to front
├── source.png      the picture at the model's size (straight-alpha RGBA)
├── owner.png       which opaque layer owns each pixel (layer id + 1, 0 = nobody)
├── masks/          8-bit alpha masks (<id>.png) for translucent layers (only when present)
└── split/          raw i-See-through output (only after Run split)
```

Legacy project folders with the same `settei.json`, `source.png`, `owner.png` and `split/`
files still open and save in place. Derived output is not stored in the archive: for a
`.settei` file, export writes `teio.export/` next to the project and hidden-part painting
writes `teio.filled/` next to it. Folder projects keep writing `export/` and `filled/`
inside their folder.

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
      {"id": 0, "name": "back hair", "colour": "#e6194b", "locked": false, "translucent": false, "opacity": 100}
    ]
  }
  ```

  `layers` is ordered back to front. `id` is a `u16` layer id; `next_id` is the next unused
  id. `colour` is `#rrggbb`, the tint used for that layer in the editor. `locked` is optional
  (defaults to `false`); a locked layer rejects pixel edits and deletion. `translucent`
  (defaults to `false`) marks a soft/translucent overlay layer whose pixels live in
  `masks/<id>.png` instead of `owner.png`, so it sits over normal layers without stealing
  their pixel ownership. `opacity` (0–100, defaults to `100`) scales a translucent layer's
  rendered and exported alpha. The Rust side reads and writes `settei.json`, `owner.png` and
  `masks/`; `settei-core` writes the remaining files.

- **`source.png`** is the picture at the model's canvas size in straight-alpha RGBA. A
  pixel is visible when its alpha is above `VISIBLE_ALPHA_THRESHOLD` (128), matching
  `settei_core::project::VISIBLE_ALPHA`.

- **`owner.png`** is an 8-bit grayscale image the same size as `source.png`. Each byte is
  layer id + 1 for the owning opaque layer, or 0 for no layer. The Rust document uses `-1`
  (`NO_LAYER`) internally for "nobody owns this pixel". Only visible pixels are ever owned.

- **`masks/<id>.png`** (only for layers with `"translucent": true`) is an 8-bit grayscale
  image the same size as `source.png` storing per-pixel mask alpha (`0`–`255`). At export,
  this mask is multiplied by `opacity / 100` to form the layer's effective alpha.

- **`split/`** is the raw i-See-through output, made when the optional layer split runs, kept
  so export can rebuild layer images:
  `layers.json` (the non-empty layers, back to front), `src_img.png` (the model canvas) and
  `layers/<tag>.png`. Projects made by the old Python engine keep the same `layers.json`
  next to a `layers.zip`; `settei-core` reads both.

- **`export/`** (in the working copy; published as `<project name>.export/` beside a
  `.settei` file, or inside a legacy folder project) contains cleaned `layers.psd`,
  `layers.zip`, `layers.json`, and `report/`
  (`index.html` with one tile per layer, `tiles/` and `report.json`). The sidebar shows layer
  count, hole pixels and off-colour pixels from the export result and can reveal the PSD or
  open the report page.

- **`filled/`** (published as `<project name>.filled/` beside a `.settei` file, or inside a
  legacy folder project) is an export folder with hidden parts painted by Nano Banana, when
  that optional step runs. `filled/nb/` keeps each request (`<tag>-in.png`), answer
  (`<tag>-out.png`), lined-up answer (`<tag>-aligned.png`) and the paid answer cache.

## Loading and saving

`Doc::open_picture` loads a picture with no project file and no layers. `Doc::open` opens an
existing `.settei` archive or a legacy project folder, reads `settei.json`, `source.png`
and `owner.png`, and rejects a project whose files disagree on dimensions. For an archive,
the app unpacks `settei.json`, `source.png`, `owner.png` and `split/` into a temporary
working folder under `settei-workspaces/<stem>-<hash>` in the OS temp folder so the editor
and engine keep working on plain files; opening an archive unpacks into a fresh working
folder and ignores any other paths in the zip. `Doc::save` writes `owner.png` and
`settei.json` (and `source.png` when the working copy has none) through temporary files
(`.source.png.tmp`, `.owner.png.tmp` and `.settei.json.tmp`), then repacks the working copy
into a temporary `.<name>.tmp` zip and renames it over the project file, so a crash never
leaves a half-written file. Saving a legacy folder writes only those files inside it, so
folders stay folders. `Doc::save_archive_to` (first save and Save As) writes a fresh working
folder for the destination archive, copies an existing `split/` folder with the project, and
repacks the archive; Save As from an open archive reuses its working folder and leaves any
other folder untouched.

The app records edits with `has_unsaved_changes` and never saves by itself. Save
(`Cmd+S`), Save As (`Cmd+Shift+S`), the toolbar Save buttons, Export and Paint hidden parts
write the project when asked. A document with no project asks for a file with a native save
dialog on its first save, defaulting to `<picture name>.settei` in the picture's folder, and
appends `.settei` when the chosen name has no extension. Opening another picture or project
while the current document has unsaved work asks whether to Save, Don't Save or Cancel
first. Running the split on an archive project repacks the archive with the new `split/`
output when it finishes; Export and Paint hidden parts repack the project first (needed for
the owner map) and copy their `export/` or `filled/` folder beside the archive as
`<project name>.export/` or `<project name>.filled/`.

## Ownership and export

Painting and selecting only change the owner map. At export `settei-core` turns the owner map
into layer images (`core/src/project.rs`): each model layer keeps its hidden
paint but loses pixels it showed and no longer owns, and pixels now owned by a layer in
front are cleared. Cleanup moves outlines with their parts, fills holes, and underpaints so
parts can move. Visible pixels with no owner are given to a look-alike neighbour during
export. The red unowned overlay and the sidebar warning at edit time are how the app shows
those pixels before export.
