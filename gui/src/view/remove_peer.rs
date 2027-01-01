//! Confirmation modal before removing a paired machine.
//!
//! "Cancel" is autofocused and the default button; "Remove" is destructive and
//! never triggered by Enter (`press_on_return(false)`).

use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::GuiApp;
use crate::state::Modal;
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::RemovePeer {
        name,
        error,
        removing,
    }) = &app.state.modal
    else {
        return;
    };

    let c = &k.c;
    let blocked = *removing || app.state.has_active_pairing();
    let mut body = col().w_full().gap(8.0);
    if let Some(err) = error {
        body = body.child(
            text(err.as_str())
                .key("remove-peer-error")
                .role("alert")
                .font(k.ty.small_medium)
                .color(c.danger.fg)
                .wrap(),
        );
    }

    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::REMOVE_CONFIRM)
                .variant(ButtonVariant::Danger)
                .disabled(blocked)
                .press_on_return(false)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.answer_remove_peer(true);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("remove-peer-confirm"),
        )
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .disabled(*removing)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.answer_remove_peer(false);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .autofocus()
                .default_button()
                .key("remove-peer-cancel"),
        );

    Dialog::alert("remove-peer", copy::remove_peer_title(name))
        .open(true)
        .description(copy::remove_peer_description(name))
        .width(440.0)
        .fit()
        .body_padded(error.is_some())
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.answer_remove_peer(false);
            app.dispatch(effects, tx);
        })
        .child(body)
        .footer(footer)
        .build(k, layer);
}
