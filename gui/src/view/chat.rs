//! Chat tab: private two-person end-to-end encrypted chat and inline file offers.

use iroh_toolbox::app::{self, ChatAdmission, ChatOfferStatus, RelayInfo, Step};
use rune::{El, Key, Mods, ScrollSpec, TextStyle, Tx, col, el, row, spacer, text};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, Callout, ControlSize, Dialog, Field, Kit, Progress,
    TextArea, TextInput,
};

use crate::GuiApp;
use crate::errors::{ErrorNotice, step_label};
use crate::state::{
    ChatOfferItem, ChatSessionState, ChatStartMode, ChatTimelineItem, Modal, chat_sender_label,
};
use crate::text as copy;

/// The transcript takes the height the window leaves, and never less than this.
const MIN_TRANSCRIPT_HEIGHT: f32 = 120.0;

pub(super) fn leave_confirmation(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    if !matches!(app.state.modal, Some(Modal::LeaveChat { .. })) {
        return;
    }
    let cancel = |app: &mut GuiApp, tx: &mut Tx| {
        let effects = app.state.close_modal();
        app.dispatch(effects, tx);
    };
    Dialog::alert("chat-leave-dialog", copy::CHAT_LEAVE_TITLE)
        .open(true)
        .fit()
        .width(430.0)
        .close_button(false)
        .description(copy::CHAT_LEAVE_DESCRIPTION)
        .on_close_tx(cancel)
        .footer(
            row()
                .gap(8.0)
                .child(
                    Button::new(copy::CANCEL)
                        .variant(ButtonVariant::Neutral)
                        .press_on_return(true)
                        .on_press(cancel)
                        .build(k)
                        .autofocus()
                        .default_button()
                        .key("chat-leave-cancel"),
                )
                .child(
                    Button::new(copy::CHAT_LEAVE_BUTTON)
                        .variant(ButtonVariant::Danger)
                        .press_on_return(false)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.confirm_leave_chat();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("chat-leave-confirm"),
                ),
        )
        .build(k, layer);
}

pub fn build(app: &GuiApp, k: &Kit, compact: bool) -> El {
    let mut panel = col()
        .key("chat-panel")
        .role("tabpanel")
        .label(copy::TAB_CHAT)
        .w_full()
        .grow(1.0)
        .gap(14.0);

    match &app.state.chat.session {
        ChatSessionState::Idle => {
            panel = panel.child(idle_setup(app, None, k, compact));
        }
        ChatSessionState::Error {
            notice,
            details_expanded,
            info_note,
        } => {
            panel = panel.child(idle_setup(
                app,
                Some((notice, *details_expanded, info_note.as_deref())),
                k,
                compact,
            ));
        }
        ChatSessionState::Starting {
            mode,
            step,
            code,
            code_not_visible,
            info_note,
            stopping,
            ..
        } => {
            panel = panel.child(starting_view(
                app,
                mode,
                *step,
                code.as_ref(),
                *code_not_visible,
                info_note.as_deref(),
                *stopping,
                k,
            ));
        }
        ChatSessionState::Active {
            admission,
            reconnecting,
            items,
            notice,
            stopping,
            ..
        } => {
            panel = panel.child(session_view(
                app,
                Some(admission),
                items,
                true,
                *reconnecting,
                notice.as_deref(),
                None,
                *stopping,
                k,
            ));
        }
        ChatSessionState::Ended {
            admission,
            items,
            reason,
            ..
        } => {
            panel = panel.child(session_view(
                app,
                admission.as_ref(),
                items,
                false,
                false,
                None,
                Some(reason.as_str()),
                false,
                k,
            ));
        }
    }

    panel
}

static LAPTOP: rune::Icon = rune::Icon {
    name: "laptop",
    view: 24.0,
    body: r#"<path d="M4 16V5h16v11M2 19h20l-2-3H4Z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>"#,
};
static KEY: rune::Icon = rune::Icon {
    name: "key",
    view: 24.0,
    body: r#"<path d="M21 7a5 5 0 1 1-10 0 5 5 0 1 1 10 0Zm-9 4L3 20v1h4v-3h3l4-6M17 6h.1" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>"#,
};
static JOIN: rune::Icon = rune::Icon {
    name: "join",
    view: 24.0,
    body: r#"<path d="M14 4h6v16h-6M3 12h12m-5-5 5 5-5 5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/>"#,
};

