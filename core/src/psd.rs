use crate::picture::Rgba;

const RGB_COLOUR_MODE: u16 = 3;
const RAW_COMPRESSION: u16 = 0;
const ALPHA_CHANNEL_ID: i16 = -1;
const CHANNEL_IDS: [i16; 4] = [ALPHA_CHANNEL_ID, 0, 1, 2];
const SOURCE_CHANNEL_FOR_ID: [usize; 4] = [3, 0, 1, 2];

pub struct PsdLayer<'a> {
    pub name: &'a str,
    pub image: &'a Rgba,
    pub bounds: [usize; 4],
    pub visible: bool,
}

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    fn pad_to(&mut self, multiple: usize, from: usize) {
        while !(self.0.len() - from).is_multiple_of(multiple) {
            self.0.push(0);
        }
    }
    fn sized(&mut self, body: impl FnOnce(&mut Writer)) {
        let at = self.0.len();
        self.u32(0);
        body(self);
        let length = (self.0.len() - at - 4) as u32;
        self.0[at..at + 4].copy_from_slice(&length.to_be_bytes());
    }
}

fn pascal_name(name: &str) -> Vec<u8> {
    let ascii: Vec<u8> = name.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c as u8 } else { b'?' }).take(255).collect();
    let mut out = vec![ascii.len() as u8];
    out.extend(ascii);
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

fn channel_plane(layer: &PsdLayer, channel: usize) -> Vec<u8> {
    let [x0, y0, x1, y1] = layer.bounds;
    let image = layer.image;
    let mut plane = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        for x in x0..x1 {
            plane.push(image.pixels[(y * image.width + x) * 4 + channel]);
        }
    }
    plane
}

fn layer_record(out: &mut Writer, layer: &PsdLayer) {
    let [x0, y0, x1, y1] = layer.bounds;
    let plane_bytes = ((x1 - x0) * (y1 - y0) + 2) as u32;
    out.i32(y0 as i32);
    out.i32(x0 as i32);
    out.i32(y1 as i32);
    out.i32(x1 as i32);
    out.u16(CHANNEL_IDS.len() as u16);
    for id in CHANNEL_IDS {
        out.i16(id);
        out.u32(plane_bytes);
    }
    out.bytes(b"8BIMnorm");
    out.u8(255);
    out.u8(0);
    out.u8(if layer.visible { 0 } else { 2 });
    out.u8(0);
    out.sized(|extra| {
        extra.u32(0);
        extra.u32(0);
        extra.bytes(&pascal_name(layer.name));
        extra.bytes(b"8BIMluni");
        extra.sized(|unicode| {
            let start = unicode.0.len();
            let units: Vec<u16> = layer.name.encode_utf16().collect();
            unicode.u32(units.len() as u32);
            for unit in units {
                unicode.u16(unit);
            }
            unicode.pad_to(4, start);
        });
    });
}

fn composite(width: usize, height: usize, layers: &[PsdLayer]) -> Vec<f32> {
    let mut out = vec![0f32; width * height * 4];
    for layer in layers.iter().filter(|l| l.visible) {
        for (i, pixel) in layer.image.pixels.as_chunks::<4>().0.iter().enumerate() {
            let alpha = f32::from(pixel[3]) / 255.0;
            if alpha == 0.0 {
                continue;
            }
            for c in 0..3 {
                out[i * 4 + c] = f32::from(pixel[c]) * alpha + out[i * 4 + c] * (1.0 - alpha);
            }
            out[i * 4 + 3] = alpha + out[i * 4 + 3] * (1.0 - alpha);
        }
    }
    out
}

pub fn encode_psd(width: usize, height: usize, layers: &[PsdLayer]) -> Vec<u8> {
    let mut out = Writer(Vec::new());
    out.bytes(b"8BPS");
    out.u16(1);
    out.bytes(&[0; 6]);
    out.u16(4);
    out.u32(height as u32);
    out.u32(width as u32);
    out.u16(8);
    out.u16(RGB_COLOUR_MODE);
    out.u32(0);
    out.u32(0);
    out.sized(|section| {
        section.sized(|records| {
            let start = records.0.len();
            records.i16(-(layers.len() as i16));
            for layer in layers {
                layer_record(records, layer);
            }
            for layer in layers {
                for source_channel in SOURCE_CHANNEL_FOR_ID {
                    records.u16(RAW_COMPRESSION);
                    records.bytes(&channel_plane(layer, source_channel));
                }
            }
            records.pad_to(4, start);
        });
        section.u32(0);
    });
    out.u16(RAW_COMPRESSION);
    let merged = composite(width, height, layers);
    for channel in [0, 1, 2, 3] {
        for i in 0..width * height {
            let alpha = merged[i * 4 + 3];
            let value = if channel == 3 {
                alpha * 255.0
            } else if alpha > 0.0 {
                merged[i * 4 + channel] / alpha
            } else {
                0.0
            };
            out.u8(value.round().clamp(0.0, 255.0) as u8);
        }
    }
    out.0
}
