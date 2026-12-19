# Architecture

Settei has two halves. The desktop app in `app/` is written in Rust with Rune and owns
everything interactive: painting, selection display, undo, layout and input. The
`settei-core` crate in `core/` owns the models and image processing; the app runs it on one
worker thread and talks to it with typed requests (see [Engine](engine.md)).

## Rust modules

| Path | Responsibility |
| --- | --- |
| `app/src/main.rs` | Entry point, keyboard shortcuts, headless scenes, UI and engine tests. |
| `app/src/state.rs` | All app state and every action the UI can take. Views only read state and call these actions. |
| `app/src/doc.rs` | The editable document: picture, layers, owner map, brush, undo, project load/save. |
| `app/src/render.rs` | Draws the canvas image from the document and the current view/look. |
| `app/src/config.rs` | The saved model folders (`settings.json`) and their defaults. |
| `app/src/engine.rs` | Runs `settei-core` on a worker thread: typed requests in, progress and results out. |
| `app/src/ui/mod.rs` | Shared view shell and reusable widget builders. One file per screen area. |
| `app/src/ui/welcome.rs` | First screen: what Settei does, open button, model and engine status. |
| `app/src/ui/toolbar.rs` | Toolbar under the title bar: open, split layers, tools, brush size, view, zoom, undo, settings, export. |
| `app/src/ui/split.rs` | Optional Split into layers panel: model folder chooser, check status, Skip and Run split. |
| `app/src/ui/canvas.rs` | Picture display, pointer and gesture handling. |
| `app/src/ui/sidebar.rs` | Right panel: layer list with buttons, export results, optional Nano Banana step. |
| `app/src/ui/status.rs` | Bottom line: errors first, then progress, then pointer info and tool help. |
| `app/src/ui/settings.rs` | Settings sheet: a model folder per kind with Download and Choose folder controls, check status, and the fal.ai key (kept in the system keychain). |
| `app/src/ui/download.rs` | Model licence confirmation modal and reusable live download progress/cancel banner. |

The Rust code follows the [comment policy](comment-policy.md): it has no comments, and
intent is expressed through names, types and structure. This folder is the documentation.

## Document model

A `Doc` holds the picture as straight-alpha RGBA (`source_rgba`), one layer id per pixel
(`owner_by_pixel`), the layers ordered back to front, an optional working folder (`dir`),
and an optional `.settei` archive path (`project_file`). A document opened from a picture
has neither until its first manual save. Archive projects keep their editable files in a
temporary working folder while `project_file` points at the single `.settei` file; legacy
folder projects have `dir` pointing at the folder and no `project_file`. Each layer stores
an id, a name and a `#rrggbb` colour used to tint it in the editor.

- `owner_by_pixel` contains a layer id for owned pixels and `NO_LAYER` (`-1`, serialized as
  `0` in `owner.png`) for unowned pixels.
- A pixel is visible when its source alpha is above `VISIBLE_ALPHA_THRESHOLD` (`128`), which
  matches `settei_core::project::VISIBLE_ALPHA`.
- Painting and selecting only change the owner map. Export turns that map into layer
  images at export.
- Only visible pixels are ever owned. Visible pixels with no owner are shown in red in the
  editor; export gives them to a look-alike neighbour.
- `layer_pixel_counts()` reports owned pixel counts indexed by layer id.
- `layer_at_pixel(x, y)` resolves a picture pixel to its owning layer, ignoring out-of-bounds
  coordinates.
- `record_undo_snapshot()` is called before every edit. The document keeps up to
  `UNDO_HISTORY_LIMIT` (40) snapshots, each copying the owner map and layer list. `undo()`
  restores the latest snapshot.
- `has_unsaved_changes` marks edits since the last successful save. `needs_save()` is true
  while there are unsaved edits or no working folder yet.
- `open_picture(path)` loads a picture into a document with no working folder, no layers
  and an all-`NO_LAYER` owner map. `engine_image_path()` returns `source.png` inside an
  existing working folder, or the original picture path for an unsaved document.
  `suggested_project_name()` and `suggested_project_folder()` give the Save dialog its
  default name and location, preferring the archive file when there is one.
- `is_project(path)` accepts `.settei` archive files and legacy project folders containing
  `settei.json`.

### Brush

