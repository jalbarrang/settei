use rune::tok::{Theme, radius, type_};
use rune::{Color, El, col, el, row, text, text_input};

use super::{button, label, primary_button};
use crate::state::State;

pub fn view(s: &State, t: &Theme) -> El {
    let field = text_input(&s.fal_key_edit, type_::BODY).key("fal-key").label("fal.ai key").single_line().secure()
        .h(30.0).px(8.0).radius(radius::SM).fill(t.bg).border(1.0, t.card_border)
        .on_edit(|s: &mut State| &mut s.fal_key_edit)
        .on_submit(|s: &mut State, _| s.save_fal_key());
    let card = col().key("settings").w(440.0).padding(20.0).gap(12.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Settings").font(type_::TITLE).color(t.text))
        .child(label("Nano Banana (optional) paints the hidden parts of layers. It runs on fal.ai and costs money per layer. \
                      Paste a fal.ai key to turn it on. Peel keeps it in the system keychain and only sends it to fal.ai.", t).wrap())
        .child(label(if s.has_fal_key { "A key is saved. Paste a new one to replace it, or save an empty field to remove it." } else { "No key saved." }, t).wrap())
        .child(field)
        .child(row().gap(8.0).child(el().grow(1.0))
            .child(button("settings-cancel", "Cancel", t, true).on_press(|s: &mut State| {
                s.settings_open = false;
                s.fal_key_edit = Default::default();
            }))
            .child(primary_button("settings-save", "Save", t, true).on_press(|s: &mut State| s.save_fal_key())));
    col().key("settings-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.5))
        .modal(true, |s: &mut State| s.settings_open = false)
        .child(card)
}
