mod canvas;
mod download;
mod icons;
mod settings;
mod sidebar;
mod split;
mod status;
mod toolbar;
mod welcome;

use std::path::{Path, PathBuf};

use rune::tok::{self, Theme, radius, type_};
use rune::{ChromeInsets, Color, Cursor, Cx, El, FileDialogOptions, Icon, Tx, col, el, row, text};

use crate::doc::Doc;
use crate::state::{AfterSave, State};

pub const DARK: bool = true;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let t = tok::theme(DARK);
    let insets = cx.chrome_insets();
    let body = if s.doc.is_some() {
        col().w_full().grow(1.0).min_h(0.0)
            .child(toolbar::view(s, &t))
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
        .child(titlebar(insets, &t))
        .child(body)
        .child(status::view(s, &t));
    if s.settings_open {
        root = root.child(settings::view(s, &t));
    } else if s.split_panel_open && s.doc.is_some() {
        root = root.child(split::view(s, &t));
    }
    if s.download_confirmation.is_some() {
        root = root.child(download::confirmation_view(s, &t));
    }
    if s.pending_open.is_some() {
        root = root.child(unsaved_changes_prompt(s, &t));
    }
    root
}

fn unsaved_changes_prompt(s: &State, t: &Theme) -> El {
    let name = s.doc.as_ref().map(Doc::suggested_project_name).unwrap_or_else(|| "This project".into());
    let pending = s
        .pending_open
        .as_ref()
        .and_then(|path| path.file_name())
        .map_or_else(|| "another document".into(), |name| name.to_string_lossy().into_owned());
    let card = col().key("unsaved-prompt").w(460.0).padding(20.0).gap(12.0).radius(radius::LG).fill(t.card).border(1.0, t.card_border)
        .child(text("Save changes?").font(type_::TITLE).color(t.text))
        .child(label(format!("{name} has unsaved changes. Save it before opening {pending}?"), t).wrap())
        .child(row().gap(8.0).child(el().grow(1.0))
            .child(button("unsaved-cancel", "Cancel", t, true).on_press(|s: &mut State| s.pending_open = None))
            .child(button("unsaved-discard", "Don't Save", t, true).on_press(|s: &mut State| s.discard_and_open_pending()))
            .child(primary_button("unsaved-save", "Save", t, true).on_press(|s: &mut State, tx: &mut Tx| save_then(s, tx, AfterSave::OpenPending))));
    col().key("unsaved-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.5))
        .modal(true, |s: &mut State| s.pending_open = None)
        .child(card)
}

pub fn save_command(s: &mut State, tx: &mut Tx, save_as: bool) {
    if s.doc.is_none() {
        return;
    }
    if save_as || s.needs_save_path() {
        show_save_dialog(s, tx, AfterSave::Save);
    } else {
        s.save_document();
    }
}

pub fn save_then(s: &mut State, tx: &mut Tx, after_save: AfterSave) {
    if s.needs_save_path() {
        show_save_dialog(s, tx, after_save);
    } else {
        s.run_after_save(after_save);
    }
}

fn show_save_dialog(s: &mut State, tx: &mut Tx, after_save: AfterSave) {
    let Some(doc) = s.doc.as_ref() else { return };
    let options = FileDialogOptions {
        title: "Save project".into(),
        directory: doc.suggested_project_folder(),
        file_name: Some(doc.suggested_project_name()),
        confirm_label: Some("Save".into()),
        ..Default::default()
    }
    .filter("Settei project", &["settei"]);
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => s.save_document_to(&project_path_for_save(&path), after_save),
        Ok(None) => {}
        Err(error) => s.error_message = Some(error.to_string()),
    });
}

fn project_path_for_save(path: &Path) -> PathBuf {
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("settei")) {
        return path.to_path_buf();
    }
    match path.file_name() {
        Some(name) => {
            let mut file_name = name.to_os_string();
            file_name.push(".settei");
            path.with_file_name(file_name)
        }
        None => path.to_path_buf(),
    }
}

/// Empty top band holding the window controls; it only drags the window.
fn titlebar(insets: ChromeInsets, t: &Theme) -> El {
    row().key("titlebar").w_full().h(insets.height + insets.top).pt(insets.top)
        .fill(t.bg).border_sides([0.0, 0.0, 1.0, 0.0], t.card_border).window_drag()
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

/// Square button showing only an icon; `label` is its accessible name and tooltip.
pub fn icon_button(key: &str, label: &str, glyph: &'static Icon, t: &Theme, enabled: bool) -> El {
    el().key(key.to_string()).role("button").label(label.to_string()).size(28.0, 28.0).center().radius(radius::SM)
        .fill(t.card).border(1.0, t.card_border)
        .hover(if enabled { t.hover } else { t.card })
        .cursor(if enabled { Cursor::Pointer } else { Cursor::Default })
        .child(rune::icon(glyph, 14.0).color(if enabled { t.text } else { t.text_secondary.alpha(0.5) }))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_name_without_settei_gets_the_file_extension() {
        assert_eq!(project_path_for_save(Path::new("art")), PathBuf::from("art.settei"));
        assert_eq!(project_path_for_save(Path::new("art.SETTEI")), PathBuf::from("art.SETTEI"));
        assert_eq!(project_path_for_save(Path::new("art.settei")), PathBuf::from("art.settei"));
    }
}