`Doc::brush` paints a round brush from `from` to `to` in image pixels, stamping along the
segment so fast strokes leave no gaps. On opaque layers, `BrushMode::Paint` assigns visible
pixels to the target layer and `BrushMode::Erase` only unowns pixels that already belong to
that layer. On translucent layers, `Doc::begin_soft_stroke` and `Doc::soft_brush` track
per-stroke maximum radial falloff (cubic smoothstep from `brush_hardness` to the radius) and
apply `brush_opacity` over the pre-stroke mask with Porter-Duff blending, so a single stroke
feathers smoothly without stamp buildup and never alters `owner_by_pixel`. Both return the
bounding rectangle of the changed region, or `None` when nothing was touched.

### Selection

Segment Anything answers a click with a mask, delivered as a file and read into a
`SelectionPiece`. Each piece records its click position, whether it adds to or removes from
the selection, its pick index, and one mask flag per pixel. `rebuild_selection_mask()`
applies pieces in order, then masks out non-visible pixels. A plain click replaces the
selection; Shift adds a piece; Alt removes one. `assign_selection_to_active_layer()` moves
selected visible pixels to the active layer.

### Layers

- `add_empty_layer(name, above)` creates a new empty layer just in front of `above`, or at
  the front when `above` is `None`, and returns its id. Colours come from a 20-colour palette
  by layer id.
- `rename_layer` changes a layer's name and records undo only when the name actually changes.
- `delete_layer` removes the layer and makes its pixels unowned.
- `move_layer_in_stack(id, direction)` moves a layer one step toward the front or the back,
  stopping at the ends.

### Project persistence

`Doc::open(path)` reads a legacy project folder directly, or unpacks a `.settei` zip archive
(`settei.json`, `source.png`, `owner.png` and `split/`) into a fresh working folder under
`settei-workspaces/<stem>-<hash>` in the OS temp folder before reading it. Extraction
rejects unsafe paths and ignores entries other than those project files. `Doc::save` writes
`owner.png`, `settei.json` and (when missing) `source.png` through temporary files in the
working folder; for an archive project it then writes a temporary `.<name>.tmp` zip and
renames it over `project_file`, so a crash never leaves a half-written file. `Doc::save` on
a legacy folder writes the same files inside the folder and keeps it a folder.
`Doc::save_archive_to` writes a fresh working folder for the destination, copies an existing
`split/` folder when coming from a picture or legacy folder, packs the archive and records
`project_file`; Save As from an archive reuses its working folder. Archives never contain
derived `export/` or `filled/` folders. See [Project format](project-format.md) for the file
schema and the manual save flow.

## Rendering and view

`render::render_region` paints a `PixelRect` `[x0, y0, x1, y1)` into an opaque RGBA buffer
the size of the picture. Coordinates are half-open. The picture is drawn over a checkerboard
with 8-pixel cells in two light greys, blending source RGB by source alpha.

`RenderLook` controls the tint:

| View | Meaning |
| --- | --- |
| `AllLayers` | Every visible pixel tinted with the colour of the layer that owns it. |
| `ActiveLayer` | The active layer tinted with its colour; other layers dimmed toward the checkerboard. |
| `PictureOnly` | The picture as it is, without ownership tinting. |

In all tinted views, unowned visible pixels tint red (`UNOWNED_PIXEL_TINT`) once the document
has at least one layer, so a freshly opened, unsplit picture shows as it is. Translucent
layers blend their tint proportionally to `(mask / 255) * (opacity / 100)` over `AllLayers`,
and isolate with soft dimming when selected in `ActiveLayer`. The current Segment Anything
selection tints cyan (`SELECTION_PIXEL_TINT`) over any view. Unowned pixels and selection
overlays are drawn directly on the canvas buffer; `Pixels` keeps its own copy, and the app
hands it only the rows that changed (`update_rects`).

The canvas viewport converts between viewport points and picture pixels with `pan` and
`zoom`. A 40-point total margin (20 points per side) is reserved when fitting the picture,
clamped to `MIN_ZOOM` (0.1) and `MAX_ZOOM` (16.0). Zooming keeps the picture point under the
pointer fixed.