fn chat_option(
    k: &Kit,
    compact: bool,
    icon: &'static rune::Icon,
    title: &str,
    description: &str,
    disabled: bool,
) -> El {
    let c = &k.c;
    let size = if compact { 30.0 } else { 40.0 };
    let accent = super::accent(k);
    row()
        .w_full()
        .gap(12.0)
        .center_y()
        .px(if compact { 10.0 } else { 16.0 })
        .py(if compact { 8.0 } else { 16.0 })
        .radius(k.radius.lg)
        .fill(c.layer_01)
        .hover_fill(c.surface_hover)
        .border(1.0, super::control_edge(k))
        .border_layout()
        .role("button")
        .label(title)
        .description(description)
        .disabled(disabled)
        .focusable(!disabled)
        .press_on_return()
        .focus_ring(2.0, 2.0, c.border_focus)
        .child(
            el().size(size, size)
                .center()
                .radius(k.radius.md)
                .fill(c.layer_01.mix(accent, 0.12))
                .child(rune::icon(icon, 20.0).color(if disabled { c.text_muted } else { accent })),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(k.ty.ui_medium).color(if disabled {
                    c.text_muted
                } else {
                    c.text_strong
                }))
                .child(
                    text(description)
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap(),
                ),
        )
        .child(rune::icon(&rune_kit::glyphs::CHEVRON_RIGHT, 16.0).color(c.text_muted))
}

fn separator(k: &Kit) -> El {
    row()
        .w_full()
        .center_y()
        .gap(12.0)
        .child(el().grow(1.0).h(1.0).fill(k.c.border_base))
        .child(text(copy::OR).font(k.ty.caption()).color(k.c.text_muted))
        .child(el().grow(1.0).h(1.0).fill(k.c.border_base))
}

