//! Persistent navigation, machine management and transfer history.

use iroh_toolbox::app::{self, FailureKind, Machine, Peer, RelayInfo};
use rune::{El, Key, KeyEvent, Mods, ScrollSpec, TextStyle, Tx, col, el, row, spacer, text};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, Callout, ControlSize, Dialog, Divider, Kit, Menu,
    MenuItem, Placement, Progress, SegmentedControl, Switch,
};

use crate::GuiApp;
use crate::errors::{ErrorAction, ErrorNotice, step_label};
use crate::state::{
    FileMode, InboxStatus, LoadState, MainTab, Modal, OwnNumber, TransferEntry, TransferKind,
    TransferOutcome, TransferStatus,
};
use crate::text as copy;
use crate::view::{chat, control_edge, diagnostics, receive_code, send, switch_kit};

pub fn build(app: &GuiApp, k: &Kit, layer: &mut Vec<El>, compact: bool) -> El {
    let c = &k.c;
    let pad = if compact { 12.0 } else { 22.0 };
    let ready = app.state.load == LoadState::Ready;
    let mut screen = col()
        .key("main-screen")
        .w_full()
        .h_full()
        .fill(c.bg_base)
        .on_key(|app: &mut GuiApp, event: &KeyEvent, tx: &mut Tx| {
            event.key == Key::Escape && event.mods == Mods::default() && app.go_back(tx)
        });
    let mut top = col()
        .w_full()
        .px(pad)
        .pt(if compact { 4.0 } else { 10.0 })
        .gap(6.0)
        .child(header(app, k));
    if ready {
        top = top.child(tab_bar(app, k));
    }
    screen = screen.child(top);
    let mut content = col()
        .key("main-content")
        .w_full()
        .min_h_frac(1.0)
        .px(pad)
        .py(if compact { 10.0 } else { 18.0 })
        .gap(12.0);

    if app.state.quitting {
        content = content.child(
            Callout::info()
                .description(copy::QUIT_STOPPING)
                .role("status")
                .build(k)
                .key("quitting-banner"),
        );
    }

    if let Some(warning) = &app.state.takeover_warning {
        let description = if warning.restored {
            copy::takeover_restored(&warning.slot)
        } else {
            copy::takeover_taken(&warning.slot)
        };
        content = content.child(
            Callout::warning()
                .title(copy::TAKEOVER_TITLE)
                .description(description)
                .role("alert")
                .action(
                    Button::new(copy::COPY_COMMAND)
                        .variant(ButtonVariant::Neutral)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.copy_rotate_command();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("takeover-copy-command"),
                )
                .on_close(|app: &mut GuiApp| app.state.dismiss_takeover_warning())
                .build(k)
                .key("takeover-warning"),
        );
    }

    let mut pinned = col().key("pinned-notices").w_full().px(20.0).gap(8.0);
    let has_pinned = !app.state.own_numbers.is_empty() || app.state.status_banner.is_some();
    if has_pinned {
        pinned = pinned.pt(12.0);
    }
    for number in &app.state.own_numbers {
        pinned = pinned.child(own_number(number, k));
    }
    if let Some(status) = &app.state.status_banner {
        pinned = pinned.child(
            Callout::info()
                .description(status.clone())
                .role("status")
                .on_close(|app: &mut GuiApp| app.state.dismiss_status_banner())
                .build(k)
                .key("status-banner"),
        );
    }

    match &app.state.load {
        LoadState::Loading => {
            content = content.child(loading_section(k));
        }
        LoadState::Failed(notice) => {
            content = content.child(error_section(app, notice, k));
        }
        LoadState::Ready => {
            content = content.child(if app.state.transfers_open {
                transfers_section(app, k)
            } else {
                match app.state.tab {
                    MainTab::Chat => chat::build(app, k, compact),
                    MainTab::Files => files_panel(app, k, compact),
                    MainTab::Machines => col()
                        .key("machines-panel")
                        .role("tabpanel")
                        .label(copy::TAB_MACHINES)
                        .w_full()
                        .gap(16.0)
                        .child(machine_controls(app, k))
                        .child(Divider::horizontal().build(k))
                        .child(peers_section(app, k, layer)),
                    MainTab::Diagnostics => diagnostics::build(app, k, layer, compact),
                }
            });
        }
    }

    let scroll = col()
        .key("main-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(content);

    if has_pinned {
        screen = screen.child(pinned);
    }
    screen = screen.child(k.scroll_bar(scroll));
    if ready {
        screen = screen
            .child(Divider::horizontal().build(k))
            .child(transfer_bar(app, k, compact));
    }
    screen
}

fn header(app: &GuiApp, k: &Kit) -> El {
    let mut header = row()
        .key("header")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(rune::icon(k.glyph.lock, 19.0).color(k.c.text_strong))
        .child(
            text(copy::WINDOW_TITLE)
                .font(k.ty.ui_medium)
                .color(k.c.text_strong),
        )
        .child(spacer());
    if let Some(machine) = &app.state.machine {
        header = header.child(
            Button::new(machine.name.as_str())
                .variant(ButtonVariant::Ghost)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| app.navigate(MainTab::Machines, tx))
                .build(k)
                .key("local-machine")
                .shrink()
                .min_w(0.0),
        );
    }
    header
}

