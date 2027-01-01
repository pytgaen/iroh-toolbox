//! Modal passphrase prompt backed by Rune's `SecretInput`.

use rune::{El, Tx, col, row, secret_input};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, Field, IconButton, IconButtonVariant, Kit,
};

use crate::GuiApp;
use crate::state::PendingQuestion;
use crate::text as copy;
use crate::view::control_edge;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(PendingQuestion::Passphrase { wrong_before, .. }) = app.state.active_question() else {
        return;
    };

    let c = &k.c;
    let invalid = *wrong_before;
    let focused = app.inputs.passphrase.is_focused();
    let revealed = app.inputs.passphrase.is_revealed();
    let can_submit = !app.inputs.passphrase.is_empty();

    let input = secret_input(&app.inputs.passphrase, k.ty.ui_compact)
        .key("passphrase-input")
        .label(copy::PASSPHRASE_LABEL)
        .placeholder(copy::PASSPHRASE_PLACEHOLDER, k.field_placeholder_color())
        .color(c.text_base)
        .caret(c.text_base, k.selection())
        .invalid(invalid)
        .autofocus()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .on_secret_edit(|app: &mut GuiApp| &mut app.inputs.passphrase)
        .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_passphrase(tx));

    let toggle_glyph = if revealed {
        k.glyph.eye_off
    } else {
        k.glyph.eye
    };
    let toggle_label = if revealed {
        copy::PASSPHRASE_HIDE
    } else {
        copy::PASSPHRASE_SHOW
    };
    let reveal_btn = IconButton::new(toggle_glyph)
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Regular)
        .label(toggle_label)
        .pressed(revealed)
        .press_on_return(true)
        .on_press(|app: &mut GuiApp| {
            app.inputs.passphrase.toggle_visibility();
        })
        .build(k)
        .key("passphrase-reveal");

    let mut box_el = row()
        .key("passphrase-box")
        .w_full()
        .min_h(32.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .fill(c.bg_base)
        .on_background_press(|_: &mut GuiApp, tx: &mut Tx| tx.focus("passphrase-input", false))
        .child(input)
        .child(reveal_btn);

    box_el = if invalid {
        box_el.outline(1.5, 0.0, c.danger.fg)
    } else if focused {
        box_el.outline(1.5, 0.0, c.border_focus)
    } else {
        box_el.border(1.0, control_edge(k))
    };

    let field = Field::new()
        .label(copy::PASSPHRASE_LABEL)
        .control(box_el)
        .error_opt(invalid.then_some(copy::PASSPHRASE_WRONG))
        .build(k);

    let footer = row()
        .gap(8.0)
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.cancel_passphrase(tx))
                .build(k)
                .key("passphrase-cancel"),
        )
        .child(
            Button::new(copy::PASSPHRASE_UNLOCK)
                .variant(ButtonVariant::Submit)
                .press_on_return(true)
                .disabled(!can_submit)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_passphrase(tx))
                .build(k)
                .key("passphrase-unlock"),
        );

    Dialog::alert("passphrase", copy::PASSPHRASE_TITLE)
        .open(true)
        .description(copy::PASSPHRASE_DESCRIPTION)
        .width(440.0)
        .fit()
        .body_padded(true)
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| app.cancel_passphrase(tx))
        .child(col().w_full().gap(12.0).child(field))
        .footer(footer)
        .build(k, layer);
}
