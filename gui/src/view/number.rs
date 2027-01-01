//! 6-digit confirmation number modal (Security Rule 2: cannot be skipped,
//! cannot be accepted by default, and never sees the expected remote number).

use rune::{El, TextStyle, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Dialog, Field, Kit, TextInput};

use crate::GuiApp;
use crate::state::{PendingQuestion, complete_number};
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(PendingQuestion::Number {
        operation,
        mine,
        attempts_left,
        ..
    }) = app.state.active_question()
    else {
        return;
    };

    let c = &k.c;
    let number_style = TextStyle {
        size: k.text_size(22.0),
        ..k.ty.mono
    }
    .lh(k.text_size(28.0));

    let own_number_row = row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(
            text(copy::NUMBER_READ_ALOUD)
                .font(k.ty.ui)
                .color(c.text_muted),
        )
        .child(spacer())
        .child(
            el().px(12.0)
                .py(6.0)
                .radius(k.radius.sm)
                .fill(c.bg_base)
                .border(1.0, c.border_base)
                .child(
                    text(mine.as_str())
                        .key("number-mine")
                        .font(number_style)
                        .color(c.text_strong),
                ),
        );

    let retry_error = (*attempts_left < 3).then_some(copy::NUMBER_MISMATCH_RETRY);
    let field = Field::new()
        .label(copy::NUMBER_TYPE_THEIRS)
        .control(
            TextInput::new(&app.inputs.number)
                .label(copy::NUMBER_TYPE_THEIRS)
                .placeholder(copy::NUMBER_PLACEHOLDER)
                .width(None)
                .invalid(retry_error.is_some())
                .autofocus()
                .on_edit(|app: &mut GuiApp| &mut app.inputs.number)
                .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_number(tx))
                .build(k)
                .key("number-input"),
        )
        .error_opt(retry_error)
        .build(k);

    let can_check = complete_number(&app.inputs.number.text).is_some();
    let footer = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(copy::number_attempts_left(*attempts_left))
                .key("number-attempts")
                .font(k.ty.caption())
                .color(c.text_muted),
        )
        .child(spacer())
        .child(
            Button::new(copy::CANCEL)
                .variant(ButtonVariant::Neutral)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.cancel_number(tx))
                .build(k)
                .key("number-cancel"),
        )
        .child(
            Button::new(copy::NUMBER_CHECK)
                .variant(ButtonVariant::Submit)
                .press_on_return(true)
                .disabled(!can_check)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_number(tx))
                .build(k)
                .key("number-check"),
        );

    Dialog::alert("number", copy::NUMBER_TITLE)
        .open(true)
        .description(operation.clone())
        .width(460.0)
        .fit()
        .body_padded(true)
        .close_button(false)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| app.cancel_number(tx))
        .child(col().w_full().gap(14.0).child(own_number_row).child(field))
        .footer(footer)
        .build(k, layer);
}
