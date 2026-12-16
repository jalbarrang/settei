mod canvas;
mod settings;
mod sidebar;
mod split;
mod status;
mod toolbar;
mod welcome;

use rune::tok::{self, Theme, radius, type_};
use rune::{Color, Cursor, Cx, El, FileDialogOptions, Tx, col, el, row, text};

use crate::state::State;

pub const DARK: bool = true;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(DARK);
    let insets = cx.chrome_insets();
    let body = if s.doc.is_some() {
        col().w_full().grow(1.0).min_h(0.0)
            .child(toolbar::view(s, &t, insets))
            .child(row().w_full().grow(1.0).min_h(0.0).child(canvas::view(s, &t)).child(sidebar::view(s, &t)))
    } else {
        welcome::view(s, &t)
    };
    let mut root = col().key("root").w_full().h_full().fill(t.bg)
        .on_drop_files(|s: &mut State, paths, _| {
            if let Some(path) = paths.first() {
                s.open_picture_or_project(path);
            }
        })
        .child(body)
        .child(status::view(s, &t));
    if s.settings_open {
        root = root.child(settings::view(s, &t));
    } else if s.split_panel_open && s.doc.is_some() {
        root = root.child(split::view(s, &t));
    }
    root
}

pub fn open_file_dialog(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Open a picture or a Settei project".into(),
        allow_directories: true,
        ..Default::default()
    }
    .filter("Pictures and projects", &["png", "jpg", "jpeg", "webp", "settei"]);
    tx.open_file(options, |s: &mut State, result, _| match result {
        Ok(Some(path)) => s.open_picture_or_project(&path),
        Ok(None) => {}
        Err(error) => s.error_message = Some(error.to_string()),
    });
}

pub fn button(key: &str, label: &str, t: &Theme, enabled: bool) -> El {
    el().key(key.to_string()).role("button").label(label.to_string()).h(28.0).px(10.0).center().radius(radius::SM)
        .fill(t.card).border(1.0, t.card_border)
        .hover(if enabled { t.hover } else { t.card })
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .child(text(label.to_string()).font(type_::LABEL).color(if enabled { t.text } else { t.text_secondary.alpha(0.5) }))
}

pub fn primary_button(key: &str, label: &str, t: &Theme, enabled: bool) -> El {
    let accent = tok::accent(0, DARK);
    el().key(key.to_string()).role("button").label(label.to_string()).h(28.0).px(12.0).center().radius(radius::SM)
        .fill(if enabled { accent } else { t.card })
        .hover(if enabled { accent.mix(Color::WHITE, 0.15) } else { t.card })
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .child(text(label.to_string()).font(type_::LABEL).color(if enabled { Color::WHITE } else { t.text_secondary.alpha(0.5) }))
}

pub fn segment_button(key: &str, label: &str, selected: bool, t: &Theme) -> El {
    el().key(key.to_string()).role("radio").label(label.to_string()).checked(selected).h(24.0).px(10.0).center().radius(radius::SM - 2.0)
        .fill(if selected { t.control_off } else { Color::TRANSPARENT }).hover(if selected { t.control_off } else { t.hover })
        .cursor(Cursor::Pointer)
        .child(text(label.to_string()).font(type_::LABEL).color(if selected { t.text } else { t.text_secondary }))
}

pub fn segmented_control(key: &str, items: Vec<El>, t: &Theme) -> El {
    items.into_iter().fold(row().key(key.to_string()).role("radiogroup").gap(2.0).padding(2.0).radius(radius::SM).fill(t.card), rune::El::child)
}

pub fn format_count(n: impl Into<u64>) -> String {
    let digits = n.into().to_string();
    let mut formatted = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(digit);
    }
    formatted
}

pub fn label(s: impl Into<String>, t: &Theme) -> El {
    text(s.into()).font(type_::LABEL).color(t.text_secondary)
}

pub fn heading(s: impl Into<String>, t: &Theme) -> El {
    text(s.into()).font(type_::SECTION).color(t.text_secondary)
}

pub fn divider(t: &Theme) -> El {
    el().w_full().h(1.0).fill(t.separator)
}
