use rune::tok::{self, Theme, radius, type_};
use rune::{Color, El, col, el, row, text};
use settei_core::download::catalog_entry;

use super::{button, label, primary_button};
use crate::config::{ModelKind, managed_model_folder};
use crate::state::{State, format_download_status};

const PROGRESS_BAR_WIDTH: f32 = 340.0;

pub fn confirmation_view(s: &State, t: &Theme) -> El {
    let kinds = s.models_to_confirm();
    if kinds.is_empty() {
        return el();
    }
    let heading_text = if kinds.len() == 1 {
        format!("Download {}", catalog_entry(kinds[0].package()).title)
    } else {
        "Download models".into()
    };
    let mut cards = col().gap(10.0);
    for kind in &kinds {
        let entry = catalog_entry(kind.package());
        let destination = managed_model_folder(*kind);
        cards = cards.child(
            col().gap(4.0).padding(12.0).radius(radius::SM).fill(t.bg).border(1.0, t.card_border)
                .child(
                    row().gap(8.0).items_center()
                        .child(text(entry.title).font(type_::BODY).color(t.text).grow(1.0))
                        .child(label(entry.approx_size, t)),
                )
                .child(label(format!("Source: {}", entry.source_url), t).truncate())
                .child(text(format!("Licence: {}", entry.licence_name)).font(type_::LABEL).color(t.text))
                .child(label(entry.licence_summary, t).wrap())
                .child(label(format!("Folder: {}", destination.display()), t).truncate()),
        );
    }
    let card = col().key("download-confirm").w(540.0).padding(20.0).gap(12.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text(heading_text).font(type_::TITLE).color(t.text))
        .child(label(
            "These models are published by their authors on Hugging Face under their own licences. Review the terms below before downloading.",
            t,
        ).wrap())
        .child(cards)
        .child(label("Every downloaded model weight file is checked against its pinned SHA-256 hash before Settei loads it.", t).wrap())
        .child(
            row().gap(8.0).child(el().grow(1.0))
                .child(button("download-confirm-cancel", "Cancel", t, true).on_press(|s: &mut State| s.cancel_download_confirmation()))
                .child(primary_button("download-confirm-accept", "Accept & download", t, true).on_press(|s: &mut State| s.confirm_model_download())),
        );
    col().key("download-confirm-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.5))
        .modal(true, |s: &mut State| s.cancel_download_confirmation())
        .child(card)
}

pub fn progress_banner(s: &State, t: &Theme, filter: Option<ModelKind>, key_prefix: &str) -> El {
    let Some(active) = &s.active_download else {
        return el();
    };
    if let Some(kind) = filter
        && active.current_kind != kind
    {
        if active.remaining.contains(&kind) {
            return label("Queued to download next…", t);
        }
        return el();
    }
    let entry = catalog_entry(active.current_kind.package());
    let status = if active.cancel_requested() {
        format!("Cancelling {}…", entry.title)
    } else if let Some(progress) = &active.progress {
        format_download_status(entry.title, progress)
    } else {
        format!("Connecting to download {}…", entry.title)
    };
    let fraction = active
        .progress
        .as_ref()
        .and_then(|progress| {
            progress.total_bytes.filter(|&total| total > 0).map(|total| {
                (progress.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0)
            })
        })
        .unwrap_or(0.0);
    let accent = tok::accent(0, super::DARK);
    let can_cancel = !active.cancel_requested();
    let cancel = button(&format!("{key_prefix}-download-cancel"), "Cancel", t, can_cancel);
    let cancel = if can_cancel {
        cancel.on_press(|s: &mut State| s.cancel_model_download())
    } else {
        cancel
    };
    col().key(format!("{key_prefix}-download-progress")).gap(6.0).padding(10.0).radius(radius::SM).fill(t.bg).border(1.0, t.card_border)
        .child(
            row().gap(8.0).items_center()
                .child(text(status).font(type_::LABEL).color(t.text).grow(1.0).truncate())
                .child(cancel),
        )
        .child(
            el().w(PROGRESS_BAR_WIDTH).h(6.0).radius(3.0).fill(t.card).border(1.0, t.card_border)
                .child(el().absolute(0.0, 0.0).w(PROGRESS_BAR_WIDTH * fraction).h(6.0).radius(3.0).fill(accent)),
        )
}