fn idle_setup(
    app: &GuiApp,
    error: Option<(&ErrorNotice, bool, Option<&str>)>,
    k: &Kit,
    compact: bool,
) -> El {
    let c = &k.c;
    let direct_only = app
        .state
        .machine
        .as_ref()
        .is_some_and(|m| m.relay == RelayInfo::DirectOnly);
    let no_peers = app.state.peers.is_empty();
    let disabled = app.state.quitting;

    let mut root = col()
        .key("chat-setup")
        .w_full()
        .gap(if compact { 7.0 } else { 14.0 });

    if let Some((notice, expanded, info_note)) = error {
        root = root.child(chat_error_callout(
            notice,
            expanded,
            info_note,
            app.state.chat.can_retry() && !disabled,
            k,
        ));
    }

    if !app.state.chat.joining {
        let peers_hint = if no_peers {
            copy::CHAT_PAIR_FIRST
        } else {
            copy::CHAT_WAIT_PEERS_NOTE
        };
        let code_hint = if direct_only {
            copy::CHAT_DIRECT_ONLY_CODE_NOTE
        } else if no_peers {
            copy::CHAT_GUEST_NOTE
        } else {
            copy::CHAT_OPEN_PEERS_NOTE
        };
        let join_hint = if direct_only {
            copy::CHAT_JOIN_DIRECT
        } else if no_peers {
            copy::CHAT_JOIN_NO_PEERS
        } else {
            copy::CHAT_JOIN_HINT
        };
        return root
            .child(
                col()
                    .gap(3.0)
                    .child(
                        text(copy::CHAT_START_HEADING)
                            .font(
                                TextStyle {
                                    size: k.text_size(if compact { 16.0 } else { 19.0 }),
                                    ..k.ty.ui_medium
                                }
                                .lh(k.text_size(24.0)),
                            )
                            .color(c.text_strong),
                    )
                    .child(
                        text(copy::CHAT_START_DESCRIPTION)
                            .font(k.ty.ui)
                            .color(c.text_muted),
                    ),
            )
            .child(
                chat_option(
                    k,
                    compact,
                    &LAPTOP,
                    copy::CHAT_WAIT_PEERS_BUTTON,
                    peers_hint,
                    disabled || no_peers,
                )
                .key("chat-serve-peers")
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.start_chat_serve_peers_only();
                    app.dispatch(fx, tx);
                }),
            )
            .child(
                chat_option(
                    k,
                    compact,
                    &KEY,
                    copy::CHAT_OPEN_CODE_BUTTON,
                    code_hint,
                    disabled || direct_only,
                )
                .key("chat-serve-code")
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.start_chat_serve_code();
                    app.dispatch(fx, tx);
                }),
            )
            .child(separator(k))
            .child(
                chat_option(
                    k,
                    compact,
                    &JOIN,
                    copy::CHAT_JOIN_HEADING,
                    join_hint,
                    disabled || (direct_only && no_peers),
                )
                .key("chat-open-join")
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    app.state.open_chat_join();
                    tx.scroll_to("main-scroll", 0.0, 0.0);
                    if app.state.peers.is_empty() {
                        tx.focus_when_shown("chat-code-input", true);
                    } else {
                        tx.focus_when_shown("chat-join-back", true);
                    }
                }),
            );
    }

    root = root.child(
        Button::new(copy::BACK)
            .variant(ButtonVariant::Ghost)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| app.close_chat_join(tx))
            .build(k)
            .key("chat-join-back"),
    );
    let mut join_card = col()
        .key("chat-join-section")
        .role("region")
        .label(copy::CHAT_JOIN_HEADING)
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(k.radius.md)
        .fill(c.layer_01)
        .border(1.0, c.border_muted)
        .border_layout()
        .child(
            text(copy::CHAT_JOIN_HEADING)
                .font(k.ty.ui_medium)
                .color(c.text_strong),
        );

    join_card = join_card.child(
        text(copy::CHAT_HOST_FIRST)
            .font(k.ty.caption())
            .color(c.text_muted)
            .wrap(),
    );
    if !no_peers {
        join_card = join_card.child(
            text(copy::CHAT_JOIN_PEER_LABEL)
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );
        let mut chips = row()
            .key("chat-peer-group")
            .role("group")
            .label(copy::CHAT_JOIN_PEER_LABEL)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(6.0)
            .flex_wrap();
        for (i, peer) in app.state.peers.iter().enumerate() {
            let selected = app.state.chat.selected_peer.as_deref() == Some(peer.name.as_str());
            let name = peer.name.clone();
            chips = chips.child(
                Button::new(peer.name.as_str())
                    .variant(if selected {
                        ButtonVariant::Contrast
                    } else {
                        ButtonVariant::Neutral
                    })
                    .control_size(ControlSize::Regular)
                    .pressed(selected)
                    .disabled(disabled)
                    .press_on_return(true)
                    .on_press(move |app: &mut GuiApp| app.state.select_chat_peer(name.clone()))
                    .build(k)
                    .key(format!("chat-peer-{i}")),
            );
        }
        join_card = join_card.child(
            row().w_full().center_y().gap(8.0).child(chips).child(
                Button::new(copy::CHAT_JOIN_PEER_BUTTON)
                    .variant(ButtonVariant::Contrast)
                    .disabled(disabled || app.state.chat.selected_peer.is_none())
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.start_chat_connect_peer();
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("chat-join-peer"),
            ),
        );
    }

    if direct_only {
        return root.child(
            join_card.child(
                text(copy::CHAT_DIRECT_ONLY_CODE_NOTE)
                    .font(k.ty.caption())
                    .color(c.text_muted)
                    .wrap(),
            ),
        );
    }
    if !no_peers {
        join_card = join_card.child(separator(k));
    }

    let code_can_submit = !disabled && !direct_only && !app.inputs.chat_code.text.trim().is_empty();
    let code_row = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            el().grow(1.0).shrink().min_w(0.0).child(
                TextInput::new(&app.inputs.chat_code)
                    .label(copy::CHAT_JOIN_CODE_LABEL)
                    .placeholder(copy::CHAT_JOIN_CODE_PLACEHOLDER)
                    .width(None)
                    .disabled(disabled || direct_only)
                    .invalid(app.state.chat.code_error.is_some())
                    .on_edit(|app: &mut GuiApp| &mut app.inputs.chat_code)
                    .on_change(|app: &mut GuiApp, _: &mut Tx| app.state.clear_chat_code_error())
                    .on_key_preview(|app: &mut GuiApp, event, tx| {
                        event.key == Key::Escape && event.mods == Mods::default() && app.go_back(tx)
                    })
                    .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.submit_chat_code(tx))
                    .build(k)
                    .key("chat-code-input"),
            ),
        )
        .child(
            Button::new(copy::CHAT_JOIN_CODE_BUTTON)
                .variant(ButtonVariant::Contrast)
                .disabled(!code_can_submit)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.submit_chat_code(tx))
                .build(k)
                .key("chat-join-code"),
        );

    let code_field = Field::new()
        .label(copy::CHAT_JOIN_CODE_LABEL)
        .control(code_row)
        .error_opt(app.state.chat.code_error.as_deref())
        .build(k);

    join_card = join_card.child(code_field);

    root.child(join_card)
}

