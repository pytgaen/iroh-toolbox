//! Inline reception and paired fetch share a destination chooser.

use iroh_toolbox::app;
use rune::{El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Field, Kit, TextInput};

use super::send;
use crate::GuiApp;
use crate::text as copy;

fn destination(app: &GuiApp, k: &Kit) -> El {
    let folder = &app.state.files.folder;
    let folder_error = &app.state.files.folder_error;
    let c = &k.c;
    let folder_text = match folder {
        Some(path) => app::safe_text(&path.display().to_string()),
        None => copy::DESTINATION_UNSET.to_owned(),
    };

    let dest_box = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(10.0)
                .py(7.0)
                .radius(k.radius.md)
                .fill(c.bg_base)
                .border(
                    1.0,
                    if folder_error.is_some() {
                        c.danger.fg
                    } else {
                        c.border_base
                    },
                )
                .child(
                    text(folder_text)
                        .key("receive-folder-path")
                        .font(k.ty.mono)
                        .color(if folder.is_some() {
                            c.text_base
                        } else {
                            c.text_muted
                        })
                        .truncate_middle(),
                ),
        )
        .child(
            Button::new(copy::CHANGE_FOLDER)
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.request_change_receive_folder();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("receive-change-folder"),
        );

    Field::new()
        .label(copy::DESTINATION_LABEL)
        .control(dest_box)
        .error_opt(folder_error.as_deref())
        .build(k)
}

pub fn build(app: &GuiApp, k: &Kit, compact: bool) -> El {
    let code_error = &app.state.files.code_error;
    let code_field = Field::new()
        .label(copy::RECEIVE_CODE_TITLE)
        .control(
            TextInput::new(&app.inputs.receive_code)
                .label(copy::RECEIVE_CODE_TITLE)
                .placeholder(copy::CODE_FIELD_PLACEHOLDER)
                .width(None)
                .invalid(code_error.is_some())
                .autofocus()
                .on_edit(|app: &mut GuiApp| &mut app.inputs.receive_code)
                .on_change(|app: &mut GuiApp, _: &mut Tx| app.state.files.code_error = None)
                .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_receive_code(tx))
                .build(k)
                .key("receive-code-input"),
        )
        .error_opt(code_error.as_deref())
        .build(k);

    let can_start = !app.inputs.receive_code.text.trim().is_empty()
        && app.state.files.folder.is_some()
        && !app.state.quitting;
    col()
        .w_full()
        .gap(if compact { 6.0 } else { 12.0 })
        .child(code_field)
        .child(destination(app, k))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    text(copy::RECEIVE_CODE_DESCRIPTION)
                        .font(k.ty.caption())
                        .color(k.c.text_muted)
                        .grow(1.0)
                        .shrink()
                        .wrap(),
                )
                .child(
                    Button::new(copy::RECEIVE_START)
                        .variant(ButtonVariant::Contrast)
                        .press_on_return(true)
                        .disabled(!can_start)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_receive_code(tx))
                        .build(k)
                        .key("receive-submit"),
                ),
        )
}

pub fn fetch(app: &GuiApp, k: &Kit) -> El {
    let body = col().w_full().gap(14.0).child(
        Button::new(copy::BACK)
            .variant(ButtonVariant::Ghost)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| app.return_to_receive(tx))
            .build(k)
            .key("fetch-back"),
    );
    if app.state.peers.is_empty() {
        return body.child(send::pair_prompt(app, k, copy::FETCH_PAIR_HINT));
    }
    let source = app.state.files.source.as_deref();
    body.child(
        text(copy::FETCH_FROM_MACHINE)
            .font(k.ty.ui_medium)
            .color(k.c.text_strong),
    )
    .child(send::machines(app, k, true))
    .child(destination(app, k))
    .child(
        Button::new(copy::fetch_action(source))
            .variant(ButtonVariant::Contrast)
            .press_on_return(true)
            .disabled(source.is_none() || app.state.files.folder.is_none() || app.state.quitting)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.confirm_fetch();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("fetch-confirm"),
    )
}