fn transfer_bar(app: &GuiApp, k: &Kit, compact: bool) -> El {
    let entries = &app.state.transfers;
    let running = entries.iter().filter(|t| t.is_running()).count();
    let status = if app.state.transfers_open {
        copy::BACK.to_owned()
    } else if running > 0 {
        format!("{running} active")
    } else if entries.is_empty() {
        copy::NO_ACTIVE_TRANSFERS.to_owned()
    } else {
        format!("{} in this session", entries.len())
    };
    row()
        .key("transfer-bar")
        .w_full()
        .center_y()
        .gap(8.0)
        .px(if compact { 12.0 } else { 22.0 })
        .py(if compact { 8.0 } else { 12.0 })
        .fill(k.c.layer_01)
        .hover_fill(k.c.surface_hover)
        .label(format!("{} · {status}", copy::TRANSFERS_HEADING))
        .role("button")
        .focusable(true)
        .press_on_return()
        .focus_ring(2.0, -2.0, k.c.border_focus)
        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
            app.state.toggle_transfers();
            tx.scroll_to("main-scroll", 0.0, 0.0);
        })
        .child(
            text(copy::TRANSFERS_HEADING)
                .font(k.ty.ui_medium)
                .color(k.c.text_strong),
        )
        .child(spacer())
        .child(text(status).font(k.ty.caption()).color(k.c.text_muted))
        .child(
            rune::icon(
                if app.state.transfers_open {
                    k.glyph.chevron_down
                } else {
                    k.glyph.chevron_up
                },
                16.0,
            )
            .color(k.c.text_base),
        )
}

fn files_panel(app: &GuiApp, k: &Kit, compact: bool) -> El {
    let mode = app.state.files.mode;
    let modes = [FileMode::Send, FileMode::Receive, FileMode::Share];
    let index = modes.iter().position(|m| *m == mode).unwrap_or(1);
    let mut panel = col()
        .key("files-panel")
        .role("tabpanel")
        .label(copy::TAB_FILES)
        .w_full()
        .gap(if compact { 8.0 } else { 14.0 });
    if mode != FileMode::Fetch {
        panel = panel.child(
            SegmentedControl::new(&[copy::SEND_TITLE, copy::RECEIVE, copy::SHARE], Some(index))
                .label(copy::FILE_ACTION)
                .width(None)
                .segment_key(0, "mode-send")
                .segment_key(1, "mode-receive")
                .segment_key(2, "mode-share")
                .segment_active_tint(index, k.c.bg_contrast, k.c.text_contrast)
                .on_pick(move |app: &mut GuiApp, idx, tx| {
                    let fx = app.state.select_file_mode(modes[idx]);
                    app.dispatch(fx, tx);
                    tx.scroll_to("main-scroll", 0.0, 0.0);
                })
                .build(k)
                .key("files-modes"),
        );
    }
    match mode {
        FileMode::Send | FileMode::Share => panel.child(send::build(app, k, compact)),
        FileMode::Fetch => panel.child(receive_code::fetch(app, k).key("fetch-page")),
        FileMode::Receive => panel
            .child(receive_code::build(app, k, compact).key("receive-entry"))
            .child(Divider::horizontal().build(k).key("receive-divider"))
            .child(
                Button::new(copy::FETCH_FROM_MACHINE)
                    .variant(ButtonVariant::Neutral)
                    .press_on_return(true)
                    .disabled(app.state.quitting)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let fx = app.state.open_fetch(None);
                        app.dispatch(fx, tx);
                    })
                    .build(k)
                    .key("fetch-machine"),
            )
            .child(inbox_section(app, k)),
    }
}

pub(super) fn discard_confirmation(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    let Some(Modal::DiscardTransfer { id }) = app.state.modal else {
        return;
    };
    let Some(entry) = app.state.transfers.iter().find(|entry| entry.id == id) else {
        return;
    };
    let Some(folder) = entry.folder() else {
        return;
    };
    let cancel = |app: &mut GuiApp, tx: &mut Tx| {
        let effects = app.state.close_modal();
        app.dispatch(effects, tx);
    };
    let description = copy::discard_description(
        entry.peer_name(),
        &app::safe_text(&folder.display().to_string()),
    );
    Dialog::alert("discard-transfer", copy::DISCARD_TITLE)
        .open(true)
        .description(description)
        .fit()
        .width(440.0)
        .close_button(false)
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
                        .key("discard-cancel"),
                )
                .child(
                    Button::new(copy::DISCARD)
                        .variant(ButtonVariant::Danger)
                        .press_on_return(false)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.confirm_discard_transfer();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("discard-confirm"),
                ),
        )
        .build(k, layer);
}

pub(super) fn inbox_confirmation(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) {
    if app.state.modal != Some(Modal::InboxConfirm) {
        return;
    }
    let cancel = |app: &mut GuiApp, tx: &mut Tx| {
        let effects = app.state.close_modal();
        app.dispatch(effects, tx);
    };
    Dialog::alert("inbox-confirm-dialog", copy::INBOX_CONFIRM_TITLE)
        .open(true)
        .fit()
        .width(430.0)
        .close_button(false)
        .description(copy::INBOX_CONFIRM_DESCRIPTION)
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
                        .key("inbox-cancel"),
                )
                .child(
                    Button::new(copy::INBOX_ENABLE)
                        .variant(ButtonVariant::Contrast)
                        .press_on_return(true)
                        .disabled(app.state.peers.is_empty())
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.confirm_inbox();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("inbox-confirm"),
                ),
        )
        .build(k, layer);
}