#[allow(clippy::too_many_arguments)]
fn starting_view(
    app: &GuiApp,
    mode: &ChatStartMode,
    step: Step,
    code: Option<&app::Code>,
    code_not_visible: bool,
    info_note: Option<&str>,
    stopping: bool,
    k: &Kit,
) -> El {
    let c = &k.c;
    let status = if stopping {
        copy::STOPPING.to_owned()
    } else {
        match mode {
            ChatStartMode::ServePeersOnly if step == Step::WaitingForPeer => {
                copy::CHAT_WAITING_PEERS_STATUS.to_owned()
            }
            ChatStartMode::ConnectPeer { peer } => {
                copy::chat_starting_peer(peer, &step_label(step, Some(peer), false))
            }
            _ => step_label(step, None, false),
        }
    };

    let mut card = col()
        .key("chat-starting")
        .w_full()
        .px(14.0)
        .py(14.0)
        .gap(12.0)
        .radius(k.radius.md)
        .fill(c.layer_01)
        .border(1.0, c.border_muted)
        .border_layout()
        .child(
            row()
                .w_full()
                .center_y()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(copy::TAB_CHAT)
                                .font(k.ty.ui_medium)
                                .color(c.text_strong),
                        )
                        .child(
                            text(status)
                                .key("chat-starting-status")
                                .font(k.ty.caption())
                                .color(c.text_muted)
                                .wrap(),
                        ),
                )
                .child(
                    Button::new(copy::STOP)
                        .variant(ButtonVariant::Neutral)
                        .disabled(stopping)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let fx = app.state.stop_or_leave_chat();
                            app.dispatch(fx, tx);
                        })
                        .build(k)
                        .key("chat-stop-starting"),
                ),
        );

    if let Some(code) = code {
        let words_style = TextStyle {
            size: k.text_size(18.0),
            ..k.ty.mono
        }
        .lh(k.text_size(24.0));
        let spaced = code.as_str().replace('-', "   ");

        let mut footer = row().w_full().center_y().gap(8.0).flex_wrap();
        if let Some(secs) = app.state.chat.remaining_code_secs(app.state.clock) {
            footer = footer.child(
                Badge::new(copy::code_time_left(secs))
                    .variant(BadgeVariant::Neutral)
                    .build(k)
                    .key("chat-code-countdown"),
            );
        }
        footer = footer.child(
            text(copy::CHAT_CODE_HINT)
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );

        card = card.child(
            col()
                .key("chat-code-box")
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(k.radius.md)
                .fill(c.bg_base)
                .border(1.0, c.border_base)
                .border_layout()
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(10.0)
                        .child(
                            text(spaced)
                                .key("chat-code-words")
                                .font(words_style)
                                .color(c.text_strong)
                                .wrap()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0),
                        )
                        .child(
                            Button::new(copy::COPY_CODE)
                                .variant(ButtonVariant::Neutral)
                                .control_size(ControlSize::Regular)
                                .disabled(stopping)
                                .press_on_return(true)
                                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                                    let fx = app.state.copy_chat_code();
                                    app.dispatch(fx, tx);
                                })
                                .build(k)
                                .key("chat-code-copy"),
                        ),
                )
                .child(footer),
        );

        if code_not_visible {
            card = card.child(
                Callout::warning()
                    .description(copy::CODE_NOT_VISIBLE_WARNING)
                    .build(k)
                    .key("chat-code-not-visible"),
            );
        }
    } else {
        card = card.child(
            Progress::new(None)
                .label(copy::TAB_CHAT)
                .build(k)
                .key("chat-starting-progress"),
        );
    }

    if let Some(note) = info_note {
        card = card.child(
            text(note)
                .key("chat-starting-info-note")
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );
    }

    card
}

