# Controls

Shortcuts work while no text field has focus and the settings sheet and layer naming are not
open. Command or Control shortcuts other than undo are left to the host system.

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
| Toolbar Open… | Open a picture or a `.settei` project folder. |
| Toolbar Split layers… / Re-split… | Open the optional Split into layers panel: choose the layer model folder, Skip, or Run split. |
| Toolbar Export PSD | Clean the layers and write the export folder. |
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

If visible pixels have no owner, the sidebar warns that they are red and that export gives
them to a look-alike neighbour. If no layer is active, it prompts to pick one to paint into.

## Welcome and settings

- Welcome shows Open a picture…, three steps of the workflow, and model readiness
  (i-See-through, Segment Anything, Nano Banana key). Open works even before the models are
  ready, since the layer split is optional.
- Drop a picture or `.settei` folder anywhere on the window to open it.
- Opening a picture prepares the project without running the layer model, then shows the
  Split into layers panel. It lists the layer model folder, its file check, a Choose model
  folder… button, Skip (close and work by hand), and Run split (disabled until the model
  files are found). Running a split replaces layers made by hand in that project.
- Settings has a Choose folder… button for each model kind, with the folder in use and
  whether its files were found (or why not). Choosing a folder saves it and restarts the
  engine worker; the buttons are off while a prepare, split, export or fill runs.
- Settings has a secure fal.ai key field, Close and Save key. Saving an empty field removes the
  stored key.