/// This machine's confirmation number after the user typed the other one. It stays in view
/// on every tab: the other person cannot finish without hearing it.
fn own_number(number: &OwnNumber, k: &Kit) -> El {
    let c = &k.c;
    let style = TextStyle {
        size: k.text_size(22.0),
        ..k.ty.mono
    }
    .lh(k.text_size(28.0));
    row()
        .key(format!("own-number-{}", number.job_id))
        .role("status")
        .w_full()
        .center_y()
        .gap(12.0)
        .px(14.0)
        .py(10.0)
        .radius(k.radius.md)
        .fill(c.layer_01)
        .border(1.0, c.border_base)
        .border_layout()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(number.operation.as_str())
                        .font(k.ty.ui_medium)
                        .color(c.text_strong)
                        .truncate(),
                )
                .child(
                    text(copy::NUMBER_KEEP_READING)
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap(),
                ),
        )
        .child(
            text(number.mine.as_str())
                .key(format!("own-number-value-{}", number.job_id))
                .font(style)
                .color(c.text_strong),
        )
}

fn tab_bar(app: &GuiApp, k: &Kit) -> El {
    let chat = match app.state.chat.unread {
        0 => copy::TAB_CHAT.to_owned(),
        unread => copy::tab_chat_unread(unread),
    };
    SegmentedControl::new(
        &[
            chat.as_str(),
            copy::TAB_FILES,
            copy::TAB_MACHINES,
            copy::TAB_DIAGNOSTICS,
        ],
        (!app.state.transfers_open).then_some(app.state.tab.index()),
    )
    .as_tabs()
    .segment_key(0, "tab-chat")
    .segment_key(1, "tab-files")
    .segment_key(2, "tab-machines")
    .segment_key(3, "tab-diag")
    .controls(0, "chat-panel")
    .controls(1, "files-panel")
    .controls(2, "machines-panel")
    .controls(3, "diagnostics-panel")
    .label(copy::TABS_LABEL)
    .width(None)
    .segment_active_tint(app.state.tab.index(), k.c.bg_contrast, k.c.text_contrast)
    .on_pick(|app: &mut GuiApp, idx, tx| {
        app.navigate(MainTab::from_index(idx), tx);
    })
    .build(k)
    .key("main-tabs")
}

fn machine_controls(app: &GuiApp, k: &Kit) -> El {
    let c = &k.c;
    let title_style = TextStyle {
        size: k.text_size(18.0),
        ..k.ty.ui_medium
    }
    .lh(k.text_size(24.0));

    let left = match &app.state.machine {
        Some(machine) => machine_summary(machine, title_style, k),
        None => col()
            .key("machine-summary")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(4.0)
            .child(
                text(copy::WINDOW_TITLE)
                    .key("machine-name")
                    .font(title_style)
                    .color(c.text_strong),
            ),
    };

    let ready = app.state.load == LoadState::Ready && !app.state.quitting;
    let rename_btn = Button::new(copy::RENAME_MACHINE_BUTTON)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .disabled(!ready)
        .press_on_return(true)
        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_rename_machine();
            app.dispatch(effects, tx);
        })
        .build(k)
        .label(copy::RENAME_MACHINE_TITLE)
        .key("rename-machine-button");

    row()
        .key("machine-controls")
        .w_full()
        .items_start()
        .gap(8.0)
        .child(left)
        .child(rename_btn)
}

fn machine_summary(machine: &Machine, title_style: TextStyle, k: &Kit) -> El {
    let c = &k.c;
    let mut badges = row()
        .key("machine-badges")
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text(copy::machine_key_label(&machine.short_key))
                .key("machine-key")
                .font(k.ty.mono)
                .color(c.text_muted),
        )
        .child(relay_badge(&machine.relay, k));

    if machine.protected {
        badges = badges.child(
            Badge::new(copy::KEY_PROTECTED)
                .variant(BadgeVariant::Subtle)
                .icon(k.glyph.lock)
                .build(k)
                .key("protected-badge"),
        );
    }

    col()
        .key("machine-summary")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .child(
            text(machine.name.as_str())
                .key("machine-name")
                .font(title_style)
                .color(c.text_strong)
                .truncate(),
        )
        .child(badges)
}

fn relay_badge(relay: &RelayInfo, k: &Kit) -> El {
    let (label, variant) = match relay {
        RelayInfo::Public => (copy::RELAY_PUBLIC.to_owned(), BadgeVariant::Neutral),
        RelayInfo::Custom(url) => (copy::relay_custom(url), BadgeVariant::Subtle),
        RelayInfo::DirectOnly => (copy::RELAY_DIRECT_ONLY.to_owned(), BadgeVariant::Warning),
    };
    Badge::new(label)
        .variant(variant)
        .truncate()
        .build(k)
        .key("relay-badge")
}

fn loading_section(k: &Kit) -> El {
    row()
        .key("loading-state")
        .role("status")
        .label(copy::LOADING)
        .w_full()
        .py(32.0)
        .center()
        .child(text(copy::LOADING).font(k.ty.ui).color(k.c.text_muted))
}

