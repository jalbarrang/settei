use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, ScrollSpec, Tx, col, el, row, text, text_input};

use super::{button, divider, format_count, heading, label, primary_button, save_then};
use crate::doc::LayerStackDirection;
use crate::ui::icons;
use crate::state::{AfterSave, LayerNaming, State};

pub fn view(s: &State, t: &Theme) -> El {
    let Some(doc) = &s.doc else { return el() };
    let counts = doc.layer_pixel_counts();
    let mut list = col().key("layers").role("listbox").label("Layers").gap(1.0);
    for layer in doc.layers.iter().rev() {
        let id = layer.id;
        let selected = s.active_layer == Some(id);
        let [red, green, blue] = layer.rgb();
        let pixel_count = counts.get(id as usize).copied().unwrap_or(0);
        let locked = layer.locked;
        let lock_label = if locked { "Unlock layer" } else { "Lock layer" };
        list = list.child(
            row().key(format!("layer-{id}")).role("option").label(layer.name.clone()).checked(selected)
                .h(28.0).px(8.0).gap(8.0).items_center().radius(radius::SM)
                .fill(if selected { t.control_off } else { Color::TRANSPARENT }).hover(if selected { t.control_off } else { t.hover })
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.set_active_layer(id))
                .child(el().size(12.0, 12.0).radius(3.0).fill(Color::srgb_u8(red, green, blue)))
                .child(text(layer.name.clone()).font(type_::BODY).color(t.text).grow(1.0).truncate())
                .child(text(if pixel_count == 0 { "empty".into() } else { format_count(pixel_count) }).font(type_::LABEL).color(t.text_secondary))
                .child(compact_icon_button(&format!("layer-lock-{id}"), lock_label, if locked { &icons::LOCK } else { &icons::LOCK_OPEN }, if locked { t.text } else { t.text_secondary }, t)
                    .on_press(move |s: &mut State| s.toggle_layer_lock(id)))
                .child(compact_icon_button(&format!("layer-rename-{id}"), "Rename", &icons::PENCIL, t.text_secondary, t).on_press(move |s: &mut State, tx: &mut Tx| {
                    s.start_naming(LayerNaming::RenameLayer(id));
                    tx.focus("layer-name", true);
                }))
                .child(compact_icon_button(&format!("layer-delete-{id}"), "Delete", &icons::TRASH, t.text_secondary, t).on_press(move |s: &mut State| s.delete_layer(id))),
        );
    }
    let unowned = doc.unowned_visible_pixel_count();
    let active = s.active_layer;
    let has_active_layer = active.is_some();
    let mut layer_buttons = row().gap(4.0).wrap()
        .child(button("layer-new", "New", t, true).on_press(|s: &mut State, tx: &mut Tx| {
            s.start_naming(LayerNaming::NewLayer);
            tx.focus("layer-name", true);
        }));
    if let Some(id) = active {
        layer_buttons = layer_buttons
            .child(super::icon_button("layer-up", "Move to front", &icons::ARROW_UP, t, true).on_press(move |s: &mut State| {
                s.move_layer_in_stack(id, LayerStackDirection::TowardFront);
            }))
            .child(super::icon_button("layer-down", "Move to back", &icons::ARROW_DOWN, t, true).on_press(move |s: &mut State| {
                s.move_layer_in_stack(id, LayerStackDirection::TowardBack);
            }));
    }
    let mut panel = col().key("sidebar").w(280.0).h_full().padding(12.0).gap(10.0).fill(t.card).border(1.0, t.card_border)
        .child(heading("LAYERS (FRONT ON TOP)", t))
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
        .child(layer_buttons);
    if let Some(naming) = &s.layer_naming {
        let prompt = match naming {
            LayerNaming::NewLayer => "Name of the new layer",
            LayerNaming::RenameLayer(_) => "New name",
        };
        panel = panel.child(label(prompt, t)).child(
            text_input(&s.layer_name_edit, type_::BODY).key("layer-name").label(prompt).single_line()
                .h(28.0).px(8.0).radius(radius::SM).fill(t.bg).border(1.0, t.card_border)
                .on_edit(|s: &mut State| &mut s.layer_name_edit)
                .on_submit(|s: &mut State, _| s.finish_layer_naming())
                .on_escape(|s: &mut State, _| s.layer_naming = None),
        );
    }
    if unowned > 0 && !doc.layers.is_empty() {
        panel = panel.child(
            text(format!("{} px belong to no layer (red). Export gives them to a look-alike neighbour.", format_count(unowned as u64)))
                .font(type_::LABEL).color(Color::srgb(0xe57373)).wrap(),
        );
    }
    if !has_active_layer {
        panel = panel.child(label("Pick a layer to paint into.", t));
    }
    panel.child(divider(t)).child(export_section(s, t))
}

