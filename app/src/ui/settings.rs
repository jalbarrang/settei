use rune::tok::{Theme, radius, type_};
use rune::{Color, El, FileDialogOptions, Tx, col, el, row, text, text_input};

use super::{button, download, label, primary_button};
use crate::config::ModelKind;
use crate::state::{DownloadConfirmation, EngineState, State};

pub fn view(s: &State, t: &Theme) -> El {
    let field = text_input(&s.fal_key_edit, type_::BODY).key("fal-key").label("fal.ai key").single_line().secure()
        .h(30.0).px(8.0).radius(radius::SM).fill(t.bg).border(1.0, t.card_border)
        .on_edit(|s: &mut State| &mut s.fal_key_edit)
        .on_submit(|s: &mut State, _| s.save_fal_key());
    let card = col().key("settings").w(560.0).padding(20.0).gap(12.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Settings").font(type_::TITLE).color(t.text))
        .child(text("Models").font(type_::LABEL).color(t.text))
        .child(label("Download the default models straight from Hugging Face, or choose folders you already have. Settei finds .onnx files by name and verifies them before loading.", t).wrap())
        .child(model_row(s, t, ModelKind::Layers))
        .child(model_row(s, t, ModelKind::Selection))
        .child(text("Nano Banana").font(type_::LABEL).color(t.text))
        .child(label("Nano Banana (optional) paints the hidden parts of layers. It runs on fal.ai and costs money per layer. \
                      Paste a fal.ai key to turn it on. Settei keeps it in the system keychain and only sends it to fal.ai.", t).wrap())
        .child(label(if s.has_fal_key { "A key is saved. Paste a new one to replace it, or save an empty field to remove it." } else { "No key saved." }, t).wrap())
        .child(field)
        .child(row().gap(8.0).child(el().grow(1.0))
            .child(button("settings-cancel", "Close", t, true).on_press(|s: &mut State| {
                s.settings_open = false;
                s.fal_key_edit = Default::default();
            }))
            .child(primary_button("settings-save", "Save key", t, true).on_press(|s: &mut State| s.save_fal_key())));
    col().key("settings-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.5))
        .modal(true, |s: &mut State| s.settings_open = false)
        .child(card)
}

fn model_row(s: &State, t: &Theme, kind: ModelKind) -> El {
    let (title, needs, key, download_key) = match kind {
        ModelKind::Layers => (
            "Layer split: i-See-through",
            "needs files with body, head and refiner in their names",
            "choose-layer-models",
            "download-layer-models",
        ),
        ModelKind::Selection => (
            "Click to select: Segment Anything 2.1",
            "needs one encoder and one decoder file",
            "choose-selection-models",
            "download-selection-models",
        ),
    };
    let check = match (&s.engine_state, kind) {
        (EngineState::Starting, _) => None,
        (EngineState::Ready { split_model, .. }, ModelKind::Layers) => Some(split_model.clone()),
        (EngineState::Ready { segment_anything, .. }, ModelKind::Selection) => Some(segment_anything.clone()),
    };
    let is_ready = matches!(check, Some(Ok(())));
    let (status, colour) = match check {
        None => ("Checking…".to_string(), t.text_secondary),
        Some(Ok(())) => ("Found".to_string(), Color::srgb(0x3cb371)),
        Some(Err(problem)) => (problem, Color::srgb(0xd9534f)),
    };
    let enabled = !s.is_busy() && !s.is_downloading();
    let download_label = if is_ready { "Re-download…" } else { "Download…" };
    let download_button = if is_ready {
        button(download_key, download_label, t, enabled)
    } else {
        primary_button(download_key, download_label, t, enabled)
    };
    let download_button = if enabled {
        download_button.on_press(move |s: &mut State| s.open_download_confirmation(DownloadConfirmation::One(kind)))
    } else {
        download_button
    };
    let choose = button(key, "Choose folder…", t, enabled);
    let choose = if enabled { choose.on_press(move |_: &mut State, tx: &mut Tx| choose_model_folder(tx, kind)) } else { choose };
    let can_clear = enabled && s.model_folders.is_chosen(kind);
    let clear = button(&format!("clear-{key}"), "Clear", t, can_clear);
    let clear = if can_clear { clear.on_press(move |s: &mut State| s.clear_model_folder(kind)) } else { clear };
    col().gap(4.0)
        .child(row().gap(6.0).items_center()
            .child(text(title).font(type_::BODY).color(t.text).grow(1.0).min_w(0.0).truncate())
            .child(clear)
            .child(choose)
            .child(download_button))
        .child(label(s.model_folders.folder(kind).display().to_string(), t).truncate())
        .child(label(needs, t))
        .child(text(status).font(type_::LABEL).color(colour).wrap())
        .child(download::progress_banner(s, t, Some(kind), download_key))
}

pub fn choose_model_folder(tx: &mut Tx, kind: ModelKind) {
    let options = FileDialogOptions { title: "Choose the model folder".into(), ..Default::default() };
    tx.open_folder(options, move |s: &mut State, result, _| match result {
        Ok(Some(folder)) => s.use_model_folder(kind, folder),
        Ok(None) => {}
        Err(error) => s.error_message = Some(error.to_string()),
    });
}