fn error_section(app: &GuiApp, notice: &ErrorNotice, k: &Kit) -> El {
    let c = &k.c;
    let mut callout = Callout::danger()
        .title(copy::LOAD_ERROR_TITLE)
        .description(notice.message.clone())
        .role("alert");

    if app.state.details_expanded && !notice.details.is_empty() {
        callout = callout.child(
            el().key("error-details-box")
                .w_full()
                .px(10.0)
                .py(8.0)
                .radius(k.radius.sm)
                .fill(c.bg_base)
                .border(1.0, c.border_base)
                .child(
                    text(notice.details.as_str())
                        .key("error-details-text")
                        .font(k.ty.mono)
                        .color(c.text_base)
                        .wrap_anywhere()
                        .w_full(),
                ),
        );
    }

    let primary_action = if notice.action == Some(ErrorAction::CopyDetails) {
        ErrorAction::CopyDetails
    } else {
        ErrorAction::TryAgain
    };
    let primary = match primary_action {
        ErrorAction::CopyDetails => Button::new(primary_action.label())
            .variant(ButtonVariant::Neutral)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let effects = app.state.copy_error_details();
                app.dispatch(effects, tx);
            })
            .build(k)
            .key("error-primary-action"),
        _ => Button::new(primary_action.label())
            .variant(ButtonVariant::Contrast)
            .press_on_return(true)
            .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                let effects = app.state.retry_load();
                app.dispatch(effects, tx);
            })
            .build(k)
            .key("error-primary-action"),
    };
    callout = callout.action(primary);

    if primary_action == ErrorAction::CopyDetails {
        callout = callout.action(
            Button::new(ErrorAction::TryAgain.label())
                .variant(ButtonVariant::Ghost)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.retry_load();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("error-retry-action"),
        );
    }

    if !notice.details.is_empty() {
        let details_label = if app.state.details_expanded {
            copy::HIDE_DETAILS
        } else {
            copy::SHOW_DETAILS
        };
        callout = callout.action(
            Button::new(details_label)
                .variant(ButtonVariant::Ghost)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp| app.state.toggle_details())
                .build(k)
                .key("error-details-toggle"),
        );

        if primary_action != ErrorAction::CopyDetails {
            callout = callout.action(
                Button::new(copy::COPY_DETAILS)
                    .variant(ButtonVariant::Ghost)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let effects = app.state.copy_error_details();
                        app.dispatch(effects, tx);
                    })
                    .build(k)
                    .key("error-copy-details"),
            );
        }
    }

    callout.build(k).key("load-error")
}

pub(super) fn send_drop_zone(app: &GuiApp, k: &Kit) -> El {
    let c = &k.c;
    let buttons = row()
        .gap(8.0)
        .center()
        .flex_wrap()
        .child(
            Button::new(copy::CHOOSE_FILE)
                .variant(ButtonVariant::Neutral)
                .disabled(app.state.quitting)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.request_choose_file();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("choose-file-button"),
        )
        .child(
            Button::new(copy::CHOOSE_FOLDER)
                .variant(ButtonVariant::Neutral)
                .disabled(app.state.quitting)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.request_choose_folder();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("choose-folder-button"),
        );

    let (border_color, prompt) = if app.inputs.drop_rejected_hover {
        (c.warning.border, copy::DROP_MULTIPLE_REFUSED)
    } else if app.inputs.drop_hover {
        (c.border_focus, copy::DROP_ACTIVE_HINT)
    } else {
        (control_edge(k), copy::DROP_ZONE_PROMPT)
    };

    let mut zone = col()
        .key("drop-zone")
        .role("region")
        .label(copy::DROP_ZONE_LABEL)
        .w_full()
        .px(16.0)
        .py(14.0)
        .gap(8.0)
        .items_center()
        .radius(k.radius.lg)
        .fill(c.layer_01)
        .border(if app.inputs.drop_hover { 2.0 } else { 1.0 }, border_color)
        .border_dash(5.0, 4.0)
        .border_layout()
        .accepts_drag(|_: &GuiApp, paths| paths.len() == 1)
        .on_drop_hover(|app: &mut GuiApp, over, _| {
            app.inputs.drop_hover = over;
        })
        .on_drop_rejected_hover(|app: &mut GuiApp, over, _| {
            app.inputs.drop_rejected_hover = over;
        })
        .on_drop_files(|app: &mut GuiApp, paths, tx| {
            app.inputs.drop_hover = false;
            let effects = app.state.on_paths_dropped(paths);
            app.dispatch(effects, tx);
        })
        .on_drop_rejected(|app: &mut GuiApp, paths, tx| {
            app.inputs.drop_rejected_hover = false;
            let effects = app.state.on_paths_dropped(paths);
            app.dispatch(effects, tx);
        })
        .child(text(prompt).font(k.ty.ui_medium).color(c.text_base))
        .child(buttons);

    if let Some(error) = &app.state.drop_error {
        zone = zone.child(
            text(error.as_str())
                .key("drop-error")
                .role("alert")
                .font(k.ty.small_medium)
                .color(c.danger.fg),
        );
    }

    zone
}

