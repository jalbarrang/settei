use crate::doc::{Doc, LayerId, NO_LAYER, PixelRect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    AllLayers,
    ActiveLayer,
    PictureOnly,
}

pub struct RenderLook<'a> {
    pub view: View,
    pub active_layer: Option<LayerId>,
    pub selection_mask: Option<&'a [bool]>,
}

const UNOWNED_PIXEL_TINT: [u8; 3] = [235, 30, 30];
const SELECTION_PIXEL_TINT: [u8; 3] = [0, 215, 255];
const CHECKERBOARD_LIGHT: u8 = 238;
const CHECKERBOARD_DARK: u8 = 218;
const CHECKERBOARD_CELL_SIZE: u32 = 8;

fn blend_colour(from: [u8; 3], to: [u8; 3], amount: f32) -> [u8; 3] {
    let channel = |start: u8, end: u8| (f32::from(start) + (f32::from(end) - f32::from(start)) * amount).round() as u8;
    [
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
    ]
}

pub fn render_region(doc: &Doc, look: &RenderLook, output: &mut [u8], region: PixelRect) {
    let colour_slot_count = doc.layers.iter().map(|layer| layer.id as usize + 1).max().unwrap_or(1);
    let mut layer_colours = vec![[128u8; 3]; colour_slot_count];
    for layer in &doc.layers {
        layer_colours[layer.id as usize] = layer.rgb();
    }
    let PixelRect { x0, y0, x1, y1 } = region;
    for y in y0..y1.min(doc.height) {
        for x in x0..x1.min(doc.width) {
            let pixel_index = (y * doc.width + x) as usize;
            let source = &doc.source_rgba[pixel_index * 4..pixel_index * 4 + 4];
            let checker_grey = if (x / CHECKERBOARD_CELL_SIZE + y / CHECKERBOARD_CELL_SIZE).is_multiple_of(2) {
                CHECKERBOARD_LIGHT
            } else {
                CHECKERBOARD_DARK
            };
            let alpha = f32::from(source[3]) / 255.0;
            let mut colour = blend_colour([checker_grey; 3], [source[0], source[1], source[2]], alpha);
            if look.view != View::PictureOnly && !doc.layers.is_empty() && doc.is_pixel_visible(pixel_index) {
                let owner = doc.owner_by_pixel[pixel_index];
                colour = if owner == NO_LAYER {
                    blend_colour(colour, UNOWNED_PIXEL_TINT, 0.7)
                } else if look.view == View::AllLayers {
                    blend_colour(colour, layer_colours.get(owner as usize).copied().unwrap_or([128; 3]), 0.45)
                } else if Some(owner as LayerId) == look.active_layer {
                    blend_colour(colour, layer_colours[owner as usize], 0.5)
                } else {
                    let grey = ((u32::from(colour[0]) * 3 + u32::from(colour[1]) * 6 + u32::from(colour[2])) / 10) as u8;
                    blend_colour([grey; 3], [checker_grey; 3], 0.6)
                };
            }
            if look.selection_mask.is_some_and(|mask| mask[pixel_index]) {
                colour = blend_colour(colour, SELECTION_PIXEL_TINT, 0.55);
            }
            output[pixel_index * 4..pixel_index * 4 + 4].copy_from_slice(&[colour[0], colour[1], colour[2], 255]);
        }
    }
}