The brush outline is drawn as two rings, a dark one slightly outside and a light one on the
radius, so it stays visible on any picture colour. The canvas viewport sets `Spring::NONE` on
its layout motion so panning and the brush ring track the pointer 1:1 instead of gliding on
Rune's default layout spring, which children such as the picture and rings inherit.

## State and actions

`State` owns the engine handle and channel, the current document, the render buffer and
display image, tool/view settings, viewport transform, selection and stroke state, layer
naming fields, settings sheet fields, and export/fill results.

- `State::open_picture_or_project` opens a `.settei` archive file or legacy project folder,
  opens the `<name>.settei` sibling of a picture if it exists, or opens the picture itself
  with `Doc::open_picture` without creating a project. Opening a picture or project while
  the current document needs saving stores the path in `pending_open` instead, so the UI can
  ask Save, Don't Save or Cancel. After Save, `save_document_to` writes the archive file,
  performs the pending action (`AfterSave`) and then opens the pending path. Recent projects
  remember the user-visible archive or folder path, not the working folder.
- `State::save_document` writes the open project to its archive or legacy folder;
  `needs_save_path()` is true for a document that has no project yet, so the UI shows the
  native save dialog first. `State::run_after_save` either runs a deferred action (split,
  export, fill, open pending) directly or asks for a project file through that dialog. Edits
  never save themselves: brush strokes, selections, layer changes and undo only mark the
  document dirty.
- `State::run_split` sends the split request for the open working folder's `source.png`, so a
  moved or renamed original picture never breaks Re-split. When the split finishes,
  `finish_split` reloads the working project, restores the original `image_path`, and for an
  archive project repacks the `.settei` file with the new `split/` output. It leaves the
  current document in place if reading the new files fails. Opening a project clears the
  split panel; `State::split_model_ready` reports whether the layer model folder has its files.
- `finish_job` publishes derived results for archive projects: when Export or Paint hidden
  parts finishes, `publish_result_folder` copies the working folder's `export/` or `filled/`
  next to the `.settei` file as `<project name>.export/` or `<project name>.filled/`, and the
  sidebar reveals that published folder. Legacy folder projects keep those folders inside
  their folder.
- `State::open_project` loads the new project, resets selection, export and fill state,
  starts drawing it, and asks the engine to open its picture.
- `State::redraw_region` recomputes the look and updates the changed rectangle of the
  display image; `redraw_all` redraws the full picture.
- `State::is_busy` is true while a split, export or hidden-part fill is pending, which
  drives disabled buttons.
- Zoom, fit and brush-size controls share constants and methods so the toolbar and keyboard
  produce the same result. Brush radius steps by a factor of 1.25 between 1.0 and 120.0.
- `process_engine_replies` drains the engine channel and returns whether anything changed.
  Replies are matched to `PendingJob` entries by request id, and `finish_job` matches each
  job with its typed `EngineResult`.
Opening a picture or project clears stale export and fill results and resets SAM readiness
until the engine replies. The engine is asked to open the picture directly for an unsaved
document, so click-to-select works before the first save.

## UI structure

All view functions take `&State` (and a `Theme`) and call state actions from event
callbacks. Shared builders in `ui/mod.rs` supply consistent controls:

- `button`: small text button; callers attach `.on_press(..)` only when it is enabled.
- `primary_button`: the main action of an area, in the accent colour.
- `segment_button` and `segmented_control`: one option of a segmented choice such as tools
  or views.
- `format_count`: thousands separators for pixel counts (`12,345`).
- `label`, `heading`, `divider`: typographic helpers.

The status bar always prioritises `error_message`, then `working_message`, then
`notice_message`, and finally a tool hint. It can also show a dismiss button and the layer
under the pointer. The settings sheet and the unsaved-changes prompt are overlays with a
modal scrim; the prompt appears while `pending_open` is set and offers Save, Don't Save or
Cancel. A Save dialog is opened with `Tx::save_file`, defaulting to the document's suggested
project file name and folder, and adds `.settei` to a chosen name without it. The welcome screen
shows engine startup state, model/key readiness, and the last eight opened projects
(remembered in `settings.json` next to the model folders).

The window draws its own 38-point title bar above the body, filled like the background and
bordered at the bottom. It is the drag band and holds only the window controls (macOS traffic
lights), so it pads past `ChromeInsets.top`. The 44-point toolbar sits below it, as the first
row of the body, with no chrome insets.
