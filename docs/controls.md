# Controls

Shortcuts work while no text field has focus and the settings sheet, the Split into layers
panel, the unsaved-changes prompt and layer naming are not open. The Command or Control
shortcuts are undo, Save and Save As; other Command or Control shortcuts are left to the
host system.

## Tools

| Key | Tool | Behavior |
| --- | --- | --- |
| `S` | Select | Click a part; Segment Anything outlines it. |
| `B` | Brush | Paint pixels into the active layer. |

The toolbar buttons select the same tools and show the active one.

## Canvas

| Input | Action |
| --- | --- |
| Left click with Select | Start a new selection at the picture pixel. |
| Shift + left click with Select | Add a piece to the selection. |
| Alt + left click with Select | Remove a piece from the selection. |
| Tab | Try Segment Anything's next guess for the last click (a smaller or bigger piece). |
| Enter | Move the selected visible pixels to the active layer. |
| Esc | Clear the selection. |
| Left drag with Brush | Paint into the active layer along the stroke. |
| Alt + Brush | Take pixels out of the active layer only. |
| Right-click | Make the layer under the pointer active. |
| Right-drag | Pan the view. |
| Left-drag with Select | Pan the view when the movement exceeds the click threshold. |
| Scroll | Pan the view. |
| Command/Control + scroll | Zoom toward the pointer. |
| Pinch | Zoom toward the pointer. |
| `[` / `]` or toolbar − / + | Decrease or increase brush size. |
| Toolbar zoom − / + | Zoom out or in around the viewport centre. |
| `F` or toolbar Fit | Fit the whole picture in the viewport, centred. |
| `V` or toolbar view control | Cycle views: All layers, Active layer, Picture. |
| `Cmd+Z` / toolbar Undo | Undo the last edit. |
| `Cmd+S` / toolbar Save | Save the project. The first save asks where to put the `.settei` file. |
| `Cmd+Shift+S` / toolbar Save As… | Save to a newly chosen `.settei` file. |
| Toolbar Open… | Open a picture, a `.settei` project file, or a legacy project folder. |
| Toolbar Split layers… / Re-split… | Open the optional Split into layers panel: choose the layer model folder, Skip, or Run split. |
| Toolbar Export PSD | Save the project, clean the layers and write the export folder. |
| Toolbar Settings | Open Settings: model folders and the fal.ai key. |

A press counts as a click rather than a pan when the pointer moves less than
`MAX_CLICK_MOVEMENT_POINTS` (4 points). On release, the pan offset returns to where it started
before a click is processed.

The canvas cursor is a crosshair for Select and hidden for Brush; the brush tool draws a
double ring (dark outside, light on the radius) at the pointer so it stays visible on any
colour.

## Status bar guidance

The bottom line shows errors first, then engine progress, then notices, then a contextual
tool hint:

- Select with a selection: pixel count, Enter target, Shift/Alt click behavior, Tab and Esc.
- Select while Segment Anything is still loading: a loading message.
- Select otherwise: click-to-select help with the active layer name and drag/right-click hints.
- Brush: paint target, Alt-to-erase, bracket size keys and right-click hint.

When the pointer is over an owned pixel, the status bar also shows the owning layer name.
An OK button clears errors and notices.

## Layers sidebar

The layer list is ordered front on top. Each row shows the layer colour, name and owned
pixel count (or "empty"). Selecting a row makes it active.

- **New**: prompt for a name and add an empty layer in front of the active layer (or at the
  front when no layer is active).
- **Rename**: edit the active layer's name.
- **↑**: move the active layer one step toward the front.
- **↓**: move the active layer one step toward the back.
- **Delete**: remove the active layer; its pixels become unowned and the nearest remaining
  layer becomes active.
- **Active layer (Opaque / Translucent)**: toggle the active layer between normal opaque
  ownership and a translucent overlay mask. When Translucent is active, the sidebar shows
  **Layer opacity** (0–100%), **Brush opacity** (5–100%), and **Brush hardness** (0–100%)
  sliders, and the brush cursor draws an inner ring showing the hardness core. Translucent
  rows show a droplet icon and their opacity percentage.

If visible pixels have no owner, the sidebar warns that they are red and that export gives
them to a look-alike neighbour. If no layer is active, it prompts to pick one to paint into.

## Welcome and settings

- Welcome shows Open a picture…, three steps of the workflow, and model readiness
  (i-See-through, Segment Anything, Nano Banana key). Open works even before the models are
  ready, since the layer split is optional. When models are missing, Welcome shows a
  **Download models…** button that opens the licence confirmation modal and downloads
  missing models straight into Settei's model folder with live progress and a Cancel button.
- Drop a picture or `.settei` project anywhere on the window to open it.
- Opening a picture shows it right away in memory without creating a project or folder and
  without running the layer model. Drawing and selecting work before the first save. The
  toolbar Split layers… button opens the optional panel, which lists the layer model
  folder, its file check, a Choose model folder… button, Skip (close and work by hand), and
  Run split (disabled until the model files are found). Running a split replaces layers
  made by hand in that project.
- Editing never saves by itself. Save, Save As, Run split, Export PSD and Paint hidden parts
  save when you press them; a document without a project file first opens a native save
  dialog, defaulted to the picture name plus `.settei`, so you choose where the project
  file lives, like Photoshop's first save. The project is one `.settei` zip file carrying
  the picture, layers and split output; Save As writes a new one and carries the split
  output with it. Export writes `layers.psd` into a `.export` folder next to a `.settei`
  project file, or into `export/` inside a legacy project folder.
- Opening another picture or project while the current document has unsaved work opens a
  Save changes? prompt with Save, Don't Save and Cancel. Cancel keeps the current document.
- Settings has **Download…** and **Choose folder…** buttons for each model kind, with the
  folder in use, live download progress when fetching, and whether its files were found (or
  why not). Choosing or downloading a folder saves it and restarts the engine worker; the
  buttons are off while a split, export, fill or download runs. The Split into layers panel
  also offers **Download model…** directly when i-See-through is not installed yet.
- Settings has a secure fal.ai key field, Close and Save key. Saving an empty field removes the
  stored key.
