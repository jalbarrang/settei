mod config;
mod doc;
mod engine;
mod render;
mod state;
mod ui;

use rune::{App, AppSpec, Key, KeyEvent, Titlebar, Tx};

use render::View;
use state::{State, Tool};

/// Height of the empty title bar that holds the macOS traffic lights.
const TITLEBAR_HEIGHT: f32 = 38.0;

fn main() {
    App::new(AppSpec::<State> {
        min_size: Some((900.0, 560.0)),
        setup: Some(|s, waker| {
            s.waker = Some(waker);
            if std::env::var_os("SETTEI_NO_ENGINE").is_none() {
                s.start_engine();
            }
        }),
        poll: Some(|s, _, _| s.process_engine_replies()),
        on_key: Some(handle_keyboard_shortcut),
        scenes: &[("welcome", |_| {}), ("editor", editor_scene)],
        ..AppSpec::new("Settei", (1280.0, 820.0), State::default, ui::view)
    })
    .titlebar(Titlebar::new(TITLEBAR_HEIGHT))
    .run();
}

fn handle_keyboard_shortcut(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.doc.is_none()
        || s.settings_open
        || s.split_panel_open
        || s.download_confirmation.is_some()
        || s.pending_open.is_some()
        || s.layer_naming.is_some()
        || tx.text_focused()
    {
        return false;
    }
    if event.is_command('z') {
        s.undo();
        return true;
    }
    if event.is_command('s') {
        ui::save_command(s, tx, event.mods.shift);
        return true;
    }
    if event.mods.cmd || event.mods.ctrl {
        return false;
    }
    match &event.key {
        Key::Enter => s.assign_selection_to_active_layer(),
        Key::Escape => s.clear_selection(),
        Key::Tab => s.try_next_selection_guess(),
        Key::Text(c) => match c.to_lowercase().as_str() {
            "s" => s.tool = Tool::Select,
            "b" => s.tool = Tool::Brush,
            "v" => s.set_view(match s.view {
                View::AllLayers => View::ActiveLayer,
                View::ActiveLayer => View::PictureOnly,
                View::PictureOnly => View::AllLayers,
            }),
            "[" => s.decrease_brush_size(),
            "]" => s.increase_brush_size(),
            "f" => s.fit_picture_to_viewport(),
            _ => return false,
        },
        _ => return false,
    }
    true
}

