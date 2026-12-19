use rune::tok::{Theme, radius, type_};
use rune::{Color, El, Tx, col, el, row, text};

use super::{button, download, label, primary_button, save_then};
use crate::config::ModelKind;
use crate::state::{AfterSave, DownloadConfirmation, EngineState, State};

pub fn view(s: &State, t: &Theme) -> El {
    let folder = s.model_folders.folder(ModelKind::Layers);
    let (status, colour) = match &s.engine_state {
        EngineState::Starting => ("Checking…".to_string(), t.text_secondary),
        EngineState::Ready { split_model: Ok(()), .. } => ("Found".to_string(), Color::srgb(0x3cb371)),
        EngineState::Ready { split_model: Err(problem), .. } => (problem.clone(), Color::srgb(0xd9534f)),
    };
    let idle = !s.is_busy() && !s.is_downloading();
    let choose = button("split-choose-model", "Choose folder…", t, idle);
    let choose = if idle {
        choose.on_press(|_: &mut State, tx: &mut Tx| super::settings::choose_model_folder(tx, ModelKind::Layers))
    } else {
        choose
    };
    let needs_download = !s.split_model_ready();
    let download_button = if needs_download {
        let btn = primary_button("split-download-model", "Download model…", t, idle);
        if idle {
            btn.on_press(|s: &mut State| s.open_download_confirmation(DownloadConfirmation::One(ModelKind::Layers)))
        } else {
            btn
        }
    } else {
        el()
    };
    let can_run = s.split_model_ready() && idle && s.doc.is_some();
    let run = primary_button("split-run", "Run split", t, can_run);
    let run = if can_run { run.on_press(|s: &mut State, tx: &mut Tx| save_then(s, tx, AfterSave::Split)) } else { run };
    let card = col().key("split-panel").w(520.0).padding(20.0).gap(12.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Split into layers").font(type_::TITLE).color(t.text))
        .child(label(
            "This step is optional. Download i-See-through or choose a folder you already have, then run it when you want. \
             Skip it to build layers by hand with Select and Brush. Running the split replaces layers you made by hand.",
            t,
        ).wrap())
        .child(text("Layer split model folder").font(type_::LABEL).color(t.text))
        .child(label(folder.display().to_string(), t).truncate())
        .child(text(status).font(type_::LABEL).color(colour).wrap())
        .child(download::progress_banner(s, t, Some(ModelKind::Layers), "split"))
        .child(row().gap(8.0).child(el().grow(1.0))
            .child(button("split-cancel", "Skip", t, true).on_press(|s: &mut State| s.split_panel_open = false))
            .child(choose)
            .child(download_button)
            .child(run));
    col().key("split-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.5))
        .modal(true, |s: &mut State| s.split_panel_open = false)
        .child(card)
}