#[allow(clippy::too_many_arguments)]
fn session_view(
    app: &GuiApp,
    admission: Option<&ChatAdmission>,
    items: &[ChatTimelineItem],
    active: bool,
    reconnecting: bool,
    notice: Option<&str>,
    ended_reason: Option<&str>,
    stopping: bool,
    k: &Kit,
) -> El {
    let c = &k.c;
    let sender_label = admission
        .map(chat_sender_label)
        .unwrap_or(copy::CHAT_PEER_FALLBACK);

    let admission_text = match admission {
        Some(ChatAdmission::PairedMachine { peer }) => copy::chat_admission_peer(peer),
        Some(ChatAdmission::Code) | None => copy::CHAT_ADMISSION_CODE.to_owned(),
    };
    let status_badge = if !active {
        Badge::new(copy::CHAT_ENDED_BADGE)
            .variant(BadgeVariant::Neutral)
            .build(k)
            .key("chat-status-badge")
    } else if reconnecting {
        Badge::new(copy::CHAT_RECONNECTING)
            .variant(BadgeVariant::Warning)
            .build(k)
            .key("chat-status-badge")
    } else {
        Badge::new(copy::CHAT_CONNECTED)
            .variant(BadgeVariant::Success)
            .build(k)
            .key("chat-status-badge")
    };

    let action_btn = if active {
        Button::new(copy::CHAT_LEAVE_BUTTON)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Regular)
            .disabled(stopping || app.state.quitting)
            .press_on_return(false)
            .on_press(|app: &mut GuiApp| app.state.open_leave_chat())
            .build(k)
            .key("chat-leave")
    } else {
        Button::new(copy::CHAT_NEW_BUTTON)
            .variant(ButtonVariant::Contrast)
            .control_size(ControlSize::Regular)
            .disabled(app.state.quitting)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let fx = app.state.reset_chat();
                app.dispatch(fx, tx);
            })
            .build(k)
            .key("chat-new")
    };

    let header_bar = row()
        .key("chat-session-header")
        .w_full()
        .center_y()
        .gap(8.0)
        .flex_wrap()
        .child(
            Badge::new(admission_text)
                .variant(BadgeVariant::Neutral)
                .build(k)
                .key("chat-admission-badge"),
        )
        .child(status_badge)
        .child(spacer())
        .child(action_btn);

    let mut log_inner = col().w_full().px(10.0).py(10.0).gap(8.0);
    if items.is_empty() {
        log_inner = log_inner.child(
            text(copy::CHAT_EMPTY_TRANSCRIPT)
                .key("chat-empty-note")
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );
    } else {
        for (i, item) in items.iter().enumerate() {
            match item {
                ChatTimelineItem::Message {
                    text: body,
                    incoming,
                    acked,
                    ..
                } => {
                    log_inner = log_inner.child(message_bubble(
                        i,
                        sender_label,
                        body,
                        *incoming,
                        *acked,
                        k,
                    ));
                }
                ChatTimelineItem::Offer(offer) => {
                    log_inner = log_inner.child(offer_card(
                        app,
                        sender_label,
                        offer,
                        active && !stopping && !app.state.quitting,
                        k,
                    ));
                }
                ChatTimelineItem::System(msg) => {
                    log_inner = log_inner.child(
                        row()
                            .key(format!("chat-sys-{i}"))
                            .w_full()
                            .justify_center()
                            .py(2.0)
                            .child(
                                text(msg.as_str())
                                    .font(k.ty.caption())
                                    .color(c.text_muted)
                                    .wrap(),
                            ),
                    );
                }
            }
        }
    }

    let transcript = col()
        .key("chat-transcript")
        .role("log")
        .label(copy::CHAT_TRANSCRIPT_LABEL)
        .w_full()
        .grow(1.0)
        .min_h(MIN_TRANSCRIPT_HEIGHT)
        .radius(k.radius.md)
        .fill(c.layer_01)
        .border(1.0, c.border_muted)
        .border_layout()
        .scroll(ScrollSpec { stick_bottom: true })
        .child(log_inner);

    let mut view = col()
        .key("chat-session")
        .w_full()
        .grow(1.0)
        .gap(10.0)
        .child(header_bar)
        .child(k.scroll_bar(transcript));

    if let Some(msg) = notice {
        view = view.child(
            Callout::warning()
                .description(msg.to_owned())
                .action(
                    Button::new(copy::DISMISS)
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Regular)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp| app.state.dismiss_chat_notice())
                        .build(k)
                        .key("chat-notice-dismiss"),
                )
                .build(k)
                .key("chat-notice"),
        );
    }

    if active {
        let can_send =
            !stopping && !app.state.quitting && !app.inputs.chat_draft.text.trim().is_empty();
        let can_attach = !stopping
            && !reconnecting
            && !app.state.quitting
            && !app.state.chat.has_pending_outgoing_offer();

        let composer = TextArea::new(&app.inputs.chat_draft)
            .label(copy::CHAT_COMPOSER_LABEL)
            .placeholder(copy::CHAT_COMPOSER_PLACEHOLDER)
            .auto_grow(1, 4)
            .width(None)
            .disabled(stopping || app.state.quitting)
            .indent_with_tab(false)
            .on_edit(|app: &mut GuiApp| &mut app.inputs.chat_draft)
            .on_submit(|app: &mut GuiApp, tx: &mut Tx| app.send_chat_draft(tx))
            .build(k)
            .key("chat-composer");

        let controls = row()
            .w_full()
            .center_y()
            .gap(8.0)
            .flex_wrap()
            .child(
                Button::new(copy::CHAT_ATTACH_FILE)
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Regular)
                    .disabled(!can_attach)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.request_chat_attach_file();
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("chat-attach-file"),
            )
            .child(
                Button::new(copy::CHAT_ATTACH_FOLDER)
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Regular)
                    .disabled(!can_attach)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.request_chat_attach_folder();
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("chat-attach-folder"),
            )
            .child(spacer())
            .child(
                Button::new(copy::CHAT_SEND_BUTTON)
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Regular)
                    .disabled(!can_send)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| app.send_chat_draft(tx))
                    .build(k)
                    .key("chat-send"),
            );

        view = view.child(
            col()
                .key("chat-composer-box")
                .w_full()
                .gap(8.0)
                .child(composer)
                .child(controls),
        );
    } else if let Some(reason) = ended_reason {
        view = view.child(
            text(reason)
                .key("chat-ended-reason")
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );
    }

    view
}