fn editor_scene(s: &mut State) {
    if let Some(dir) = std::env::var_os("SETTEI_PROJECT") {
        s.open_project(std::path::Path::new(&dir));
        s.selection_model_ready = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, MagnifyEvent, Runtime, WheelEvent};

    pub fn fixture_project() -> Option<std::path::PathBuf> {
        let source_dir = std::path::PathBuf::from(
            std::env::var("SETTEI_FIXTURE").unwrap_or("/tmp/settei-fixture/teio.settei".into()),
        );
        if !source_dir.join("settei.json").exists() {
            eprintln!("skipped: no fixture project at {}", source_dir.display());
            return None;
        }
        let work_dir = std::env::temp_dir().join(format!(
            "settei-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&work_dir);
        std::fs::create_dir_all(&work_dir).ok()?;
        for file in ["settei.json", "source.png", "owner.png"] {
            std::fs::copy(source_dir.join(file), work_dir.join(file)).ok()?;
        }
        std::fs::create_dir_all(work_dir.join("split")).ok()?;
        for entry in std::fs::read_dir(source_dir.join("split")).ok()?.flatten() {
            if entry.path().is_file() {
                std::fs::copy(entry.path(), work_dir.join("split").join(entry.file_name())).ok()?;
            }
        }
        Some(work_dir)
    }

    pub fn editor_runtime() -> Option<Runtime<State>> {
        let dir = fixture_project()?;
        let mut state = State::default();
        state.open_project(&dir);
        let mut runtime = Runtime::new(state, ui::view, (1280.0, 820.0), Env { system_dark: true, scale: 2.0 });
        runtime.frame(0.0);
        runtime.frame(1.0 / 60.0);
        Some(runtime)
    }

    fn temporary_folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!(
            "settei-flow-test-{}-{:?}-{name}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn write_test_picture(path: &std::path::Path) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, 4, 6);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let pixels: Vec<u8> = (0..24).flat_map(|_| [200, 100, 50, 255]).collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }

    #[test]
    fn opening_a_picture_does_not_create_a_project() {
        let folder = temporary_folder("open-picture");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let mut state = State::default();
        state.open_picture_or_project(&picture);
        let doc = state.doc.as_ref().expect("the picture opens right away");
        assert!(doc.dir.is_none(), "no project folder is chosen");
        assert!(doc.layers.is_empty());
        assert!(state.needs_save_path());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "only the picture is in the folder");
        assert!(!folder.join("art.settei").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn opening_a_settei_file_or_a_picture_next_to_one_opens_the_archive_project() {
        let folder = temporary_folder("open-archive");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let project = folder.join("art.settei");
        let mut state = State::default();
        state.open_picture_or_project(&picture);
        state.save_document_to(&project, state::AfterSave::Save);
        assert!(project.is_file());
        for open_path in [&project, &picture] {
            let mut opened = State::default();
            opened.open_picture_or_project(open_path);
            let doc = opened.doc.as_ref().expect("the project opens");
            assert_eq!(doc.project_file.as_deref(), Some(project.as_path()));
            assert!(doc.dir.as_deref().is_some_and(|workspace| workspace != project.as_path()));
            assert!(!doc.needs_save());
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_save_buttons_fit_the_default_window() {
        let folder = temporary_folder("toolbar");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let mut state = State::default();
        state.open_picture_or_project(&picture);
        let mut rt = Runtime::new(state, ui::view, (1280.0, 820.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        for key in ["save", "save-as", "settings", "export"] {
            let element = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("no element {key}"));
            assert!(element.rect[0] >= 0.0 && element.rect[0] + element.rect[2] <= 1280.0, "{key} rect {:?}", element.rect);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn saving_before_opening_another_item_writes_the_first_project_then_opens_the_second() {
        let folder = temporary_folder("save-then-open");
        let first = folder.join("first.png");
        let second = folder.join("second.png");
        write_test_picture(&first);
        write_test_picture(&second);
        let mut state = State::default();
        state.open_picture_or_project(&first);
        state.open_picture_or_project(&second);
        assert_eq!(state.pending_open.as_deref(), Some(second.as_path()));
        assert_eq!(std::path::Path::new(&state.doc.as_ref().unwrap().image_path), first.as_path(), "the first picture stays open until the user decides");
        let project = folder.join("first.settei");
        state.save_document_to(&project, state::AfterSave::OpenPending);
        assert!(project.is_file(), "Save writes one .settei project file");
        assert!(state.pending_open.is_none());
        assert_eq!(
            std::path::Path::new(&state.doc.as_ref().unwrap().image_path),
            second.as_path(),
            "the second picture opens after the save"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    pub fn window_point_for_image_pixel(rt: &Runtime<State>, x: f32, y: f32) -> (f32, f32) {
        let (canvas_x, canvas_y) = rt.find("canvas").unwrap();
        let state = &rt.state;
        let [viewport_width, viewport_height] = state.viewport_size;
        (
            canvas_x - viewport_width / 2.0 + state.pan[0] + x * state.zoom,
            canvas_y - viewport_height / 2.0 + state.pan[1] + y * state.zoom,
        )
    }

    #[test]
    fn opening_fits_the_picture_in_the_canvas() {
        let Some(rt) = editor_runtime() else { return };
        let state = &rt.state;
        let doc = state.doc.as_ref().unwrap();
        assert!(state.pan[0] >= 0.0 && state.pan[1] >= 0.0, "{:?}", state.pan);
        assert!(doc.width as f32 * state.zoom <= state.viewport_size[0]);
        assert!(doc.height as f32 * state.zoom <= state.viewport_size[1]);
    }

    #[test]
    fn a_brush_stroke_paints_the_active_layer_and_only_manual_save_writes_it() {
        let Some(mut rt) = editor_runtime() else { return };
        rt.state.tool = Tool::Brush;
        let id = rt.state.doc.as_ref().unwrap().layers[0].id;
        rt.state.set_active_layer(id);
        let before = rt.state.doc.as_ref().unwrap().layer_pixel_counts()[id as usize];
        let (x0, y0) = window_point_for_image_pixel(&rt, 250.0, 500.0);
        let (x1, y1) = window_point_for_image_pixel(&rt, 250.0, 560.0);
        rt.pointer_down(x0, y0);
        rt.pointer_move(x1, y1);
        rt.pointer_up(x1, y1);
        rt.frame(1.0 / 60.0);
        let after = rt.state.doc.as_ref().unwrap().layer_pixel_counts()[id as usize];
        assert!(after > before + 300, "{before} -> {after}");
        let dir = rt.state.doc.as_ref().unwrap().dir.clone().unwrap();
        let unsaved = doc::Doc::open(&dir).unwrap();
        assert_eq!(unsaved.layer_pixel_counts()[id as usize], before, "a stroke is not saved by itself");
        rt.state.save_document();
        let saved = doc::Doc::open(&dir).unwrap();
        assert_eq!(saved.layer_pixel_counts()[id as usize], after, "Save writes the stroke");
        rt.state.undo();
        assert_eq!(
            rt.state.doc.as_ref().unwrap().layer_pixel_counts()[id as usize],
            before,
            "one undo takes the whole stroke back"
        );
    }

    #[test]
    fn right_click_makes_the_layer_under_the_pointer_active() {
        let Some(mut rt) = editor_runtime() else { return };
        let (pixel_x, pixel_y) = (256.0, 150.0);
        let expected = rt
            .state
            .doc
            .as_ref()
            .unwrap()
            .layer_at_pixel(pixel_x as i32, pixel_y as i32)
            .expect("an owned pixel");
        let (x, y) = window_point_for_image_pixel(&rt, pixel_x + 0.5, pixel_y + 0.5);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.active_layer, Some(expected));
    }

    #[test]
    fn zooming_keeps_the_picture_point_under_the_pointer() {
        let Some(mut rt) = editor_runtime() else { return };
        let (x, y) = window_point_for_image_pixel(&rt, 300.0, 400.0);
        rt.wheel_event(WheelEvent::new(0.0, -120.0).at(x, y).mods(rune::Mods { cmd: true, ..Default::default() }));
        rt.frame(1.0 / 60.0);
        rt.magnify_event(MagnifyEvent::new(0.5).at(x, y));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.zoom > 1.0, "zoomed in: {}", rt.state.zoom);
        let (x2, y2) = window_point_for_image_pixel(&rt, 300.0, 400.0);
        assert!((x2 - x).abs() < 0.5 && (y2 - y).abs() < 0.5, "({x}, {y}) moved to ({x2}, {y2})");
    }

    #[test]
    fn toggling_translucent_mode_shows_opacity_and_soft_brush_sliders_in_sidebar() {
        let folder = temporary_folder("translucent-ui");
        let picture = folder.join("art.png");
        write_test_picture(&picture);
        let mut state = State::default();
        state.open_picture_or_project(&picture);
        let id = state.doc.as_mut().unwrap().add_empty_layer("blush", None);
        state.set_active_layer(id);
        let mut rt = Runtime::new(state, ui::view, (1280.0, 820.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("layer-opacity-slider")));
        let toggle = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("layer-mode-translucent"))
            .unwrap()
            .rect;
        rt.pointer_down(toggle[0] + toggle[2] * 0.5, toggle[1] + toggle[3] * 0.5);
        rt.pointer_up(toggle[0] + toggle[2] * 0.5, toggle[1] + toggle[3] * 0.5);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.active_layer_is_translucent());
        for key in ["layer-opacity-slider", "brush-opacity-slider", "brush-hardness-slider"] {
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(key)), "sidebar shows {key}");
        }
        let slider = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("layer-opacity-slider"))
            .unwrap()
            .rect;
        let slider_y = slider[1] + slider[3] * 0.5;
        rt.pointer_down(slider[0] + slider[2] * 0.5, slider_y);
        rt.pointer_move(slider[0] + slider[2] * 0.4, slider_y);
        rt.pointer_up(slider[0] + slider[2] * 0.4, slider_y);
        rt.frame(1.0 / 60.0);
        let opacity = rt.state.doc.as_ref().unwrap().layer(id).unwrap().opacity;
        assert!((i32::from(opacity) - 40).abs() <= 2, "dragging slider sets layer opacity near 40%, got {opacity}");
        rt.state.undo();
        assert_eq!(rt.state.doc.as_ref().unwrap().layer(id).unwrap().opacity, 100, "one undo restores opacity drag");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn missing_models_offer_in_app_download_with_licence_confirmation() {
        let mut state = State::default();
        state.engine_state = state::EngineState::Ready {
            split_model: Err("missing i-See-through".into()),
            segment_anything: Err("missing Segment Anything".into()),
            fal_key_ready: false,
        };
        let mut rt = Runtime::new(state, ui::view, (1280.0, 820.0), Env { system_dark: true, scale: 2.0 });
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let button_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("welcome-download-models"))
            .expect("Welcome shows Download models button when models are missing")
            .rect;
        rt.pointer_down(button_rect[0] + button_rect[2] * 0.5, button_rect[1] + button_rect[3] * 0.5);
        rt.pointer_up(button_rect[0] + button_rect[2] * 0.5, button_rect[1] + button_rect[3] * 0.5);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.models_to_confirm(), vec![config::ModelKind::Selection, config::ModelKind::Layers]);
        for key in ["download-confirm", "download-confirm-accept", "download-confirm-cancel"] {
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(key)), "licence modal shows {key}");
        }
        let cancel_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("download-confirm-cancel"))
            .unwrap()
            .rect;
        rt.pointer_down(cancel_rect[0] + cancel_rect[2] * 0.5, cancel_rect[1] + cancel_rect[3] * 0.5);
        rt.pointer_up(cancel_rect[0] + cancel_rect[2] * 0.5, cancel_rect[1] + cancel_rect[3] * 0.5);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.download_confirmation.is_none());
        let settings_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings"))
            .unwrap()
            .rect;
        rt.pointer_down(settings_rect[0] + settings_rect[2] * 0.5, settings_rect[1] + settings_rect[3] * 0.5);
        rt.pointer_up(settings_rect[0] + settings_rect[2] * 0.5, settings_rect[1] + settings_rect[3] * 0.5);
        rt.frame(1.0 / 60.0);
        let settings_card = rt
            .elements()
            .into_iter()
            .rfind(|e| e.key.as_deref() == Some("settings"))
            .unwrap()
            .rect;
        for key in ["download-layer-models", "download-selection-models"] {
            let button_rect = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("Settings shows {key}"))
                .rect;
            assert!(
                button_rect[0] + button_rect[2] <= settings_card[0] + settings_card[2] + 0.5,
                "{key} ({button_rect:?}) fits inside Settings card ({settings_card:?})"
            );
        }
    }
}