/// Small square button used for per-layer actions.
fn compact_icon_button(key: &str, label: &str, glyph: &'static rune::Icon, colour: Color, t: &Theme) -> El {
    el().key(key.to_string()).role("button").label(label.to_string()).size(22.0, 22.0).center().radius(radius::SM)
        .fill(Color::TRANSPARENT).hover(t.hover).cursor(Cursor::Pointer)
        .child(rune::icon(glyph, 14.0).color(colour))
}

fn export_section(s: &State, t: &Theme) -> El {
    let Some(summary) = &s.export_summary else {
        return col().gap(6.0).child(heading("EXPORT", t))
            .child(label("Export cleans the layers and writes a PSD into an export folder next to the project.", t).wrap());
    };
    let folder = summary.folder.clone();
    let mut content = col().gap(8.0).child(heading("EXPORT", t))
        .child(
            text(format!(
                "{} layers · {} holes · {} px off-colour",
                summary.layer_count,
                format_count(summary.hole_pixel_count),
                format_count(summary.off_colour_pixel_count)
            ))
            .font(type_::LABEL).color(t.text).wrap(),
        )
        .child(
            row().gap(4.0)
                .child(button("show-export", "Show in Finder", t, true).on_press(move |_: &mut State, tx: &mut Tx| {
                    let _ = tx.reveal_path(folder.join("layers.psd"));
                }))
                .child({
                    let report_page = summary.folder.join("report").join("index.html");
                    button("show-report", "Report", t, true).on_press(move |_: &mut State, tx: &mut Tx| {
                        let _ = tx.open_path(&report_page);
                    })
                }),
        );
    content = content.child(divider(t)).child(heading("HIDDEN PARTS (OPTIONAL)", t))
        .child(label("Nano Banana (fal.ai, paid per layer) paints what is behind other layers, e.g. hair behind the head.", t).wrap());
    if !s.has_fal_key {
        return content.child(
            button("add-key", "Add a fal.ai key", t, true).on_press(|s: &mut State| s.settings_open = true),
        );
    }
    let Some(doc) = &s.doc else { return content };
    let mut picks = row().gap(4.0).wrap();
    for layer in doc.layers.iter().rev() {
        let name = layer.name.clone();
        let selected = s.fill_layer_names.contains(&name);
        let toggle_name = name.clone();
        picks = picks.child(
            el().key(format!("fill-{}", layer.id)).role("checkbox").label(name.clone()).checked(selected).h(24.0).px(8.0).center().radius(12.0)
                .fill(if selected { rune::tok::accent(0, super::DARK) } else { t.bg }).border(1.0, t.card_border).cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| {
                    if !s.fill_layer_names.remove(&toggle_name) {
                        s.fill_layer_names.insert(toggle_name.clone());
                    }
                })
                .child(text(layer.name.clone()).font(type_::LABEL).color(if selected { Color::WHITE } else { t.text_secondary })),
        );
    }
    let selected_layer_count = s.fill_layer_names.len();
    let fill_button = primary_button(
        "fill",
        &format!("Paint hidden parts ({selected_layer_count})"),
        t,
        selected_layer_count > 0 && !s.is_busy(),
    );
    let fill_button = if selected_layer_count > 0 && !s.is_busy() {
        fill_button.on_press(|s: &mut State, tx: &mut Tx| save_then(s, tx, AfterSave::FillHiddenParts))
    } else {
        fill_button
    };
    content = content.child(picks.scroll(ScrollSpec::default()).max_h(140.0)).child(fill_button);
    if let Some(folder) = &s.filled_folder {
        let folder = folder.clone();
        content = content.child(button("show-filled", "Show filled PSD", t, true).on_press(move |_: &mut State, tx: &mut Tx| {
            let _ = tx.reveal_path(folder.join("layers.psd"));
        }));
    }
    content
}