fn message_bubble(
    index: usize,
    sender_label: &str,
    body: &str,
    incoming: bool,
    acked: bool,
    k: &Kit,
) -> El {
    let c = &k.c;
    let who = if incoming {
        sender_label
    } else {
        copy::CHAT_YOU_LABEL
    };

    let mut meta = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(text(who).font(k.ty.caption()).color(if incoming {
            c.text_muted
        } else {
            c.text_strong
        }));
    if !incoming {
        meta = meta.child(spacer()).child(
            text(if acked {
                copy::CHAT_DELIVERED_LABEL
            } else {
                copy::CHAT_SENT_LABEL
            })
            .font(k.ty.caption())
            .color(c.text_muted),
        );
    }

    let card = col()
        .key(format!("chat-msg-{index}"))
        .max_w(520.0)
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .radius(k.radius.md)
        .fill(if incoming { c.bg_base } else { c.layer_02 })
        .border(1.0, c.border_muted)
        .border_layout()
        .child(meta)
        .child(text(body).font(k.ty.ui).color(c.text_base).wrap_anywhere());

    let mut line = row().w_full();
    if !incoming {
        line = line.child(spacer());
    }
    line.child(card)
}

fn offer_card(
    app: &GuiApp,
    sender_label: &str,
    offer: &ChatOfferItem,
    can_interact: bool,
    k: &Kit,
) -> El {
    let c = &k.c;
    let offer_id = offer.id;
    let dir_tag = if offer.outgoing { "out" } else { "in" };
    let title = if offer.outgoing {
        copy::chat_offer_outgoing_title(&offer.name)
    } else {
        copy::chat_offer_incoming_title(sender_label, &offer.name)
    };

    let mut card = col()
        .key(format!("chat-offer-{dir_tag}-{offer_id}"))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(k.radius.md)
        .fill(c.bg_base)
        .border(1.0, c.border_base)
        .border_layout();

    let mut header = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        text(title)
            .font(k.ty.ui_medium)
            .color(c.text_strong)
            .wrap_anywhere(),
    );
    if offer.files > 0 {
        header = header.child(
            text(copy::chat_offer_meta(
                &app::format_size(offer.bytes),
                &app::format_file_count(offer.files),
            ))
            .font(k.ty.caption())
            .color(c.text_muted),
        );
    }

    let mut top = row().w_full().center_y().gap(8.0).child(header);

    match &offer.status {
        ChatOfferStatus::Preparing { name } => {
            if can_interact && offer.outgoing {
                top = top.child(
                    Button::new(copy::CANCEL)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let fx = app.state.cancel_chat_outgoing_offer();
                            app.dispatch(fx, tx);
                        })
                        .build(k)
                        .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                );
            }
            card = card.child(top).child(
                Progress::new(None)
                    .label(copy::chat_offer_preparing(name))
                    .build(k),
            );
        }
        ChatOfferStatus::Pending => {
            if !offer.outgoing {
                top = top
                    .child(
                        Button::new(copy::CHAT_ACCEPT_BUTTON)
                            .variant(ButtonVariant::Contrast)
                            .control_size(ControlSize::Regular)
                            .disabled(!can_interact)
                            .press_on_return(true)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.request_accept_chat_offer(offer_id);
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-accept-{offer_id}")),
                    )
                    .child(
                        Button::new(copy::CHAT_REFUSE_BUTTON)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .disabled(!can_interact)
                            .press_on_return(false)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.reject_chat_offer(offer_id);
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-refuse-{offer_id}")),
                    );
                card = card.child(top);
            } else {
                if can_interact {
                    top = top.child(
                        Button::new(copy::CANCEL)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.cancel_chat_outgoing_offer();
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                    );
                }
                card = card.child(top).child(
                    text(copy::CHAT_OFFER_WAITING)
                        .font(k.ty.caption())
                        .color(c.text_muted),
                );
            }
        }
        ChatOfferStatus::Accepted => {
            if can_interact {
                if offer.outgoing {
                    top = top.child(
                        Button::new(copy::CANCEL)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.cancel_chat_outgoing_offer();
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                    );
                } else {
                    top = top.child(
                        Button::new(copy::CANCEL)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.reject_chat_offer(offer_id);
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                    );
                }
            }
            card = card.child(top).child(
                Progress::new(None)
                    .label(copy::CHAT_OFFER_ACCEPTED)
                    .build(k),
            );
        }
        ChatOfferStatus::Transferring { done, total } => {
            if can_interact {
                if offer.outgoing {
                    top = top.child(
                        Button::new(copy::CANCEL)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.cancel_chat_outgoing_offer();
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                    );
                } else {
                    top = top.child(
                        Button::new(copy::CANCEL)
                            .variant(ButtonVariant::Neutral)
                            .control_size(ControlSize::Regular)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let fx = app.state.reject_chat_offer(offer_id);
                                app.dispatch(fx, tx);
                            })
                            .build(k)
                            .key(format!("chat-offer-cancel-{dir_tag}-{offer_id}")),
                    );
                }
            }
            let frac = if *total > 0 {
                Some((*done as f32 / *total as f32).clamp(0.0, 1.0))
            } else {
                None
            };
            let label = if offer.outgoing {
                copy::STEP_SENDING
            } else {
                copy::STEP_RECEIVING
            };
            let pct = if *total > 0 {
                ((*done as f64 / *total as f64) * 100.0).round() as u32
            } else {
                0
            };
            card = card.child(top).child(
                Progress::new(frac)
                    .label(label)
                    .show_value()
                    .value_text(copy::progress_bytes(
                        &app::format_size(*done),
                        &app::format_size(*total),
                        pct,
                    ))
                    .build(k),
            );
        }
        ChatOfferStatus::Completed { path, files, bytes } => {
            if !offer.outgoing && path.is_some() {
                top = top.child(
                    Button::new(copy::SHOW_IN_FOLDER)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .disabled(app.state.quitting)
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                            let fx = app.state.reveal_chat_offer(offer_id);
                            app.dispatch(fx, tx);
                        })
                        .build(k)
                        .key(format!("chat-offer-reveal-{offer_id}")),
                );
            }
            let done_text = if offer.outgoing {
                copy::chat_offer_sent_done(
                    &app::format_file_count(*files),
                    &app::format_size(*bytes),
                )
            } else {
                copy::chat_offer_received_done(
                    &app::format_file_count(*files),
                    &app::format_size(*bytes),
                )
            };
            card = card.child(top).child(
                text(done_text)
                    .font(k.ty.caption())
                    .color(c.text_muted)
                    .wrap(),
            );
        }
        ChatOfferStatus::Refused => {
            card = card.child(top).child(
                text(copy::CHAT_OFFER_REFUSED)
                    .font(k.ty.caption())
                    .color(c.text_muted),
            );
        }
        ChatOfferStatus::Withdrawn => {
            card = card.child(top).child(
                text(copy::CHAT_OFFER_WITHDRAWN)
                    .font(k.ty.caption())
                    .color(c.text_muted),
            );
        }
        ChatOfferStatus::Cancelled => {
            card = card.child(top).child(
                text(copy::CHAT_OFFER_CANCELLED)
                    .font(k.ty.caption())
                    .color(c.text_muted),
            );
        }
        ChatOfferStatus::Expired => {
            card = card.child(top).child(
                text(copy::CHAT_OFFER_EXPIRED)
                    .font(k.ty.caption())
                    .color(c.text_muted),
            );
        }
        ChatOfferStatus::Failed(msg) => {
            card = card.child(top).child(
                text(msg.as_str())
                    .font(k.ty.caption())
                    .color(c.danger.fg)
                    .wrap(),
            );
        }
    }

    card
}

