//! Pair a machine modal: create a code or type a code from the other machine.

use rune::{El, Tx, col, row};
use rune_kit::{Button, ButtonVariant, ControlSize, Dialog, Field, Kit, TextInput};

use crate::GuiApp;
use crate::state::{Modal, PairMode};
use crate::text as copy;

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::Pair { mode, code_error }) = &app.state.modal else {
        return;
    };

    let (body, footer) = match mode {
        PairMode::Choose => {
            let choices = row()
                .w_full()
                .gap(10.0)
                .child(
                    Button::new(copy::PAIR_CREATE_CODE)
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Large)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.start_pair_create_code();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .autofocus()
                        .key("pair-create-button"),
                )
                .child(
                    Button::new(copy::PAIR_TYPE_CODE)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Large)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.select_pair_type_code();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("pair-type-button"),
                );

            let footer = row().gap(8.0).child(
                Button::new(copy::CANCEL)
                    .variant(ButtonVariant::Neutral)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let effects = app.state.close_modal();
                        app.dispatch(effects, tx);
                    })
                    .build(k)
                    .key("pair-cancel"),
            );
            (col().w_full().gap(12.0).child(choices), footer)
        }
        PairMode::TypeCode => {
            let field = Field::new()
                .label(copy::CODE_FIELD_LABEL)
                .control(
                    TextInput::new(&app.inputs.code)
                        .label(copy::CODE_FIELD_LABEL)
                        .placeholder(copy::CODE_FIELD_PLACEHOLDER)
                        .width(None)
                        .invalid(code_error.is_some())
                        .autofocus()
                        .on_edit(|app: &mut GuiApp| &mut app.inputs.code)
                        .on_change(|app: &mut GuiApp, _: &mut Tx| {
                            app.state.clear_modal_code_error()
                        })
                        .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_pair_code(tx))
                        .build(k)
                        .key("pair-code-input"),
                )
                .error_opt(code_error.as_deref())
                .build(k);

            let can_submit = !app.inputs.code.text.trim().is_empty();
            let footer = row()
                .gap(8.0)
                .child(
                    Button::new(copy::CANCEL)
                        .variant(ButtonVariant::Neutral)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.close_modal();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("pair-cancel"),
                )
                .child(
                    Button::new(copy::PAIR_START)
                        .variant(ButtonVariant::Submit)
                        .press_on_return(true)
                        .disabled(!can_submit)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_pair_code(tx))
                        .build(k)
                        .key("pair-submit"),
                );
            (col().w_full().gap(12.0).child(field), footer)
        }
    };

    Dialog::new("pair", copy::PAIR_TITLE)
        .open(true)
        .description(copy::PAIR_DESCRIPTION)
        .width(460.0)
        .fit()
        .body_padded(true)
        .on_close_tx(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.close_modal();
            app.dispatch(effects, tx);
        })
        .child(body)
        .footer(footer)
        .build(k, layer);
}
