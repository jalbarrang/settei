use rune::tok::{Theme, type_};
use rune::{El, Tx, el, row, text};

use super::{button, icon_button, primary_button, save_command, save_then, segment_button, segmented_control};
use crate::doc::Doc;
use crate::ui::icons;
use crate::render::View;
use crate::state::{AfterSave, State, Tool};

pub fn view(s: &State, t: &Theme) -> El {
    let tools = segmented_control("tools", vec![
        segment_button("tool-select", "Select  S", s.tool == Tool::Select, t).on_press(|s: &mut State| s.tool = Tool::Select),
        segment_button("tool-brush", "Brush  B", s.tool == Tool::Brush, t).on_press(|s: &mut State| s.tool = Tool::Brush),
    ], t);
    let size = row().gap(4.0).items_center()
        .child(icon_button("size-down", "Smaller brush", &icons::MINUS, t, true).on_press(|s: &mut State| s.decrease_brush_size()))
        .child(text(format!("Size {:.0}", s.brush_radius * 2.0)).font(type_::LABEL).color(t.text_secondary).w(52.0).center())
        .child(icon_button("size-up", "Bigger brush", &icons::PLUS, t, true).on_press(|s: &mut State| s.increase_brush_size()));
    let views = segmented_control("views", vec![
        segment_button("view-all", "All", s.view == View::AllLayers, t).on_press(|s: &mut State| s.set_view(View::AllLayers)),
        segment_button("view-active", "Active", s.view == View::ActiveLayer, t).on_press(|s: &mut State| s.set_view(View::ActiveLayer)),
        segment_button("view-picture", "Picture", s.view == View::PictureOnly, t).on_press(|s: &mut State| s.set_view(View::PictureOnly)),
    ], t);
    let zoom = row().gap(4.0).items_center()
        .child(icon_button("zoom-out", "Zoom out", &icons::MINUS, t, true).on_press(|s: &mut State| s.zoom_out()))
        .child(text(format!("{:.0}%", s.zoom * 100.0)).font(type_::LABEL).color(t.text_secondary).w(44.0).center())
        .child(icon_button("zoom-in", "Zoom in", &icons::PLUS, t, true).on_press(|s: &mut State| s.zoom_in()))
        .child(button("zoom-fit", "Fit", t, true).on_press(|s: &mut State| s.fit_picture_to_viewport()));
    let can_undo = s.doc.as_ref().is_some_and(super::super::doc::Doc::can_undo);
    let undo = button("undo", "Undo  ⌘Z", t, can_undo);
    let undo = if can_undo { undo.on_press(|s: &mut State| s.undo()) } else { undo };
    let can_export = !s.is_busy() && s.doc.as_ref().is_some_and(|doc| !doc.layers.is_empty());
    let export = primary_button("export", "Export PSD", t, can_export);
    let export = if can_export { export.on_press(|s: &mut State, tx: &mut Tx| save_then(s, tx, AfterSave::Export)) } else { export };
    let has_doc = s.doc.is_some();
    let save_label = if s.doc.as_ref().is_some_and(Doc::needs_save) { "Save •" } else { "Save" };
    let save = button("save", save_label, t, has_doc);
    let save = if has_doc { save.on_press(|s: &mut State, tx: &mut Tx| save_command(s, tx, false)) } else { save };
    let save_as = button("save-as", "Save As…", t, has_doc);
    let save_as = if has_doc { save_as.on_press(|s: &mut State, tx: &mut Tx| save_command(s, tx, true)) } else { save_as };
    let open = button("open-other", "Open…", t, !s.is_busy());
    let open = if s.is_busy() { open } else { open.on_press(|_: &mut State, tx: &mut Tx| super::open_file_dialog(tx)) };
    let split_label = if s.doc.as_ref().is_some_and(|doc| doc.has_split) { "Re-split…" } else { "Split layers…" };
    let split = button("split-layers", split_label, t, !s.is_busy());
    let split = if s.is_busy() { split } else { split.on_press(|s: &mut State| s.split_panel_open = true) };
    row().key("toolbar").w_full().h(44.0).px(10.0)
        .gap(8.0).items_center().fill(t.card)
        .child(open)
        .child(split)
        .child(separator(t))
        .child(tools)
        .child(size)
        .child(separator(t))
        .child(views)
        .child(zoom)
        .child(undo)
        .child(el().grow(1.0))
        .child(save)
        .child(save_as)
        .child(button("settings", "Settings", t, true).on_press(|s: &mut State| s.settings_open = true))
        .child(export)
}

fn separator(t: &Theme) -> El {
    el().w(1.0).h(20.0).fill(t.separator)
}