fn inbox_section(app: &GuiApp, k: &Kit) -> El {
    let c = &k.c;
    let inbox = &app.state.inbox;
    let no_peers = app.state.peers.is_empty();
    let switch_on = inbox.is_switch_on();
    let switch_disabled = app.state.quitting || inbox.is_stopping() || (!switch_on && no_peers);

    let status_text = match &inbox.status {
        InboxStatus::Off => {
            if no_peers {
                copy::INBOX_NO_PEERS.to_owned()
            } else {
                copy::INBOX_OFF.to_owned()
            }
        }
        InboxStatus::Starting { .. } => copy::INBOX_STARTING.to_owned(),
        InboxStatus::Waiting { folder, .. } => {
            copy::inbox_waiting(&app::safe_text(&folder.display().to_string()))
        }
        InboxStatus::Receiving { peer, name, .. } => copy::inbox_receiving(name, peer),
        InboxStatus::Stopping { .. } => copy::INBOX_STOPPING.to_owned(),
        InboxStatus::Error { notice, .. } => notice.message.clone(),
    };

    let mut top = row().key("inbox-row").w_full().center_y().gap(12.0).child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(
                text(copy::INBOX_LABEL)
                    .font(k.ty.ui_medium)
                    .color(c.text_base),
            )
            .child(
                text(status_text)
                    .key("inbox-status")
                    .font(k.ty.caption())
                    .color(c.text_muted)
                    .truncate_middle(),
            ),
    );

    if matches!(inbox.status, InboxStatus::Off)
        && inbox.folder.is_some()
        && !no_peers
        && !app.state.quitting
    {
        top = top.child(
            Button::new(copy::INBOX_CHANGE_FOLDER)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.request_change_inbox_folder();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("inbox-change-folder"),
        );
    }

    top = top.child(
        Switch::new(switch_on)
            .standard()
            .key("inbox-switch")
            .label(copy::INBOX_LABEL)
            .hide_label()
            .disabled(switch_disabled)
            .on_toggle_tx(|app: &mut GuiApp, tx: &mut Tx| {
                let effects = app.state.request_inbox_toggle();
                app.dispatch(effects, tx);
            })
            .build(&switch_kit(k)),
    );

    let mut section = col().key("inbox-section").w_full().gap(8.0).child(top);

    if let InboxStatus::Error { notice, .. } = &inbox.status {
        let mut callout = Callout::danger()
            .description(notice.message.clone())
            .role("alert");

        if inbox.details_expanded && !notice.details.is_empty() {
            callout = callout.child(
                el().key("inbox-details-box")
                    .w_full()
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

        callout = callout.action(
            Button::new(copy::ACTION_TRY_AGAIN)
                .variant(ButtonVariant::Contrast)
                .disabled(no_peers || app.state.quitting)
                .press_on_return(true)
                .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                    let effects = app.state.retry_inbox();
                    app.dispatch(effects, tx);
                })
                .build(k)
                .key("inbox-retry"),
        );

        if notice.kind == FailureKind::Destination {
            callout = callout.action(
                Button::new(copy::ACTION_CHANGE_FOLDER)
                    .variant(ButtonVariant::Neutral)
                    .disabled(app.state.quitting)
                    .press_on_return(true)
                    .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                        let effects = app.state.request_change_inbox_folder();
                        app.dispatch(effects, tx);
                    })
                    .build(k)
                    .key("inbox-error-change-folder"),
            );
        }

        if !notice.details.is_empty() {
            let label = if inbox.details_expanded {
                copy::HIDE_DETAILS
            } else {
                copy::SHOW_DETAILS
            };
            callout = callout
                .action(
                    Button::new(label)
                        .variant(ButtonVariant::Ghost)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp| app.state.toggle_inbox_details())
                        .build(k)
                        .key("inbox-details-toggle"),
                )
                .action(
                    Button::new(copy::COPY_DETAILS)
                        .variant(ButtonVariant::Ghost)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.copy_inbox_details();
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key("inbox-copy-details"),
                );
        }

        section = section.child(callout.build(k).key("inbox-error"));
    }

    section
}

fn peers_section(app: &GuiApp, k: &Kit, layer: &mut Vec<El>) -> El {
    let c = &k.c;
    let peers = &app.state.peers;
    let pairing_active = app.state.has_active_pairing();
    let mut section = col()
        .key("peers-section")
        .role("region")
        .label(copy::MY_MACHINES_HEADING)
        .w_full()
        .gap(10.0);
    let pair_btn = Button::new(copy::PAIR_BUTTON)
        .variant(ButtonVariant::Contrast)
        .disabled(pairing_active || app.state.quitting)
        .press_on_return(true)
        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_pair_modal();
            app.dispatch(effects, tx);
        })
        .build(k)
        .key("pair-button");
    section = section.child(
        row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                text(copy::MY_MACHINES_HEADING)
                    .font(k.ty.ui_medium)
                    .color(c.text_strong),
            )
            .child(spacer())
            .child(pair_btn),
    );

    if peers.is_empty() {
        section = section.child(
            row()
                .key("peers-empty")
                .w_full()
                .px(16.0)
                .py(14.0)
                .gap(12.0)
                .center_y()
                .radius(k.radius.md)
                .fill(c.layer_01)
                .border(1.0, c.border_muted)
                .border_layout()
                .child(
                    text(copy::NO_PEERS_MESSAGE)
                        .font(k.ty.ui)
                        .color(c.text_muted)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                ),
        );
    } else {
        let mut list = col()
            .key("peers-list")
            .w_full()
            .radius(k.radius.md)
            .fill(c.layer_01)
            .border(1.0, c.border_muted)
            .border_layout();

        for (index, peer) in peers.iter().enumerate() {
            if index > 0 {
                list = list.child(Divider::horizontal().build(k));
            }
            let menu_open = app.state.open_peer_menu.as_deref() == Some(peer.name.as_str());
            list = list.child(peer_row(app, peer, index, menu_open, k, layer));
        }
        section = section.child(list);
    }

    section
}