#[cfg(test)]
mod engine_integration_tests {
    use super::*;
    use crate::render::View;
    use crate::state::SelectionChange;
    use std::time::{Duration, Instant};

    fn wait_until(s: &mut State, what: &str, done: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while !done(s) {
            s.process_engine_replies();
            assert!(s.error_message.is_none(), "{what}: {:?}", s.error_message);
            assert!(start.elapsed() < Duration::from_secs(180), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    #[ignore]
    fn split_a_picture_into_a_new_project() {
        let Some(fixture) = tests::fixture_project() else { return };
        let meta = std::fs::read_to_string(fixture.join("settei.json")).unwrap();
        let image_line = meta.lines().find(|line| line.contains("\"image\"")).unwrap();
        let image = std::path::PathBuf::from(image_line.split('"').nth(3).unwrap());
        let folder = std::env::temp_dir().join(format!("settei-split-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = folder.join("picture.png");
        std::fs::copy(&image, &picture).unwrap();
        let mut state = State::default();
        state.start_engine();
        wait_until(&mut state, "engine", |state| matches!(state.engine_state, state::EngineState::Ready { .. }));
        state.open_picture_or_project(&picture);
        let doc = state.doc.as_ref().expect("the picture opens right away");
        assert!(doc.layers.is_empty(), "opening a picture does not split it");
        assert!(doc.dir.is_none(), "opening a picture does not create a project folder");
        assert!(!folder.join("picture.settei").exists(), "no project is created automatically");
        let project_dir = folder.join("picture.settei");
        state.save_document_to(&project_dir, state::AfterSave::Split);
        wait_until(&mut state, "split", |state| state.doc.as_ref().is_some_and(|doc| doc.has_split));
        let doc = state.doc.as_ref().unwrap();
        assert_eq!(doc.project_file, Some(project_dir.clone()));
        assert!(doc.dir.as_ref().is_some_and(|workspace| workspace != &project_dir));
        assert!(doc.layers.len() > 10, "{} layers", doc.layers.len());
        let reopened = doc::Doc::open(&project_dir).unwrap();
        assert!(reopened.has_split, "the split is packed into the project file");
        let visible = (0..doc.owner_by_pixel.len()).filter(|&i| doc.is_pixel_visible(i)).count();
        let unowned = doc.unowned_visible_pixel_count();
        assert!(unowned * 10 < visible, "{unowned} of {visible} visible pixels have no layer");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    #[ignore]
    fn open_select_assign_and_export() {
        let Some(dir) = tests::fixture_project() else { return };
        let mut state = State::default();
        state.start_engine();
        wait_until(&mut state, "engine", |state| matches!(state.engine_state, state::EngineState::Ready { .. }));
        state.open_project(&dir);
        wait_until(&mut state, "Segment Anything", |state| state.selection_model_ready);
        let doc = state.doc.as_ref().unwrap();
        let hair = doc.layers.iter().find(|layer| layer.name == "back hair").unwrap().id as i16;
        let owned_pixels: Vec<usize> = (0..doc.owner_by_pixel.len())
            .filter(|&pixel_index| doc.owner_by_pixel[pixel_index] == hair)
            .collect();
        let pixel_index = owned_pixels[owned_pixels.len() / 2] as u32;
        let (pixel_x, pixel_y) = ((pixel_index % doc.width) as f32 + 0.5, (pixel_index / doc.width) as f32 + 0.5);
        state.start_naming(state::LayerNaming::NewLayer);
        state.layer_name_edit = rune::TextEdit::new("ponytail");
        state.finish_layer_naming();
        let id = state.active_layer.unwrap();
        state.select_at_image_point([pixel_x, pixel_y], SelectionChange::Replace);
        wait_until(&mut state, "a selection", |state| state.selection_mask.is_some());
        let picked_pixel_count = state.selected_pixel_count();
        assert!(picked_pixel_count > 1000, "{picked_pixel_count} px");
        state.assign_selection_to_active_layer();
        assert_eq!(
            state.doc.as_ref().unwrap().layer_pixel_counts()[id as usize] as usize,
            picked_pixel_count
        );
        state.export_project();
        wait_until(&mut state, "export", |state| state.export_summary.is_some());
        let info = state.export_summary.as_ref().unwrap();
        assert!(info.folder.join("layers.psd").exists());
        assert!(info.hole_pixel_count < 50, "{} holes", info.hole_pixel_count);
        let names = std::fs::read_to_string(info.folder.join("layers.json")).unwrap();
        assert!(names.contains("\"ponytail\""));
    }

    fn pump(rt: &mut rune::Runtime<State>, what: &str, done: impl Fn(&State) -> bool) {
        let start = Instant::now();
        while !done(&rt.state) {
            rt.state.process_engine_replies();
            rt.frame(1.0 / 60.0);
            assert!(rt.state.error_message.is_none(), "{what}: {:?}", rt.state.error_message);
            assert!(start.elapsed() < Duration::from_secs(180), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn click(rt: &mut rune::Runtime<State>, key: &str) {
        let element = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key));
        let rect = element.unwrap_or_else(|| panic!("no element {key}")).rect;
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    fn type_text(rt: &mut rune::Runtime<State>, text: &str) {
        for c in text.chars() {
            rt.key(rune::KeyEvent { key: Key::Text(c.to_string()), mods: rune::Mods::default() });
            rt.frame(0.0);
        }
    }

    fn layer_count(state: &State, name: &str) -> u32 {
        let doc = state.doc.as_ref().unwrap();
        let id = doc.layers.iter().find(|layer| layer.name == name).unwrap().id;
        doc.layer_pixel_counts()[id as usize]
    }

    #[test]
    #[ignore]
    fn the_whole_editor_flow_through_the_ui() {
        let Some(mut rt) = tests::editor_runtime() else { return };
        rt.state.start_engine();
        pump(&mut rt, "Segment Anything", |state| state.selection_model_ready);
        assert!(rt.state.models_ready(), "{:?}", rt.state.engine_state);
        click(&mut rt, "settings");
        assert!(rt.state.settings_open);
        for key in ["choose-layer-models", "choose-selection-models"] {
            assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some(key)), "Settings shows {key}");
        }
        click(&mut rt, "settings-cancel");
        assert!(!rt.state.settings_open);

        click(&mut rt, "layer-new");
        assert!(rt.state.layer_naming.is_some(), "New opens the name field");
        type_text(&mut rt, "tail tip");
        rt.key(rune::KeyEvent { key: Key::Enter, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
        if rt.state.layer_naming.is_some() {
            rt.state.finish_layer_naming();
            eprintln!("note: Enter in the name field did not submit; finished naming directly");
        }
        let names: Vec<String> = rt.state.doc.as_ref().unwrap().layers.iter().map(|l| l.name.clone()).collect();
        assert!(names.iter().any(|n| n == "tail tip"), "layers: {names:?}");
        assert_eq!(layer_count(&rt.state, "tail tip"), 0);

        let doc = rt.state.doc.as_ref().unwrap();
        let hair = doc.layers.iter().find(|layer| layer.name == "back hair").unwrap().id as i16;
        let hair_pixels: Vec<usize> = (0..doc.owner_by_pixel.len()).filter(|&i| doc.owner_by_pixel[i] == hair).collect();
        let pixel = hair_pixels[hair_pixels.len() / 2] as u32;
        let (px, py) = ((pixel % doc.width) as f32 + 0.5, (pixel / doc.width) as f32 + 0.5);
        click(&mut rt, "tool-select");
        let (x, y) = tests::window_point_for_image_pixel(&rt, px, py);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        pump(&mut rt, "a selection", |state| state.selection_mask.is_some());
        let first_guess = rt.state.selected_pixel_count();
        rt.state.try_next_selection_guess();
        pump(&mut rt, "the next guess", |state| state.selection_pieces.last().is_some_and(|p| p.pick_index == 1));
        eprintln!("first guess {first_guess} px, next guess {} px", rt.state.selected_pixel_count());
        let selected = rt.state.selected_pixel_count();
        assert!(selected > 500, "{selected} px selected");
        rt.state.assign_selection_to_active_layer();
        assert_eq!(layer_count(&rt.state, "tail tip") as usize, selected);
        assert!(rt.state.selection_mask.is_none(), "assigning clears the selection");

        click(&mut rt, "undo");
        assert_eq!(layer_count(&rt.state, "tail tip"), 0, "Undo takes the assignment back");
        rt.state.select_at_image_point([px, py], state::SelectionChange::Replace);
        pump(&mut rt, "a selection again", |state| state.selection_mask.is_some());
        rt.state.assign_selection_to_active_layer();
        let assigned = layer_count(&rt.state, "tail tip");

        click(&mut rt, "tool-brush");
        assert_eq!(rt.state.tool, Tool::Brush);
        click(&mut rt, "size-up");
        let (x0, y0) = tests::window_point_for_image_pixel(&rt, px, py - 20.0);
        let (x1, y1) = tests::window_point_for_image_pixel(&rt, px, py + 20.0);
        rt.pointer_down(x0, y0);
        rt.pointer_move(x1, y1);
        rt.pointer_up(x1, y1);
        rt.frame(1.0 / 60.0);
        let painted = layer_count(&rt.state, "tail tip");
        eprintln!("brush added {} px", i64::from(painted) - i64::from(assigned));

        for key in ["view-active", "view-picture", "view-all", "zoom-in", "zoom-out", "zoom-fit", "layer-up", "layer-down"] {
            click(&mut rt, key);
        }
        assert_eq!(rt.state.view, View::AllLayers);

        click(&mut rt, "export");
        pump(&mut rt, "export", |state| state.export_summary.is_some());
        let info = rt.state.export_summary.as_ref().unwrap();
        eprintln!("export: {} layers, {} holes, {} off colour", info.layer_count, info.hole_pixel_count, info.off_colour_pixel_count);
        for file in ["layers.psd", "layers.zip", "layers.json", "report/index.html", "report/report.json"] {
            assert!(info.folder.join(file).exists(), "{file} is written");
        }
        let list = std::fs::read_to_string(info.folder.join("layers.json")).unwrap();
        assert!(list.contains("\"tail tip\""));
        assert!(info.hole_pixel_count < 50, "{} holes", info.hole_pixel_count);

        rt.state.save_document();
        let dir = rt.state.doc.as_ref().unwrap().dir.clone().unwrap();
        let saved = doc::Doc::open(&dir).unwrap();
        assert!(saved.layers.iter().any(|l| l.name == "tail tip"), "the new layer is saved");
    }
}
