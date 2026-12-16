use rune::tok::{Theme, radius, type_};
use rune::{El, TextStyle, Tx, col, el, row, text};

use super::{button, label, primary_button};
use crate::state::{EngineState, State};

pub fn view(s: &State, t: &Theme) -> El {
    let ready = matches!(
        s.engine_state,
        EngineState::Ready { split_model_ready: true, segment_anything_ready: true, .. }
    );
    let open = primary_button("open", "Open a picture…", t, ready && !s.is_busy());
    let open = if ready && !s.is_busy() {
        open.on_press(|_: &mut State, tx: &mut Tx| super::open_file_dialog(tx))
    } else {
        open
    };
    let steps = col().gap(6.0)
        .child(step("1", "Peel splits the character into layers (hair, face, clothes…) on your computer.", t))
        .child(step("2", "Click a part to select it, or paint, to fix what went to the wrong layer.", t))
        .child(step("3", "Export a PSD. Optionally, Nano Banana paints the parts hidden behind other layers.", t));
    let card = col().key("welcome").w(460.0).padding(28.0).gap(18.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Peel").font(TextStyle::new(26.0, 650.0)).color(t.text))
        .child(text("One illustration in, editable layers out.").font(type_::BODY).color(t.text_secondary))
        .child(steps)
        .child(row().gap(10.0).items_center().child(open).child(label("or drop a picture or a .peel folder here", t)))
        .child(models(s, t));
    col().w_full().grow(1.0).center().child(card)
}

fn step(n: &str, body: &str, t: &Theme) -> El {
    row().gap(10.0).items_start()
        .child(el().size(20.0, 20.0).radius(10.0).fill(t.control_off).center()
            .child(text(n.to_string()).font(type_::LABEL).color(t.text)))
        .child(text(body.to_string()).font(type_::BODY).color(t.text).wrap().shrink())
}

fn models(s: &State, t: &Theme) -> El {
    let line = |ok: bool, what: &str| {
        row().gap(8.0).items_center()
            .child(el().size(8.0, 8.0).radius(4.0).fill(if ok { rune::Color::srgb(0x3cb371) } else { rune::Color::srgb(0xd9534f) }))
            .child(label(what.to_string(), t))
    };
    match &s.engine_state {
        EngineState::Starting => col().child(label("Checking the models…", t)),
        EngineState::Ready { split_model_ready, segment_anything_ready, fal_key_ready } => {
            let mut content = col().gap(4.0)
                .child(line(*split_model_ready, "i-See-through layer model"))
                .child(line(*segment_anything_ready, "Segment Anything (click to select)"))
                .child(line(*fal_key_ready, if *fal_key_ready { "Nano Banana key (optional)" } else { "Nano Banana: no key (optional, add one in Settings)" }));
            if !(*split_model_ready && *segment_anything_ready) {
                content = content.child(label("Run scripts/fetch-models.sh, then restart Peel.", t));
            }
            content.child(button("settings", "Settings", t, true).on_press(|s: &mut State| s.settings_open = true))
        }
    }
}
