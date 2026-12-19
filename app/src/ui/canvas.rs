use rune::tok::Theme;
use rune::{Color, Cursor, El, ImageFilter, Phase, PointerButton, Spring, el};

use crate::doc::BrushMode;
use crate::state::{SelectionChange, State, Tool};

const MAX_CLICK_MOVEMENT_POINTS: f32 = 4.0;

pub fn view(s: &State, t: &Theme) -> El {
    let Some(doc) = &s.doc else { return el() };
    let picture_width = doc.width as f32 * s.zoom;
    let picture_height = doc.height as f32 * s.zoom;
    let picture = el().key("picture").absolute(s.pan[0], s.pan[1]).size(picture_width, picture_height)
        .pixels(&s.display_image)
        .image_filter(if s.zoom >= 2.0 { ImageFilter::Nearest } else { ImageFilter::Linear })
        .border(1.0, t.card_border);
    let mut viewport = el().key("canvas").role("img").label("Picture").grow(1.0).h_full().min_w(0.0)
        .fill(t.bg.mix(Color::BLACK, 0.25)).clip_rounded(0.0).motion(Spring::NONE)
        .cursor(match s.tool { Tool::Select => Cursor::Crosshair, Tool::Brush => Cursor::Hidden })
        .pointer_buttons([PointerButton::Primary, PointerButton::Secondary])
        .on_layout(|s: &mut State, rect| {
            s.viewport_size = [rect[2], rect[3]];
            if s.fit_pending {
                s.fit_picture_to_viewport();
            }
        })
        .on_drag(|s: &mut State, drag, tx| {
            let pointer = s.viewport_to_image_point(drag.x, drag.y);
            let mods = drag.press_mods();
            let panning = tx.button() == PointerButton::Secondary || s.tool == Tool::Select;
            match (panning, drag.phase) {
                (true, Phase::Down) => s.pan_start = s.pan,
                (true, Phase::Move) => s.pan = [s.pan_start[0] + drag.dx, s.pan_start[1] + drag.dy],
                (true, Phase::Up) => {
                    let is_click = drag.dx.hypot(drag.dy) < MAX_CLICK_MOVEMENT_POINTS;
                    if is_click {
                        s.pan = s.pan_start;
                    }
                    if is_click && !drag.cancelled() && tx.button() == PointerButton::Primary {
                        let change = if mods.shift {
                            SelectionChange::Add
                        } else if mods.alt {
                            SelectionChange::Remove
                        } else {
                            SelectionChange::Replace
                        };
                        s.select_at_image_point(pointer, change);
                    }
                }
                (false, Phase::Down) => {
                    let mode = if mods.alt { BrushMode::Erase } else { BrushMode::Paint };
                    s.begin_brush_stroke(pointer, mode);
                }
                (false, Phase::Move) => s.extend_brush_stroke(pointer),
                (false, Phase::Up) => s.finish_brush_stroke(),
            }
            s.hovered_image_point = Some(pointer);
        })
        .on_secondary_press_local(|s: &mut State, point, _| {
            let [x, y] = s.viewport_to_image_point(point.x, point.y);
            if let Some(id) = s.doc.as_ref().and_then(|doc| doc.layer_at_pixel(x.floor() as i32, y.floor() as i32)) {
                s.set_active_layer(id);
            }
        })
        .on_wheel(|s: &mut State, event, _| {
            if event.mods.cmd || event.mods.ctrl {
                s.zoom_around_point((-event.dy * 0.01).exp(), event.x, event.y);
            } else {
                s.pan = [s.pan[0] + event.dx, s.pan[1] + event.dy];
            }
            true
        })
        .on_magnify(|s: &mut State, event, _| {
            s.zoom_around_point(1.0 + event.delta, event.x, event.y);
            true
        })
        .on_pointer_move_local(|s: &mut State, event, _| {
            s.hovered_image_point = Some(s.viewport_to_image_point(event.x, event.y))
        })
        .child(picture);
    if let (Tool::Brush, Some([x, y])) = (s.tool, s.hovered_image_point) {
        let radius = s.brush_radius * s.zoom;
        let (centre_x, centre_y) = (s.pan[0] + x * s.zoom, s.pan[1] + y * s.zoom);
        let ring = |key: &'static str, ring_radius: f32, colour: Color| {
            el().key(key).absolute(centre_x - ring_radius, centre_y - ring_radius)
                .size(ring_radius * 2.0, ring_radius * 2.0).radius(ring_radius).border(1.0, colour)
        };
        viewport = viewport
            .child(ring("brush-dark", radius + 1.0, Color::BLACK.alpha(0.7)))
            .child(ring("brush-light", radius, Color::WHITE));
        if s.active_layer_is_translucent() && s.brush_hardness < 95 {
            let inner_radius = (radius * (f32::from(s.brush_hardness) / 100.0)).max(1.0);
            viewport = viewport.child(ring("brush-hardness", inner_radius, Color::WHITE.alpha(0.45)));
        }
    }
    viewport
}
