//! Replacement confirmation modal for code receptions when items already exist.
//!
//! "Cancel" is autofocused and the default button; "Replace" is destructive and
//! never triggered by Enter (`press_on_return(false)`).

use rune::{El, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::GuiApp;
use crate::state::PendingQuestion;
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(PendingQuestion::Replace {
        folder,
        replaced,
        merged,
        ..
    }) = app.state.active_question()
    else {
        return;
    };

    let c = &k.c;
    let mut list = col().w_full().gap(10.0);

    if !replaced.is_empty() {
        let mut group = col().w_full().gap(4.0).child(
            text(copy::REPLACE_FILES_HEADING)
                .font(k.ty.ui_medium)
                .color(c.text_strong),
        );
        for (i, path) in replaced.iter().enumerate() {
            group = group.child(
                text(path.as_str())
                    .key(format!("replace-file-{i}"))
                    .font(k.ty.mono)
                    .color(c.text_base)
                    .wrap_anywhere(),
            );
        }
        list = list.child(group);
    }

    if !merged.is_empty() {
        let mut group = col().w_full().gap(4.0).child(
            text(copy::REPLACE_FOLDERS_HEADING)
                .font(k.ty.ui_medium)
                .color(c.text_strong),
        );
        for (i, path) in merged.iter().enumerate() {
            group = group.child(
                text(path.as_str())
                    .key(format!("replace-folder-{i}"))
                    .font(k.ty.mono)
                    .color(c.text_base)
                    .wrap_anywhere(),
            );
        }
        list = list.child(group);
    }

    let scroll = el()
        .w_full()
        .max_h(180.0)
        .px(10.0)
        .py(8.0)
        .radius(k.radius.sm)
        .fill(c.bg_base)
        .border(1.0, c.border_base)
        .child(
            col()
                .w_full()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        );

    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::REPLACE_CONFIRM)
                .variant(ButtonVariant::Danger)
                .press_on_return(false)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.answer_replace(true);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("replace-confirm"),
        )
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.answer_replace(false);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .autofocus()
                .default_button()
                .key("replace-cancel"),
        );

    Dialog::alert("replace", copy::REPLACE_TITLE)
        .open(true)
        .description(copy::replace_description(folder))
        .width(460.0)
        .fit()
        .body_padded(true)
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.answer_replace(false);
            app.dispatch(effects, tx);
        })
        .child(scroll)
        .footer(footer)
        .build(k, layer);
}