fn chat_error_callout(
    notice: &ErrorNotice,
    expanded: bool,
    info_note: Option<&str>,
    can_retry: bool,
    k: &Kit,
) -> El {
    let c = &k.c;
    let mut callout = Callout::danger()
        .description(notice.message.clone())
        .role("alert");
    if expanded && !notice.details.is_empty() {
        callout = callout.child(
            el().w_full()
                .px(10.0)
                .py(8.0)
                .radius(k.radius.sm)
                .fill(c.bg_base)
                .border(1.0, c.border_base)
                .child(
                    text(notice.details.as_str())
                        .font(k.ty.mono)
                        .color(c.text_base)
                        .wrap_anywhere()
                        .w_full(),
                ),
        );
    }
    if let Some(note) = info_note {
        callout = callout.child(
            text(note)
                .key("chat-error-info-note")
                .font(k.ty.caption())
                .color(c.text_muted)
                .wrap(),
        );
    }
    if can_retry {
        callout = callout.action(
            Button::new(copy::ACTION_TRY_AGAIN)
                .variant(ButtonVariant::Contrast)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.retry_chat();
                    app.dispatch(fx, tx);
                })
                .build(k)
                .key("chat-error-retry"),
        );
    }
    if !notice.details.is_empty() {
        let label = if expanded {
            copy::HIDE_DETAILS
        } else {
            copy::SHOW_DETAILS
        };
        callout = callout
            .action(
                Button::new(label)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp| app.state.toggle_chat_error_details())
                    .build(k)
                    .key("chat-error-details"),
            )
            .action(
                Button::new(copy::COPY_DETAILS)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.copy_chat_error_details();
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("chat-error-copy"),
            );
    }
    callout
        .action(
            Button::new(copy::DISMISS)
                .variant(ButtonVariant::Ghost)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let fx = app.state.reset_chat();
                    app.dispatch(fx, tx);
                })
                .build(k)
                .key("chat-error-dismiss"),
        )
        .build(k)
        .key("chat-error")
}