fn peer_row(
    app: &GuiApp,
    peer: &Peer,
    index: usize,
    menu_open: bool,
    k: &Kit,
    layer: &mut Vec<El>,
) -> El {
    let c = &k.c;
    let pairing_active = app.state.has_active_pairing();
    let quitting = app.state.quitting;
    let info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    text(peer.name.as_str())
                        .key(format!("peer-name-{index}"))
                        .font(k.ty.ui_medium)
                        .color(c.text_base)
                        .truncate(),
                )
                .child(
                    text(peer.short_key.as_str())
                        .font(k.ty.mono)
                        .color(c.text_muted),
                ),
        )
        .child(
            text(copy::peer_paired_on(&peer.paired_date))
                .font(k.ty.caption())
                .color(c.text_muted),
        );

    let send_target = peer.name.clone();
    let send_btn = Button::new(copy::PEER_SEND)
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .disabled(quitting)
        .press_on_return(true)
        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_send_to_peer_choice(send_target.clone());
            app.dispatch(effects, tx);
        })
        .build(k)
        .label(copy::peer_send_label(&peer.name))
        .key(format!("peer-send-{index}"));

    let fetch_target = peer.name.clone();
    let fetch_btn = Button::new(copy::PEER_FETCH)
        .variant(ButtonVariant::Neutral)
        .control_size(ControlSize::Regular)
        .disabled(quitting)
        .press_on_return(true)
        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_fetch(Some(fetch_target.clone()));
            app.dispatch(effects, tx);
        })
        .build(k)
        .label(copy::peer_fetch_label(&peer.name))
        .key(format!("peer-fetch-{index}"));

    let toggle_target = peer.name.clone();
    let more_trigger = Button::new("⋯")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .disabled(quitting)
        .press_on_return(true)
        .on_press(move |app: &mut GuiApp| {
            app.state.toggle_peer_menu(toggle_target.clone());
        })
        .build(k)
        .label(copy::peer_actions_label(&peer.name))
        .key(format!("peer-more-{index}"));

    let return_to_chat = app.state.chat.has_live_job();
    let chat_target = peer.name.clone();
    let chat_item = MenuItem::new(if return_to_chat {
        copy::MENU_RETURN_CHAT
    } else {
        copy::MENU_JOIN_CHAT
    })
    .key(format!("peer-menu-chat-{index}"))
    .disabled(quitting)
    .on_select_tx(move |app: &mut GuiApp, tx: &mut Tx| {
        app.state.open_chat_from_peer(chat_target.clone());
        tx.scroll_to("main-scroll", 0.0, 0.0);
    });
    let rename_target = peer.name.clone();
    let mut rename_item = MenuItem::new(copy::MENU_RENAME)
        .key(format!("peer-menu-rename-{index}"))
        .disabled(pairing_active || quitting)
        .on_select_tx(move |app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_rename_peer(rename_target.clone());
            app.dispatch(effects, tx);
        });
    let remove_target = peer.name.clone();
    let mut remove_item = MenuItem::new(copy::MENU_REMOVE)
        .key(format!("peer-menu-remove-{index}"))
        .danger(true)
        .disabled(pairing_active || quitting)
        .on_select_tx(move |app: &mut GuiApp, tx: &mut Tx| {
            let effects = app.state.open_remove_peer(remove_target.clone());
            app.dispatch(effects, tx);
        });
    if pairing_active {
        rename_item = rename_item.help(copy::MENU_DISABLED_PAIRING);
        remove_item = remove_item.help(copy::MENU_DISABLED_PAIRING);
    }

    let more_menu = Menu::new(format!("peer-menu-{index}"))
        .label(copy::peer_actions_label(&peer.name))
        .trigger(more_trigger)
        .placement(Placement::BottomEnd)
        .item(chat_item)
        .item(rename_item)
        .item(remove_item)
        .open(menu_open)
        .on_close(|app: &mut GuiApp| app.state.close_peer_menu())
        .build(k, layer);

    row()
        .key(format!("peer-row-{index}"))
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(8.0)
        .center_y()
        .child(info)
        .child(send_btn)
        .child(fetch_btn)
        .child(more_menu)
}

fn transfers_section(app: &GuiApp, k: &Kit) -> El {
    let c = &k.c;
    let mut section = col()
        .key("transfers-section")
        .role("region")
        .label(copy::TRANSFERS_HEADING)
        .w_full()
        .gap(10.0)
        .child(
            text(copy::TRANSFERS_HEADING)
                .font(k.ty.ui_medium)
                .color(c.text_strong),
        );

    if app.state.transfers.is_empty() {
        section = section.child(
            text(copy::EMPTY_TRANSFERS)
                .font(k.ty.ui)
                .color(c.text_muted)
                .wrap(),
        );
    }
    for entry in &app.state.transfers {
        section = section.child(transfer_card(app, entry, k));
    }

    section
}

