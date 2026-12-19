use rune::tok::{Theme, radius, type_};
use rune::{Cursor, El, TextStyle, Tx, col, el, row, text};

use super::{button, download, heading, label, primary_button};
use crate::state::{DownloadConfirmation, EngineState, State};

pub fn view(s: &State, t: &Theme) -> El {
    let can_open = !s.is_busy();
    let open = primary_button("open", "Open a picture…", t, can_open);
    let open = if can_open {
        open.on_press(|_: &mut State, tx: &mut Tx| super::open_file_dialog(tx))
    } else {
        open
    };
    let steps = col().gap(6.0)
        .child(step("1", "Open a picture. Optionally, choose a model folder and run the layer split on your computer.", t))
        .child(step("2", "Click a part to select it, or paint, to fix what went to the wrong layer.", t))
        .child(step("3", "Export a PSD. Optionally, Nano Banana paints the parts hidden behind other layers.", t));
    let card = col().key("welcome").w(460.0).padding(28.0).gap(18.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Settei").font(TextStyle::new(26.0, 650.0)).color(t.text))
        .child(text("One illustration in, editable layers out.").font(type_::BODY).color(t.text_secondary))
        .child(steps)
        .child(row().gap(10.0).items_center().child(open).child(label("or drop a picture or a .settei project here", t)))
        .child(recent_projects(s, t))
        .child(models(s, t));
    col().w_full().grow(1.0).center().child(card)
}

fn step(n: &str, body: &str, t: &Theme) -> El {
    row().gap(10.0).items_start()
        .child(el().size(20.0, 20.0).radius(10.0).fill(t.control_off).center()
            .child(text(n.to_string()).font(type_::LABEL).color(t.text)))
        .child(text(body.to_string()).font(type_::BODY).color(t.text).wrap().shrink())
}

/// Previous projects, newest first; clicking one opens it.
fn recent_projects(s: &State, t: &Theme) -> El {
    if s.recent_projects.is_empty() {
        return el();
    }
    let can_open = !s.is_busy();
    let mut list = col().gap(2.0).child(heading("PREVIOUS PROJECTS", t));
    for (index, path) in s.recent_projects.iter().enumerate() {
        let name = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        let dir = path.clone();
        let item = row().key(format!("recent-{index}")).role("button").label(name.clone())
            .h(34.0).px(8.0).gap(8.0).items_center().radius(radius::SM).fill(t.bg)
            .hover(if can_open { t.hover } else { t.bg })
            .cursor(if can_open { Cursor::Pointer } else { Cursor::Default })
            .child(col().gap(1.0).grow(1.0).min_w(0.0)
                .child(text(name).font(type_::BODY).color(t.text).truncate())
                .child(text(path.display().to_string()).font(type_::LABEL).color(t.text_secondary).truncate()));
        list = list.child(if can_open { item.on_press(move |s: &mut State| s.open_project(&dir)) } else { item });
    }
    list
}

fn models(s: &State, t: &Theme) -> El {
    let line = |ok: bool, what: &str| {
        row().gap(8.0).items_center()
            .child(el().size(8.0, 8.0).radius(4.0).fill(if ok { rune::Color::srgb(0x3cb371) } else { rune::Color::srgb(0xd9534f) }))
            .child(label(what.to_string(), t))
    };
    match &s.engine_state {
        EngineState::Starting => col().child(label("Checking the models…", t)),
        EngineState::Ready { split_model, segment_anything, fal_key_ready } => {
            let mut content = col().gap(6.0)
                .child(line(split_model.is_ok(), "i-See-through layer model (optional)"))
                .child(line(segment_anything.is_ok(), "Segment Anything (click to select)"))
                .child(line(*fal_key_ready, if *fal_key_ready { "Nano Banana key (optional)" } else { "Nano Banana: no key (optional, add one in Settings)" }));
            if s.is_downloading() {
                content = content.child(download::progress_banner(s, t, None, "welcome"));
            } else if !s.models_ready() {
                let missing_count = s.missing_model_kinds().len();
                let download_label = if missing_count == 1 { "Download missing model…" } else { "Download models…" };
                let can_download = !s.is_busy();
                let download_btn = primary_button("welcome-download-models", download_label, t, can_download);
                let download_btn = if can_download {
                    download_btn.on_press(|s: &mut State| {
                        s.open_download_confirmation(DownloadConfirmation::AllMissing);
                    })
                } else {
                    download_btn
                };
                content = content
                    .child(label("Download the models straight into Settei, or point Settings at folders you already have.", t).wrap())
                    .child(
                        row().gap(8.0)
                            .child(download_btn)
                            .child(button("settings", "Settings", t, true).on_press(|s: &mut State| s.settings_open = true)),
                    );
                return content;
            }
            content.child(button("settings", "Settings", t, true).on_press(|s: &mut State| s.settings_open = true))
        }
    }
}
