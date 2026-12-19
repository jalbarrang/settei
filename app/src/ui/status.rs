use rune::tok::{Theme, type_};
use rune::{Color, El, el, row, text};

use super::{button, format_count};
use crate::state::{State, Tool};

pub fn view(s: &State, t: &Theme) -> El {
    let (message, colour) = if let Some(error) = &s.error_message {
        (error.clone(), Color::srgb(0xe57373))
    } else if let Some(working) = &s.working_message {
        (format!("{working}…"), t.text)
    } else if let Some(notice) = &s.notice_message {
        (notice.clone(), t.text)
    } else {
        (tool_hint(s), t.text_secondary)
    };
    let mut status_row = row().key("status").w_full().h(28.0).px(12.0).gap(12.0).items_center().fill(t.card)
        .child(text(message).font(type_::LABEL).color(colour).grow(1.0).truncate());
    if s.error_message.is_some() || s.notice_message.is_some() {
        status_row = status_row.child(button("dismiss", "OK", t, true).h(22.0).on_press(|s: &mut State| {
            s.error_message = None;
            s.notice_message = None;
        }));
    }
    if let Some(hover_text) = hovered_layer_description(s) {
        status_row = status_row.child(text(hover_text).font(type_::LABEL).color(t.text_secondary));
    }
    status_row.child(el())
}

fn tool_hint(s: &State) -> String {
    let Some(doc) = &s.doc else { return String::new() };
    let active_layer_name = s
        .active_layer
        .and_then(|id| doc.layer(id))
        .map(|layer| layer.name.clone())
        .unwrap_or_else(|| "no layer".into());
    match s.tool {
        Tool::Select if s.selection_mask.is_some() => format!(
            "{} px selected · Enter puts them in {active_layer_name} · Shift+click adds, Alt+click removes · Tab: other size · Esc: clear",
            format_count(s.selected_pixel_count() as u64)
        ),
        Tool::Select if !s.selection_model_ready => "Select is loading…".into(),
        Tool::Select => format!("Click a part to select it (active layer: {active_layer_name}) · drag to move · right-click picks a layer"),
        Tool::Brush if s.active_layer_is_translucent() => format!(
            "Paint soft mask into {active_layer_name} ({}% opacity, {}% hard) · Alt erases · [ ] size · right-click picks a layer",
            s.brush_opacity,
            s.brush_hardness
        ),
        Tool::Brush => format!("Paint into {active_layer_name} · hold Alt to take pixels out · [ ] size · right-click picks a layer"),
    }
}

fn hovered_layer_description(s: &State) -> Option<String> {
    let (doc, [x, y]) = (s.doc.as_ref()?, s.hovered_image_point?);
    let (px, py) = (x.floor() as i32, y.floor() as i32);
    let translucent = doc.translucent_layer_at_pixel(px, py).and_then(|id| doc.layer(id));
    let opaque = doc.opaque_layer_at_pixel(px, py).and_then(|id| doc.layer(id));
    match (translucent, opaque) {
        (Some(over), Some(under)) => Some(format!("under pointer: {} (over {})", over.name, under.name)),
        (Some(over), None) => Some(format!("under pointer: {} (translucent)", over.name)),
        (None, Some(under)) => Some(format!("under pointer: {}", under.name)),
        (None, None) => None,
    }
}