pub(super) fn transfer_card(app: &GuiApp, entry: &TransferEntry, k: &Kit) -> El {
    let c = &k.c;
    let id = entry.id;
    let now = app.state.clock;
    let quitting = app.state.quitting;
    let inbox_on = app.state.inbox.is_switch_on();
    let retry_unavailable = app.state.retry_target_unavailable(id);
    let mut card = col()
        .key(format!("transfer-{id}"))
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(k.radius.md)
        .fill(c.layer_01)
        .border(1.0, c.border_muted)
        .border_layout();

    match &entry.status {
        TransferStatus::Running {
            step,
            code,
            code_not_visible,
            done,
            total,
            stopping,
            ..
        } => {
            let status_text = if *stopping {
                copy::STOPPING.to_owned()
            } else if let TransferKind::OfferToPeers { share, .. } = &entry.kind
                && *step == iroh_toolbox::app::Step::WaitingForPeer
            {
                if *share {
                    copy::OFFER_WAITING_SHARE.to_owned()
                } else {
                    copy::OFFER_WAITING_ONCE.to_owned()
                }
            } else {
                step_label(*step, entry.peer_name(), entry.is_sending())
            };

            let mut title_col = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
                text(entry.title.as_str())
                    .font(k.ty.ui_medium)
                    .color(c.text_strong)
                    .truncate(),
            );
            if *total == 0 {
                title_col = title_col.child(
                    text(status_text.as_str())
                        .key(format!("transfer-step-{id}"))
                        .font(k.ty.caption())
                        .color(c.text_muted),
                );
            }
            let mut header = row().w_full().center_y().gap(8.0).child(title_col);
            if entry.can_stop_individually() {
                header = header.child(
                    Button::new(copy::STOP)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .disabled(*stopping)
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.stop_transfer(id);
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key(format!("transfer-stop-{id}")),
                );
            } else {
                // The inbox receives as one job: stopping one arrival turns it off.
                header = header.child(
                    Button::new(copy::INBOX_STOP_RECEIVING)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .disabled(quitting || !inbox_on)
                        .press_on_return(true)
                        .on_press(|app: &mut GuiApp, tx: &mut Tx| {
                            if app.state.inbox.is_switch_on() {
                                let effects = app.state.toggle_inbox();
                                app.dispatch(effects, tx);
                            }
                        })
                        .build(k)
                        .label(copy::INBOX_STOP_RECEIVING_LABEL)
                        .key(format!("transfer-stop-inbox-{id}")),
                );
            }
            card = card.child(header);

            if let Some(code) = code {
                let words = code.words().join("  ");
                let code_style = TextStyle {
                    size: k.text_size(18.0),
                    ..k.ty.mono
                }
                .lh(k.text_size(26.0));

                let mut code_box = col()
                    .key(format!("transfer-code-box-{id}"))
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(k.radius.sm)
                    .fill(c.bg_base)
                    .border(1.0, c.border_base)
                    .border_layout()
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(10.0)
                            .child(
                                text(words)
                                    .key(format!("transfer-code-words-{id}"))
                                    .font(code_style)
                                    .color(c.text_strong)
                                    .wrap()
                                    .grow(1.0)
                                    .shrink(),
                            )
                            .child(
                                Button::new(copy::COPY_CODE)
                                    .variant(ButtonVariant::Neutral)
                                    .control_size(ControlSize::Regular)
                                    .press_on_return(true)
                                    .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                        let effects = app.state.copy_transfer_code(id);
                                        app.dispatch(effects, tx);
                                    })
                                    .build(k)
                                    .key(format!("transfer-copy-code-{id}")),
                            ),
                    );

                let cli_hint = match entry.kind {
                    TransferKind::Pair { .. } => copy::PAIR_CODE_CLI_HINT,
                    _ => copy::SEND_CODE_CLI_HINT,
                };
                let mut meta = row().w_full().center_y().gap(8.0);
                if let Some(secs) = entry.remaining_code_secs(now) {
                    meta = meta.child(
                        Badge::new(copy::code_time_left(secs))
                            .variant(if secs <= 30 {
                                BadgeVariant::Warning
                            } else {
                                BadgeVariant::Neutral
                            })
                            .build(k)
                            .key(format!("transfer-countdown-{id}")),
                    );
                }
                meta = meta.child(
                    text(cli_hint)
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                );
                code_box = code_box.child(meta);
                card = card.child(code_box);

                if *code_not_visible {
                    card = card.child(
                        Callout::warning()
                            .description(copy::CODE_NOT_VISIBLE_WARNING)
                            .role("status")
                            .build(k)
                            .key(format!("transfer-code-warning-{id}")),
                    );
                }
            }

            if *total > 0 {
                let frac = (*done as f32 / *total as f32).clamp(0.0, 1.0);
                let pct = (frac * 100.0).round() as u32;
                let value_text =
                    copy::progress_bytes(&app::format_size(*done), &app::format_size(*total), pct);
                card = card.child(
                    Progress::new(Some(frac))
                        .label(status_text)
                        .show_value()
                        .value_text(value_text)
                        .build(k)
                        .key(format!("transfer-progress-{id}")),
                );
            } else if code.is_none() {
                card = card.child(
                    Progress::new(None)
                        .label(status_text)
                        .build(k)
                        .key(format!("transfer-progress-{id}")),
                );
            }
        }
        TransferStatus::Done(outcome) => {
            let (summary, reveal, unconfirmed) = match outcome {
                TransferOutcome::SentWithCode { .. } => {
                    (copy::SENT_WITH_CODE_DONE.to_owned(), false, false)
                }
                TransferOutcome::SentToPeer {
                    peer,
                    name,
                    identical,
                    ..
                } => (
                    if *identical {
                        copy::sent_to_peer_identical(peer, name)
                    } else {
                        copy::sent_to_peer_done(peer, name)
                    },
                    false,
                    false,
                ),
                TransferOutcome::OfferedToPeer {
                    peer,
                    name,
                    identical,
                    share,
                    ..
                } => (
                    match peer {
                        Some(p) => copy::offer_delivered_summary(p, name, *identical),
                        None => copy::offer_stopped_summary(name, *share),
                    },
                    false,
                    false,
                ),
                TransferOutcome::ReceivedFromPeer {
                    peer,
                    name,
                    files,
                    bytes,
                    identical,
                    ..
                } => (
                    if *identical {
                        copy::fetched_identical_summary(peer, name)
                    } else {
                        copy::fetched_from_peer_summary(
                            peer,
                            name,
                            &app::format_file_count(*files),
                            &app::format_size(*bytes),
                        )
                    },
                    true,
                    false,
                ),
                TransferOutcome::Received {
                    name, files, bytes, ..
                } => (
                    copy::received_summary(
                        name,
                        &app::format_file_count(*files),
                        &app::format_size(*bytes),
                    ),
                    true,
                    false,
                ),
                TransferOutcome::InboxReceived {
                    peer,
                    name,
                    files,
                    bytes,
                    identical,
                    ..
                } => (
                    if *identical {
                        copy::incoming_identical_summary(name, peer)
                    } else {
                        copy::incoming_received_summary(
                            name,
                            peer,
                            &app::format_file_count(*files),
                            &app::format_size(*bytes),
                        )
                    },
                    true,
                    false,
                ),
                TransferOutcome::Paired {
                    peer_name,
                    confirmed,
                } => (copy::paired_summary(peer_name), false, !*confirmed),
            };

            let mut actions = row().gap(6.0).center_y();
            if reveal {
                actions = actions.child(
                    Button::new(copy::SHOW_IN_FOLDER)
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Regular)
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.reveal_transfer(id);
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key(format!("transfer-show-{id}")),
                );
            }
            actions = actions.child(
                Button::new(copy::DISMISS)
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Regular)
                    .press_on_return(true)
                    .on_press(move |app: &mut GuiApp| app.state.dismiss_transfer(id))
                    .build(k)
                    .key(format!("transfer-dismiss-{id}")),
            );

            card = card.child(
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
                                text(entry.title.as_str())
                                    .font(k.ty.ui_medium)
                                    .color(c.text_strong)
                                    .truncate(),
                            )
                            .child(
                                text(summary)
                                    .key(format!("transfer-summary-{id}"))
                                    .font(k.ty.ui)
                                    .color(c.text_base)
                                    .wrap(),
                            ),
                    )
                    .child(actions),
            );

            if unconfirmed {
                card = card.child(
                    Callout::warning()
                        .description(copy::PAIRED_UNCONFIRMED_WARNING)
                        .role("alert")
                        .build(k)
                        .key(format!("transfer-unconfirmed-{id}")),
                );
            }
        }
        TransferStatus::Failed {
            notice, discarding, ..
        } => {
            let mut callout = Callout::danger()
                .title(entry.title.as_str())
                .description(notice.message.clone())
                .role("alert");
            if retry_unavailable {
                callout = callout.child(
                    text(copy::TRANSFER_PEER_CHANGED)
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap(),
                );
            }

            if entry.details_expanded && !notice.details.is_empty() {
                callout = callout.child(
                    el().key(format!("transfer-details-box-{id}"))
                        .w_full()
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

            if entry.can_resume() {
                callout = callout
                    .action(
                        Button::new(copy::RESUME)
                            .variant(ButtonVariant::Contrast)
                            .disabled(quitting || retry_unavailable)
                            .press_on_return(true)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let effects = app.state.resume_transfer(id);
                                app.dispatch(effects, tx);
                            })
                            .build(k)
                            .key(format!("transfer-resume-{id}")),
                    )
                    .action(
                        Button::new(copy::DISCARD_BUTTON)
                            .variant(ButtonVariant::Danger)
                            .disabled(quitting)
                            .press_on_return(false)
                            .on_press(move |app: &mut GuiApp| app.state.open_discard_transfer(id))
                            .build(k)
                            .key(format!("transfer-discard-{id}")),
                    );
            } else if !*discarding && let Some(action) = notice.action {
                let variant = if action == ErrorAction::CopyDetails {
                    ButtonVariant::Neutral
                } else {
                    ButtonVariant::Contrast
                };
                callout = callout.action(
                    Button::new(action.label())
                        .variant(variant)
                        .disabled(
                            quitting
                                || (retry_unavailable
                                    && action != ErrorAction::CopyDetails
                                    && action != ErrorAction::SendWithCode),
                        )
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                            let effects = app.state.trigger_transfer_action(id, action);
                            app.dispatch(effects, tx);
                        })
                        .build(k)
                        .key(format!("transfer-action-{id}")),
                );
            }

            if !notice.details.is_empty() {
                let label = if entry.details_expanded {
                    copy::HIDE_DETAILS
                } else {
                    copy::SHOW_DETAILS
                };
                callout = callout.action(
                    Button::new(label)
                        .variant(ButtonVariant::Ghost)
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp| app.state.toggle_transfer_details(id))
                        .build(k)
                        .key(format!("transfer-details-toggle-{id}")),
                );
                if notice.action != Some(ErrorAction::CopyDetails) || entry.can_resume() {
                    callout = callout.action(
                        Button::new(copy::COPY_DETAILS)
                            .variant(ButtonVariant::Ghost)
                            .press_on_return(true)
                            .on_press(move |app: &mut GuiApp, tx: &mut Tx| {
                                let effects = app.state.copy_transfer_details(id);
                                app.dispatch(effects, tx);
                            })
                            .build(k)
                            .key(format!("transfer-copy-details-{id}")),
                    );
                }
            }

            // Dismissing kept data would leave it on the disk with no way back to it here.
            if entry.can_resume() || *discarding {
                if let Some(folder) = entry.folder() {
                    callout = callout.child(
                        text(copy::kept_data_note(&app::safe_text(
                            &folder.display().to_string(),
                        )))
                        .key(format!("transfer-kept-note-{id}"))
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap(),
                    );
                }
            } else {
                callout = callout.action(
                    Button::new(copy::DISMISS)
                        .variant(ButtonVariant::Ghost)
                        .press_on_return(true)
                        .on_press(move |app: &mut GuiApp| app.state.dismiss_transfer(id))
                        .build(k)
                        .key(format!("transfer-dismiss-{id}")),
                );
            }

            card = card.child(callout.build(k).key(format!("transfer-error-{id}")));
        }
    }

    if let Some(note) = &entry.info_note {
        card = card.child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(note.as_str())
                        .key(format!("transfer-note-{id}"))
                        .font(k.ty.caption())
                        .color(c.text_muted)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                )
                .child(spacer()),
        );
    }

    card
}
