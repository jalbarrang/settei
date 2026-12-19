#![allow(clippy::unwrap_used, reason = "test helpers stop on a broken fixture")]

use std::path::PathBuf;

use settei_core::picture::{Rgba, save_gray_png, save_png};
use settei_core::project::{ProjectLayer, ProjectMeta, export_project, load_layer_folder};

fn temporary_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "settei-translucent-{}-{:?}-{name}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("masks")).unwrap();
    dir
}

fn composite_over(fg: [u8; 4], bg: [u8; 4]) -> [u8; 3] {
    let a = f32::from(fg[3]) / 255.0;
    [0, 1, 2].map(|c| (f32::from(fg[c]) * a + f32::from(bg[c]) * (1.0 - a)).round().clamp(0.0, 255.0) as u8)
}

#[test]
fn translucent_blush_inpaints_face_and_unmixes_colour_cleanly() {
    let dir = temporary_project("blush");
    let (width, height) = (32, 32);
    let skin = [250u8, 210, 190, 255];
    let blush_rgb = [255u8, 110, 140];
    let mut source = Rgba::new(width, height);
    let mut mask = vec![0u8; width * height];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let in_core = (11..21).contains(&x) && (11..21).contains(&y);
            let in_halo = (9..23).contains(&x) && (9..23).contains(&y);
            let mask_alpha = if in_core {
                255u8
            } else if in_halo {
                128u8
            } else {
                0u8
            };
            mask[i] = mask_alpha;
            let eff_alpha = ((f32::from(mask_alpha) / 255.0) * 0.5 * 255.0).round() as u8;
            let rgb = composite_over([blush_rgb[0], blush_rgb[1], blush_rgb[2], eff_alpha], skin);
            source.pixels[i * 4..i * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    save_png(&dir.join("source.png"), &source).unwrap();
    save_gray_png(&dir.join("owner.png"), width, height, vec![1u8; width * height]).unwrap();
    save_gray_png(&dir.join("masks").join("1.png"), width, height, mask).unwrap();
    let meta = ProjectMeta {
        version: 1,
        image: "source.png".into(),
        width,
        height,
        next_id: 2,
        layers: vec![
            ProjectLayer {
                id: 0,
                name: "face".into(),
                colour: "#e6194b".into(),
                locked: false,
                translucent: false,
                opacity: 100,
            },
            ProjectLayer {
                id: 1,
                name: "blush".into(),
                colour: "#f032e6".into(),
                locked: false,
                translucent: true,
                opacity: 50,
            },
        ],
    };
    std::fs::write(dir.join("settei.json"), serde_json::to_string_pretty(&meta).unwrap()).unwrap();

    let summary = export_project(&dir).unwrap();
    assert_eq!(summary.layers, 2);
    assert_eq!(summary.holes_px, 0);
    assert_eq!(summary.wrong_px, 0);

    let psd = std::fs::read(summary.folder.join("layers.psd")).unwrap();
    assert_eq!(&psd[..4], b"8BPS");

    let (_, exported) = load_layer_folder(&summary.folder).unwrap();
    let face = &exported.iter().find(|(tag, _)| tag == "face").unwrap().1;
    let blush = &exported.iter().find(|(tag, _)| tag == "blush").unwrap().1;

    let centre = 16 * width + 16;
    for (c, &expected) in skin.iter().enumerate().take(3) {
        let diff = (i32::from(face.pixels[centre * 4 + c]) - i32::from(expected)).abs();
        assert!(diff <= 3, "face under blush should be inpainted back to skin, channel {c} diff {diff}");
    }
    assert!((i32::from(blush.pixels[centre * 4 + 3]) - 128).abs() <= 1);
    for (c, &expected) in blush_rgb.iter().enumerate() {
        let diff = (i32::from(blush.pixels[centre * 4 + c]) - i32::from(expected)).abs();
        assert!(diff <= 5, "blush channel {c} unmixed to {}, expected ~{expected}", blush.pixels[centre * 4 + c]);
    }
    let halo = 10 * width + 16;
    assert!((i32::from(blush.pixels[halo * 4 + 3]) - 64).abs() <= 1, "soft halo keeps partial alpha");

    let mut max_reconstruct_diff = 0i32;
    for i in 0..width * height {
        let fg: [u8; 4] = blush.pixels[i * 4..i * 4 + 4].try_into().unwrap();
        let bg: [u8; 4] = face.pixels[i * 4..i * 4 + 4].try_into().unwrap();
        let reconstructed = composite_over(fg, bg);
        for (c, &channel) in reconstructed.iter().enumerate() {
            max_reconstruct_diff = max_reconstruct_diff.max((i32::from(channel) - i32::from(source.pixels[i * 4 + c])).abs());
        }
    }
    assert!(max_reconstruct_diff <= 4, "composited output should match source, max diff {max_reconstruct_diff}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn translucent_overlay_preserves_fully_covered_opaque_layer_and_avoids_front_colour_bleed() {
    let dir = temporary_project("glasses");
    let (width, height) = (32, 32);
    let skin = [245u8, 210, 190, 255];
    let iris_colour = [30u8, 60, 170, 255];
    let lens_tint = [210u8, 240, 255];
    let hair_colour = [250u8, 220, 20, 255];
    let mut source = Rgba::new(width, height);
    let mut owner = vec![1u8; width * height];
    let mut glass_mask = vec![0u8; width * height];
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let in_iris = (13..19).contains(&x) && (13..19).contains(&y);
            let in_lens = (10..22).contains(&x) && (8..22).contains(&y);
            let in_hair = y < 12;
            if in_lens {
                glass_mask[i] = 255;
            }
            if in_hair {
                owner[i] = 4;
                source.pixels[i * 4..i * 4 + 4].copy_from_slice(&hair_colour);
            } else {
                let under = if in_iris {
                    owner[i] = 2;
                    iris_colour
                } else {
                    owner[i] = 1;
                    skin
                };
                if in_lens {
                    let lens_alpha = (0.4f32 * 255.0).round() as u8;
                    let rgb = composite_over([lens_tint[0], lens_tint[1], lens_tint[2], lens_alpha], under);
                    source.pixels[i * 4..i * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                } else {
                    source.pixels[i * 4..i * 4 + 4].copy_from_slice(&under);
                }
            }
        }
    }
    save_png(&dir.join("source.png"), &source).unwrap();
    save_gray_png(&dir.join("owner.png"), width, height, owner).unwrap();
    save_gray_png(&dir.join("masks").join("2.png"), width, height, glass_mask).unwrap();
    let meta = ProjectMeta {
        version: 1,
        image: "source.png".into(),
        width,
        height,
        next_id: 4,
        layers: vec![
            ProjectLayer {
                id: 0,
                name: "face".into(),
                colour: "#e6194b".into(),
                locked: false,
                translucent: false,
                opacity: 100,
            },
            ProjectLayer {
                id: 1,
                name: "iris".into(),
                colour: "#4363d8".into(),
                locked: false,
                translucent: false,
                opacity: 100,
            },
            ProjectLayer {
                id: 2,
                name: "glasses".into(),
                colour: "#46f0f0".into(),
                locked: false,
                translucent: true,
                opacity: 40,
            },
            ProjectLayer {
                id: 3,
                name: "front hair".into(),
                colour: "#ffe119".into(),
                locked: false,
                translucent: false,
                opacity: 100,
            },
        ],
    };
    std::fs::write(dir.join("settei.json"), serde_json::to_string_pretty(&meta).unwrap()).unwrap();

    let summary = export_project(&dir).unwrap();
    let (_, exported) = load_layer_folder(&summary.folder).unwrap();
    let iris = &exported.iter().find(|(tag, _)| tag == "iris").unwrap().1;
    let glasses = &exported.iter().find(|(tag, _)| tag == "glasses").unwrap().1;

    let iris_centre = 16 * width + 16;
    assert_eq!(iris.pixels[iris_centre * 4 + 3], 255, "fully covered iris stays opaque and intact");
    assert!(
        iris.pixels[iris_centre * 4 + 2] > 150 && iris.pixels[iris_centre * 4] < 130,
        "iris keeps its blue colour instead of being erased: {:?}",
        &iris.pixels[iris_centre * 4..iris_centre * 4 + 4]
    );

    let glass_behind_hair = 10 * width + 16;
    assert!(glasses.pixels[glass_behind_hair * 4 + 3] > 90, "glasses keeps soft alpha behind front hair");
    assert!(
        glasses.pixels[glass_behind_hair * 4 + 2] > 180,
        "glasses behind front hair should not pick up yellow hair colour: {:?}",
        &glasses.pixels[glass_behind_hair * 4..glass_behind_hair * 4 + 4]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
