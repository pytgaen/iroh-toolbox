//! Rename dialogs for this machine (`id rename`) and for paired machines (`peers rename`).

use rune::{El, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Dialog, Field, Kit, TextInput};

use crate::GuiApp;
use crate::state::Modal;
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let (key, title, description, error, saving, blocked_by_pairing) = match &app.state.modal {
        Some(Modal::RenameMachine { error, saving }) => (
            "rename-machine",
            copy::RENAME_MACHINE_TITLE.to_owned(),
            copy::RENAME_MACHINE_DESCRIPTION.to_owned(),
            error.as_deref(),
            *saving,
            false,
        ),
        Some(Modal::RenamePeer {
            old_name,
            error,
            saving,
        }) => (
            "rename-peer",
            copy::RENAME_PEER_TITLE.to_owned(),
            copy::rename_peer_description(old_name),
            error.as_deref(),
            *saving,
            app.state.has_active_pairing(),
        ),
        _ => return,
    };

    let field = Field::new()
        .label(copy::RENAME_MACHINE_LABEL)
        .control(
            TextInput::new(&app.inputs.rename)
                .label(copy::RENAME_MACHINE_LABEL)
                .placeholder(copy::PEER_NAME_PLACEHOLDER)
                .width(None)
                .invalid(error.is_some())
                .disabled(saving || blocked_by_pairing)
                .autofocus()
                .on_edit(|app: &mut GuiApp| &mut app.inputs.rename)
                .on_change(|app: &mut GuiApp, _: &mut Tx| app.state.clear_rename_error())
                .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_rename(tx))
                .build(k)
                .key("rename-input"),
        )
        .error_opt(error)
        .build(k);

    let can_submit = !saving && !blocked_by_pairing && !app.inputs.rename.text.trim().is_empty();
    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .disabled(saving)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.close_modal();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("rename-cancel"),
        )
        .child(
            Button::new(copy::RENAME_SAVE)
                .variant(ButtonVariant::Submit)
                .press_on_return(true)
                .disabled(!can_submit)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_rename(tx))
                .build(k)
                .key("rename-submit"),
        );

    Dialog::new(key, title)
        .open(true)
        .description(description)
        .width(440.0)
        .fit()
        .body_padded(true)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.close_modal();
            app.dispatch(effects, tx);
        })
        .child(col().w_full().gap(12.0).child(field))
        .footer(footer)
        .build(k, layer);
}
