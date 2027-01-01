//! Quit confirmation modal shown when closing the window while transfers or pairings run.
//!
//! "Cancel" is autofocused and the default button; "Stop and quit" is destructive and
//! never triggered by Enter (`press_on_return(false)`).

use rune::{El, Tx, row};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::GuiApp;
use crate::state::Modal;
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::QuitConfirm { active }) = &app.state.modal else {
        return;
    };
    let title = copy::quit_title(
        active.transfers,
        active.pairings,
        active.shares,
        active.chat,
    );
    let description = if active.chat && active.total() == 1 {
        copy::QUIT_CHAT_DESCRIPTION
    } else {
        copy::QUIT_DESCRIPTION
    };

    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::QUIT_CONFIRM)
                .variant(ButtonVariant::Danger)
                .press_on_return(false)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let now = tx.clock();
                    let effects = app.state.answer_quit(true, now);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("quit-confirm"),
        )
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let now = tx.clock();
                    let effects = app.state.answer_quit(false, now);
                    app.dispatch(effects, tx);
                })
                .build(k)
                .autofocus()
                .default_button()
                .key("quit-cancel"),
        );

    Dialog::alert("quit-confirm", title)
        .open(true)
        .description(description)
        .width(440.0)
        .fit()
        .body_padded(false)
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let now = tx.clock();
            let effects = app.state.answer_quit(false, now);
            app.dispatch(effects, tx);
        })
        .footer(footer)
        .build(k, layer);
}
