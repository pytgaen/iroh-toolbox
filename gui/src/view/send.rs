//! Send and Share use the same file or folder, with an explicit final action.

use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::main_screen::{send_drop_zone, transfer_card};
use crate::GuiApp;
use crate::state::{FileMode, TransferKind, safe_path_name};
use crate::text as copy;

pub(super) fn pair_prompt(app: &GuiApp, k: &Kit, message: &str) -> El {
    col()
        .w_full()
        .items_center()
        .gap(12.0)
        .py(16.0)
        .child(text(message).font(k.ty.ui).color(k.c.text_base).wrap())
        .child(
            Button::new(copy::PAIR_BUTTON)
                .variant(ButtonVariant::Contrast)
                .disabled(app.state.has_active_pairing() || app.state.quitting)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.open_pair_modal();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("files-pair"),
        )
}

fn choice(label: &str, selected: bool) -> Button {
    Button::new(label)
        .variant(if selected {
            ButtonVariant::Contrast
        } else {
            ButtonVariant::Neutral
        })
        .pressed(selected)
        .press_on_return(true)
}

/// A target on Send, or the machine offering an item on Fetch.
pub(super) fn machines(app: &GuiApp, k: &Kit, fetch: bool) -> El {
    let files = &app.state.files;
    let selected = if fetch { &files.source } else { &files.target };
    let mut choices = row()
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .role("group")
        .label(if fetch {
            copy::FETCH_FROM_MACHINE
        } else {
            copy::SEND_TO_MACHINE_HEADING
        });
    if !fetch {
        choices = choices.child(
            choice(copy::SEND_WITH_CODE_OPTION, selected.is_none())
                .on_press(|app: &mut GuiApp| app.state.files.target = None)
                .build(k)
                .key("send-with-code-button"),
        );
    }
    for (i, peer) in app.state.peers.iter().enumerate() {
        let name = peer.name.clone();
        choices = choices.child(
            choice(&name, selected.as_ref() == Some(&name))
                .on_press(move |app: &mut GuiApp| {
                    if fetch {
                        app.state.files.source = Some(name.clone());
                    } else {
                        app.state.files.target = Some(name.clone());
                    }
                })
                .build(k)
                .key(format!(
                    "{}-peer-option-{i}",
                    if fetch { "fetch" } else { "send" }
                )),
        );
    }
    choices
}

pub fn build(app: &GuiApp, k: &Kit, compact: bool) -> El {
    let state = &app.state;
    let files = &state.files;
    let share = files.mode == FileMode::Share;
    let mut body = col()
        .key(if share { "share-entry" } else { "send-entry" })
        .w_full()
        .gap(if compact { 8.0 } else { 14.0 });
    if share {
        if let Some(offer) = state
            .transfers
            .iter()
            .find(|t| t.is_running() && matches!(t.kind, TransferKind::OfferToPeers { .. }))
        {
            return body.child(transfer_card(app, offer, k)).child(
                text(copy::SHARE_FETCH_HINT)
                    .font(k.ty.ui)
                    .color(k.c.text_muted)
                    .wrap(),
            );
        }
        if state.peers.is_empty() {
            return pair_prompt(app, k, copy::SHARE_PAIR_HINT);
        }
    }
    body = body.child(if let Some(path) = &files.item {
        row()
            .key("selected-item")
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(8.0)
            .center_y()
            .fill(k.c.layer_01)
            .radius(k.radius.md)
            .border(1.0, k.c.border_muted)
            .border_layout()
            .child(
                text(safe_path_name(path))
                    .font(k.ty.ui_medium)
                    .color(k.c.text_strong)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .truncate_middle(),
            )
            .child(
                Button::new(copy::REMOVE_SELECTION)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp| app.state.files.item = None)
                    .build(k)
                    .key("clear-item"),
            )
    } else {
        send_drop_zone(app, k)
    });
    let (heading, choices, hint, action) = if share {
        let repeat = files.keep_sharing;
        (
            copy::SEND_SHARE_HEADING,
            row()
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .child(
                    choice(copy::SEND_OFFER_ONCE_OPTION, !repeat)
                        .on_press(|app: &mut GuiApp| app.state.files.keep_sharing = false)
                        .build(k)
                        .key("send-offer-once-button"),
                )
                .child(
                    choice(copy::SEND_OFFER_SHARE_OPTION, repeat)
                        .on_press(|app: &mut GuiApp| app.state.files.keep_sharing = true)
                        .build(k)
                        .key("send-offer-share-button"),
                ),
            if repeat {
                copy::SEND_OFFER_SHARE_DESCRIPTION
            } else {
                copy::SEND_OFFER_ONCE_DESCRIPTION
            }
            .to_owned(),
            copy::START_SHARING.to_owned(),
        )
    } else {
        let (hint, action) = match &files.target {
            None => (
                copy::SEND_WITH_CODE_DESCRIPTION.to_owned(),
                copy::CREATE_CODE.to_owned(),
            ),
            Some(name) => (copy::send_hint(name), copy::send_action(name)),
        };
        (
            copy::SEND_TO_MACHINE_HEADING,
            machines(app, k, false),
            hint,
            action,
        )
    };
    body.child(text(heading).font(k.ty.ui_medium).color(k.c.text_strong))
        .child(choices)
        .child(text(hint).font(k.ty.caption()).color(k.c.text_muted).wrap())
        .child(
            row().w_full().child(spacer()).child(
                Button::new(action)
                    .variant(ButtonVariant::Contrast)
                    .press_on_return(true)
                    .disabled(files.item.is_none() || state.quitting)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let state = &mut app.state;
                        let effects = if state.files.mode == FileMode::Share {
                            state.confirm_offer_to_peers(state.files.keep_sharing)
                        } else if let Some(peer) = state.files.target.clone() {
                            state.confirm_send_to_peer(peer)
                        } else {
                            state.confirm_send_with_code()
                        };
                        app.dispatch(effects, tx);
                    })
                    .build(k)
                    .key("send-confirm"),
            ),
        )
}
