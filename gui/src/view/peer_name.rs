//! Local peer name conflict dialog raised during pairing when the remote
//! machine's announced name is already taken, reserved, or invalid.

use rune::{El, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Dialog, Field, Kit, TextInput};

use crate::GuiApp;
use crate::errors::peer_name_issue_message;
use crate::state::PendingQuestion;
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(PendingQuestion::PeerName {
        issue,
        validation_error,
        ..
    }) = app.state.active_question()
    else {
        return;
    };

    let field = Field::new()
        .label(copy::PEER_NAME_LABEL)
        .control(
            TextInput::new(&app.inputs.peer_name)
                .label(copy::PEER_NAME_LABEL)
                .placeholder(copy::PEER_NAME_PLACEHOLDER)
                .width(None)
                .invalid(validation_error.is_some())
                .autofocus()
                .on_edit(|app: &mut GuiApp| &mut app.inputs.peer_name)
                .on_change(|app: &mut GuiApp, _: &mut Tx| app.state.clear_peer_name_error())
                .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_peer_name(tx))
                .build(k)
                .key("peer-name-input"),
        )
        .error_opt(validation_error.as_deref())
        .build(k);

    let can_submit = !app.inputs.peer_name.text.trim().is_empty();
    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.cancel_peer_name(tx))
                .build(k)
                .key("peer-name-cancel"),
        )
        .child(
            Button::new(copy::PEER_NAME_USE)
                .variant(ButtonVariant::Submit)
                .press_on_return(true)
                .disabled(!can_submit)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_peer_name(tx))
                .build(k)
                .key("peer-name-submit"),
        );

    Dialog::alert("peer-name", copy::PEER_NAME_TITLE)
        .open(true)
        .description(peer_name_issue_message(issue))
        .width(440.0)
        .fit()
        .body_padded(true)
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| app.cancel_peer_name(tx))
        .child(col().w_full().gap(12.0).child(field))
        .footer(footer)
        .build(k, layer);
}
