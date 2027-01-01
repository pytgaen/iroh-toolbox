//! Every user-visible string shown by the desktop app.
//!
//! Kept in one toolkit-free module (no Rune imports) so copy stays consistent
//! with the CLI and documentation and can be translated later.

pub const WINDOW_TITLE: &str = "iroh-toolbox";

// Header & machine summary
pub const LOADING: &str = "Loading…";
pub const RELAY_PUBLIC: &str = "Public relays";
pub const RELAY_DIRECT_ONLY: &str = "Direct only";
pub const KEY_PROTECTED: &str = "Protected key";
pub const PAIR_BUTTON: &str = "Pair a machine";
pub const RENAME_MACHINE_BUTTON: &str = "Rename…";

pub fn relay_custom(url: &str) -> String {
    format!("Relay: {url}")
}

pub fn machine_key_label(short_key: &str) -> String {
    format!("Key {short_key}")
}

// Main screen sections & actions
pub const DROP_ZONE_PROMPT: &str = "Drop a file or folder here";
pub const DROP_ZONE_LABEL: &str = "Drop a file or folder here";
pub const DROP_ACTIVE_HINT: &str = "Release to select this item";
pub const DROP_MULTIPLE_REFUSED: &str = "Put them in one folder first";
pub const CHOOSE_FILE: &str = "Choose file";
pub const CHOOSE_FOLDER: &str = "Choose folder";
pub const BACK: &str = "Back";
pub const OR: &str = "or";
pub const NO_ACTIVE_TRANSFERS: &str = "No active transfers";
pub const EMPTY_TRANSFERS: &str =
    "No transfers yet. Items sent and received in this session appear here.";
pub const FILE_ACTION: &str = "File action";
pub const RECEIVE: &str = "Receive";
pub const SHARE: &str = "Share";
pub const FETCH_FROM_MACHINE: &str = "Fetch from a paired machine";
pub const FETCH_PAIR_HINT: &str = "Pair a machine to fetch what it shares.";
pub const SHARE_PAIR_HINT: &str = "Pair a machine to share files.";
pub const SHARE_FETCH_HINT: &str =
    "On the other machine, open Files → Receive → Fetch from a paired machine.";
pub const REMOVE_SELECTION: &str = "Remove selection";
pub const CREATE_CODE: &str = "Create code";
pub const START_SHARING: &str = "Start sharing";

pub fn send_hint(peer: &str) -> String {
    format!("On {peer}, allow incoming files in Files → Receive. No code needed.")
}

pub fn fetch_action(peer: Option<&str>) -> String {
    peer.map_or_else(|| "Fetch".into(), |name| format!("Fetch from {name}"))
}

pub const INBOX_LABEL: &str = "Allow incoming files from my machines";
pub const INBOX_OFF: &str = "Off";
pub const INBOX_CONFIRM_TITLE: &str = "Allow incoming files?";
pub const INBOX_CONFIRM_DESCRIPTION: &str = "All paired machines can send files here while the app stays open, up to 1 GiB per offer. Existing files are never replaced.";
pub const INBOX_ENABLE: &str = "Turn on";
pub const INBOX_NO_PEERS: &str = "Pair a machine first.";
pub const INBOX_STARTING: &str = "Starting…";
pub const INBOX_STOPPING: &str = "Stopping…";
pub const INBOX_CHANGE_FOLDER: &str = "Change folder…";
pub const INBOX_STOP_RECEIVING: &str = "Stop and turn off";
pub const INBOX_STOP_RECEIVING_LABEL: &str =
    "Stop this transfer and turn off incoming files from my machines";

pub fn inbox_waiting(folder: &str) -> String {
    format!("Waiting, saving to {folder}")
}

pub fn inbox_receiving(item: &str, peer: &str) -> String {
    format!("Receiving {item} from {peer}")
}

pub const TAKEOVER_TITLE: &str = "Another machine used this machine's address";

pub fn takeover_taken(slot: &str) -> String {
    format!(
        "Another machine registered this machine's {slot} address on the relay. Incoming transfers may be disrupted. To get a new address, run {ROTATE_ADDRESS_COMMAND} with the command-line tool, then pair your machines again."
    )
}

pub fn takeover_restored(slot: &str) -> String {
    format!(
        "This machine's {slot} address is back on the relay, but another machine previously used it. To get a new address, run {ROTATE_ADDRESS_COMMAND} with the command-line tool, then pair your machines again."
    )
}

/// Changing the address is only offered by the command-line tool, so the banner lets
/// the user copy the exact command.
pub const ROTATE_ADDRESS_COMMAND: &str = "iroh-toolbox id rotate --address";
pub const COPY_COMMAND: &str = "Copy command";
pub const COMMAND_COPIED: &str = "Command copied to clipboard.";

pub const MY_MACHINES_HEADING: &str = "My machines";
pub const NO_PEERS_MESSAGE: &str =
    "No paired machines yet. Pair another machine to send files directly.";
pub const PEER_SEND: &str = "Send…";

pub fn peer_paired_on(date: &str) -> String {
    format!("paired {date}")
}

pub fn peer_actions_label(peer: &str) -> String {
    format!("More actions for {peer}")
}

pub fn peer_send_label(peer: &str) -> String {
    format!("Send to {peer}")
}

// Transfers list & code cards
pub const TRANSFERS_HEADING: &str = "Transfers";
pub const STOP: &str = "Stop";
pub const STOPPING: &str = "Stopping…";
pub const RESUME: &str = "Resume";
pub const DISCARD: &str = "Discard";
pub const DISCARD_BUTTON: &str = "Discard…";
pub const DISCARD_TITLE: &str = "Discard partial data?";
pub const DISCARD_BUSY: &str = "Wait for the partial data to be discarded before fetching again.";
pub const DISCARD_RECEIVING: &str =
    "Stop the active download before discarding partial data for this destination.";
pub const TRANSFER_PEER_CHANGED: &str =
    "This machine’s pairing changed. Choose the machine again in Files.";

pub fn discard_description(peer: Option<&str>, folder: &str) -> String {
    match peer {
        Some(peer) => {
            format!(
                "This removes all partial data kept in {folder} this session for machines named “{peer}”."
            )
        }
        None => format!("This removes the partial data kept for this download in {folder}."),
    }
}
pub const SHOW_IN_FOLDER: &str = "Show in folder";
pub const COPY_CODE: &str = "Copy";
pub const CODE_COPIED_NOTE: &str = "Code copied. Clipboard clears automatically in 2 minutes.";
pub const CODE_EXPIRED: &str = "Code expired";
pub const CODE_READY_ANNOUNCEMENT: &str = "The code is ready to share.";
pub const SEND_CODE_CLI_HINT: &str = "On the other machine, open Files → Receive and enter this code, or run iroh-toolbox receive code:";
pub const PAIR_CODE_CLI_HINT: &str = "On the other machine, open Machines → Pair a machine and enter this code, or run iroh-toolbox pair code:";
pub const CODE_NOT_VISIBLE_WARNING: &str =
    "The code is not visible on the relay yet. Still trying…";
pub const SENT_WITH_CODE_DONE: &str = "Sent. The other machine checks the files.";
pub const PAIRED_UNCONFIRMED_WARNING: &str =
    "The other machine did not confirm this pairing. Pair again or remove it.";
pub const DISCARDED_NOTE: &str = "Kept data removed.";
pub const USE_CLI_HINT: &str = "With the command-line tool, run iroh-toolbox receive code: with a higher size limit to accept this transfer.";
pub const DISMISS: &str = "Dismiss";

pub fn use_cli_peer_hint(peer: &str) -> String {
    format!(
        "With the command-line tool, run iroh-toolbox receive peer:{peer} with a higher size limit to accept this transfer."
    )
}

/// Shown under a stopped reception until its data is resumed or discarded.
pub fn kept_data_note(folder: &str) -> String {
    format!("The verified data stays in a hidden folder in {folder} until you resume or discard.")
}

pub fn code_time_left(secs: u64) -> String {
    if secs == 0 {
        return CODE_EXPIRED.to_owned();
    }
    let minutes = secs / 60;
    let rem = secs % 60;
    format!("{minutes}:{rem:02} left")
}

pub fn received_summary(name: &str, files: &str, size: &str) -> String {
    format!("Received {name} — {files}, {size}, verified")
}

pub fn paired_summary(name: &str) -> String {
    format!("Paired with {name}")
}

pub fn sending_title(name: &str) -> String {
    format!("Sending {name}")
}

pub fn send_to_peer_title(item: &str, peer: &str) -> String {
    format!("{item} → {peer}")
}

pub fn sent_to_peer_done(peer: &str, item: &str) -> String {
    format!("{peer} received {item}.")
}

pub fn sent_to_peer_identical(peer: &str, item: &str) -> String {
    format!("{peer} already has the same {item}.")
}

pub fn incoming_title(item: &str, peer: &str) -> String {
    format!("{item} ← {peer}")
}

pub fn incoming_received_summary(item: &str, peer: &str, files: &str, size: &str) -> String {
    format!("Received {item} from {peer} — {files}, {size}, verified")
}

pub fn incoming_identical_summary(item: &str, peer: &str) -> String {
    format!("{item} from {peer} is already in the folder with the same content.")
}

pub fn incoming_refused_summary(item: &str, peer: &str, reason: &str) -> String {
    format!("Refused {item} from {peer}: {reason}.")
}

pub fn incoming_interrupted_summary(item: &str, peer: &str) -> String {
    format!("Interrupted while receiving {item} from {peer}.")
}

pub fn incoming_failed_summary(item: &str, peer: &str) -> String {
    format!("Could not receive {item} from {peer}.")
}

pub const INCOMING_REFUSAL_TOO_LARGE: &str = "larger than the 1 GiB inbox limit";
pub const INCOMING_REFUSAL_EXISTS: &str = "already exists in the folder";
pub const INCOMING_REFUSAL_UNSAFE_NAMES: &str = "contains unsafe file names";
pub const INCOMING_REFUSAL_HIDDEN_NAMES: &str = "contains names starting with a dot";
pub const INCOMING_REFUSAL_BUSY: &str = "another transfer is already running";
pub const INCOMING_REFUSAL_FAILED: &str = "transfer could not be completed";

pub const RECEIVING_WITH_CODE_TITLE: &str = "Receive with a code";
pub const PAIRING_TITLE: &str = "Pairing a machine";

pub fn progress_bytes(done: &str, total: &str, pct: u32) -> String {
    format!("{done} / {total} ({pct} %)")
}

// Files
pub const SEND_TITLE: &str = "Send";
pub const SEND_TO_MACHINE_HEADING: &str = "Send to";
pub const PEER_FETCH: &str = "Fetch…";
pub const SEND_SHARE_HEADING: &str = "Let my paired machines fetch this item";
pub const SEND_OFFER_ONCE_OPTION: &str = "One download";
pub const SEND_OFFER_ONCE_DESCRIPTION: &str =
    "The first paired machine that clicks Fetch receives it, then sharing stops.";
pub const SEND_OFFER_SHARE_OPTION: &str = "Until I stop sharing";
pub const SEND_OFFER_SHARE_DESCRIPTION: &str =
    "Multiple paired machines can fetch it until you click Stop.";
pub const SEND_OFFER_BUSY: &str =
    "You are already sharing an item. Stop it first to share another one.";
pub const OFFER_WAITING_ONCE: &str = "Waiting for a paired machine to fetch…";
pub const OFFER_WAITING_SHARE: &str = "Sharing with your paired machines — click Stop when done.";

pub fn peer_fetch_label(peer: &str) -> String {
    format!("Fetch shared files from {peer}")
}

pub fn offering_title(name: &str, share: bool) -> String {
    if share {
        format!("Sharing {name} with my machines")
    } else {
        format!("Offering {name} to my machines")
    }
}

pub fn fetching_from_peer_title(peer: &str) -> String {
    format!("Fetching from {peer}")
}

pub fn offer_stopped_summary(name: &str, share: bool) -> String {
    if share {
        format!("Stopped sharing {name}.")
    } else {
        format!("Stopped offering {name}.")
    }
}

pub fn offer_delivered_summary(peer: &str, name: &str, identical: bool) -> String {
    if identical {
        format!("{peer} already had an identical copy of {name}.")
    } else {
        format!("{peer} fetched {name} — verified.")
    }
}

pub fn fetched_identical_summary(peer: &str, name: &str) -> String {
    format!("Already have an identical copy of {name} from {peer}.")
}

pub fn fetched_from_peer_summary(peer: &str, name: &str, files: &str, size: &str) -> String {
    format!("Fetched {name} from {peer} — {files}, {size}, verified.")
}
pub const SEND_WITH_CODE_OPTION: &str = "One-time code";
pub const SEND_WITH_CODE_DESCRIPTION: &str = "No pairing needed. Give the code to the recipient.";
pub fn send_action(peer: &str) -> String {
    format!("Send to {peer}")
}

// Peer menu, rename, and remove dialogs
pub const MENU_RENAME: &str = "Rename…";
pub const MENU_REMOVE: &str = "Remove…";
pub const MENU_JOIN_CHAT: &str = "Join chat";
pub const MENU_RETURN_CHAT: &str = "Return to chat";
pub const MENU_DISABLED_PAIRING: &str = "Unavailable while pairing";
pub const RENAME_MACHINE_TITLE: &str = "Rename this machine";
pub const RENAME_MACHINE_DESCRIPTION: &str =
    "This name is announced when pairing with another machine.";
pub const RENAME_MACHINE_LABEL: &str = "Machine name";
pub const RENAME_PEER_TITLE: &str = "Rename paired machine";
pub const RENAME_SAVE: &str = "Rename";

pub fn rename_peer_description(old: &str) -> String {
    format!("Choose a new local name for {old}.")
}

pub fn machine_renamed_announcement(name: &str) -> String {
    format!("This machine is now named {name}.")
}

pub fn peer_renamed_announcement(old: &str, new: &str) -> String {
    format!("Renamed {old} to {new}.")
}

pub fn remove_peer_title(name: &str) -> String {
    format!("Remove {name}?")
}

pub fn remove_peer_description(name: &str) -> String {
    format!("The next connection from {name} is refused. Open sessions continue.")
}

pub const REMOVE_CONFIRM: &str = "Remove";

pub fn peer_removed_announcement(name: &str) -> String {
    format!("Removed {name}.")
}

// Quit confirmation dialog
pub fn quit_title(transfers: usize, pairings: usize, shares: usize, chat: bool) -> String {
    match (transfers, pairings, shares, chat) {
        (0, 0, 0, true) => "A chat is open. Leave it and quit?".to_owned(),
        (0, 1, 0, false) => "A pairing is in progress. Stop it and quit?".to_owned(),
        (0, 0, 1, false) => "You are sharing an item. Stop sharing and quit?".to_owned(),
        (1, 0, 0, false) => "1 transfer is running. Stop it and quit?".to_owned(),
        (count, 0, 0, false) => format!("{count} transfers are running. Stop them and quit?"),
        _ => {
            let count = transfers + pairings + shares + usize::from(chat);
            format!("{count} activities are running. Stop them and quit?")
        }
    }
}

pub const QUIT_DESCRIPTION: &str = "Everything is stopped cleanly. To resume a partial reception later, receive again with the same code and folder.";
pub const QUIT_CHAT_DESCRIPTION: &str = "The conversation is not saved.";
pub const QUIT_CONFIRM: &str = "Stop and quit";
pub const QUIT_STOPPING: &str = "Stopping active transfers before quitting…";

// Inline reception by code
pub const RECEIVE_CODE_TITLE: &str = "Receive with a code";
pub const RECEIVE_CODE_DESCRIPTION: &str = "You’ll confirm the sender before downloading.";
pub const CODE_FIELD_LABEL: &str = "Code";
pub const CODE_FIELD_PLACEHOLDER: &str = "six words from the other machine";
pub const CODE_INVALID_ERROR: &str = "Enter six valid code words.";
pub const DESTINATION_LABEL: &str = "Save to";
pub const DESTINATION_UNSET: &str = "No folder chosen";
pub const DESTINATION_REQUIRED_ERROR: &str = "Choose a destination folder first.";
pub const CHANGE_FOLDER: &str = "Change…";
pub const RECEIVE_START: &str = "Continue";

// Pair modal
pub const PAIR_TITLE: &str = "Pair a machine";
pub const PAIR_DESCRIPTION: &str =
    "Create a one-use code to share aloud, or type a code created on the other machine.";
pub const PAIR_CREATE_CODE: &str = "Create a code";
pub const PAIR_TYPE_CODE: &str = "Type a code";
pub const PAIR_START: &str = "Pair";
pub const PAIR_ALREADY_RUNNING: &str = "A pairing is already in progress.";

// Number confirmation dialog
pub const NUMBER_TITLE: &str = "Check that you are talking to the right one";
pub const NUMBER_READ_ALOUD: &str = "Read this number aloud:";
pub const NUMBER_TYPE_THEIRS: &str = "Type the number they read:";
pub const NUMBER_PLACEHOLDER: &str = "6 digits";
pub const NUMBER_MISMATCH_RETRY: &str = "That did not match. Try again.";
pub const NUMBER_CHECK: &str = "Check";
pub const NUMBER_KEEP_READING: &str =
    "Read this number to the other person. They still need to type it.";
pub const NUMBER_PROMPT_ANNOUNCEMENT: &str =
    "Confirmation number check required. Read your number aloud and type theirs.";

pub fn number_attempts_left(attempts: usize) -> String {
    if attempts == 1 {
        "1 attempt left".to_owned()
    } else {
        format!("{attempts} attempts left")
    }
}

// Replace confirmation dialog
pub const REPLACE_TITLE: &str = "Replace existing items?";
pub const REPLACE_FILES_HEADING: &str = "Files to replace";
pub const REPLACE_FOLDERS_HEADING: &str = "Folders to merge";
pub const REPLACE_CONFIRM: &str = "Replace";
pub const REPLACE_PROMPT_ANNOUNCEMENT: &str =
    "Existing items found in the destination folder. Confirm replacement or cancel.";

pub fn replace_description(folder: &str) -> String {
    format!("Some items already exist in {folder}. Nothing has been overwritten yet.")
}

// Peer name conflict dialog
pub const PEER_NAME_TITLE: &str = "Choose a name for this machine";
pub const PEER_NAME_LABEL: &str = "Machine name";
pub const PEER_NAME_PLACEHOLDER: &str = "e.g. nas";
pub const PEER_NAME_USE: &str = "Use name";

// Passphrase dialog
pub const PASSPHRASE_TITLE: &str = "Unlock this machine's key";
pub const PASSPHRASE_DESCRIPTION: &str =
    "Enter the passphrase protecting this machine's identity key.";
pub const PASSPHRASE_LABEL: &str = "Passphrase";
pub const PASSPHRASE_PLACEHOLDER: &str = "Enter passphrase";
pub const PASSPHRASE_WRONG: &str = "Wrong passphrase. Try again.";
pub const PASSPHRASE_SHOW: &str = "Show passphrase";
pub const PASSPHRASE_HIDE: &str = "Hide passphrase";
pub const PASSPHRASE_UNLOCK: &str = "Unlock";
pub const PASSPHRASE_CANCELLED_ANNOUNCEMENT: &str = "Passphrase entry cancelled.";
pub const PASSPHRASE_PROMPT_ANNOUNCEMENT: &str =
    "Passphrase required to unlock this machine's key.";
pub const CANCEL: &str = "Cancel";

// Errors & diagnostics
pub const LOAD_ERROR_TITLE: &str = "Could not open iroh-toolbox";
pub const SHOW_DETAILS: &str = "Details";
pub const HIDE_DETAILS: &str = "Hide details";
pub const COPY_DETAILS: &str = "Copy details";
pub const DETAILS_COPIED: &str = "Details copied to clipboard.";
pub const REVEAL_FAILED: &str = "Could not open the folder in the system file manager.";
pub const FILE_DIALOG_FAILED: &str =
    "The system file chooser could not open. To send an item, drop it on the window instead.";
pub const FOLDER_DIALOG_FAILED: &str = "The system folder chooser could not open.";

// Failure actions
pub const ACTION_TRY_AGAIN: &str = "Try again";
pub const ACTION_NEW_CODE: &str = "New code";
pub const ACTION_START_AGAIN: &str = "Start again";
pub const ACTION_USE_CLI: &str = "Use the command line";
pub const ACTION_SEND_WITH_CODE: &str = "Send with a code";
pub const ACTION_PAIR: &str = "Pair";
pub const ACTION_RESUME: &str = "Resume";
pub const ACTION_SEND_AGAIN: &str = "Send again";
pub const ACTION_CHANGE_FOLDER: &str = "Change folder";
pub const ACTION_COPY_DETAILS: &str = "Copy details";

// Failure main messages (never expose CLI flags like --max-bytes or --force)
pub const ERR_NO_ANSWER: &str = "No machine answered with this code. Check the words, and that the other machine is still waiting.";
pub const ERR_WRONG_CODE: &str = "The codes do not match. A code works only once.";
pub const ERR_NUMBER_REFUSED: &str = "The numbers did not match. Nothing was shared.";
pub const ERR_NUMBER_SKIPPED: &str =
    "The other machine skips the number check. Create a new code there, without --no-verify.";
pub const ERR_CODE_EXPIRED: &str = "Nobody used the code in time. Create a new one.";
pub const ERR_CODE_MISMATCH: &str = "The other machine used this code for another action, or runs an incompatible version. Choose the same action on both machines and use a new code.";
pub const ERR_OTHER_STOPPED: &str = "The other person stopped before the check was complete.";
pub const ERR_PAIRING_INTERRUPTED: &str =
    "The check took too long or the connection was lost. Start again with a new code.";
pub const ERR_HIDDEN_NAMES: &str = "Nothing was saved: some names start with a dot, which the app does not accept. Ask the sender to rename them or to send an archive.";
pub const ERR_UNSAFE_NAMES: &str = "Nothing was saved: a file name is not safe on this machine. Ask the sender to rename it or to send an archive.";
pub const ERR_NOT_RECEIVED: &str = "The other machine stopped without keeping the files. Ask what happened there, then send again.";
pub const ERR_SENDER_STOPPED: &str =
    "The other person stopped sending. Nothing was saved. Ask them to send again with a new code.";
pub const ERR_KEY_LOCKED: &str =
    "This machine's key is still locked. Enter its passphrase to continue.";
pub const ERR_TOO_LARGE: &str =
    "This is larger than the 10 GiB the app accepts. Ask the sender to split it.";
pub const ERR_LOST_NONE: &str = "The connection was lost.";
pub const ERR_DESTINATION: &str = "The folder cannot be written, or an item is in the way.";
pub const ERR_DESTINATION_CODE_USED: &str = "Nothing was saved: the folder cannot be written, or an item was not replaced. This code has been used. Choose another folder if needed, then ask for a new code.";
pub const ERR_TIMED_OUT: &str = "The transfer took more than one hour, the app's limit. Send less at a time, or use the command line, which can wait longer.";
pub const ERR_SLOT_BUSY: &str =
    "Another iroh-toolbox is already running this service on this machine.";
pub const ERR_PASSPHRASE: &str = "Wrong passphrase.";
pub const ERR_OFFLINE: &str = "No relay can be reached. Check the network.";
pub const ERR_STOPPED_NONE: &str = "Stopped.";
pub const ERR_OTHER: &str = "Something went wrong.";

pub fn err_peer_not_receiving(peer: &str) -> String {
    format!("{peer} is not receiving. Turn on reception there, or send with a code.")
}

pub fn err_peer_unavailable(peer: &str) -> String {
    format!(
        "{peer} is not answering right now. Make sure the matching switch or session is open on {peer}, then try again."
    )
}

pub fn err_peer_refused_too_large(peer: &str) -> String {
    format!("{peer} refused the transfer because it is larger than its inbox accepts.")
}

pub fn err_peer_refused_exists(peer: &str) -> String {
    format!("{peer} already has an item with that name.")
}

pub fn err_peer_refused_unsafe_names(peer: &str) -> String {
    format!("{peer} refused the transfer because a file name is not safe to save.")
}

pub fn err_peer_refused_hidden_names(peer: &str) -> String {
    format!("{peer} refused the transfer because it contains names starting with a dot.")
}

pub fn err_peer_refused_busy(peer: &str) -> String {
    format!("{peer} is busy right now.")
}

pub fn err_peer_refused_failed(peer: &str) -> String {
    format!("{peer} could not accept the transfer.")
}

pub fn err_not_paired(peer: &str) -> String {
    format!("{peer} no longer recognizes this machine. Pair again.")
}

pub fn err_lost_kept(size: &str) -> String {
    format!("The connection was lost. {size} is kept.")
}

pub fn err_timed_out_kept(size: &str) -> String {
    format!("The transfer took more than one hour, the app's limit. {size} is kept.")
}

pub fn err_outcome_unknown(peer: &str) -> String {
    format!("The connection was lost before {peer} confirmed. Check on {peer}.")
}

pub fn err_stopped_kept(size: &str) -> String {
    format!("Stopped. {size} is kept.")
}

// Steps
pub const STEP_PREPARING: &str = "Preparing files";
pub const STEP_REGISTERING: &str = "Connecting to the network";
pub const STEP_WAITING_FOR_PEER: &str = "Waiting for the other machine";
pub const STEP_CHECKING_CODE: &str = "Checking the code";
pub const STEP_CONNECTING_GENERIC: &str = "Connecting";
pub const STEP_RECONNECTING: &str = "Connection lost. Reconnecting…";
pub const STEP_WAITING_FOR_TURN_GENERIC: &str = "Waiting for another transfer to finish";
pub const STEP_SENDING: &str = "Sending";
pub const STEP_RECEIVING: &str = "Receiving";
pub const STEP_PUBLISHING: &str = "Saving files";

pub fn step_connecting(peer: &str) -> String {
    format!("Connecting to {peer}")
}

pub fn step_waiting_for_turn(peer: &str) -> String {
    format!("{peer} is receiving another transfer")
}

// Peer name issues
pub fn peer_name_invalid(name: &str) -> String {
    format!("“{name}” is not a valid machine name. Choose another name.")
}

pub fn peer_name_reserved(name: &str) -> String {
    format!("“{name}” is reserved. Choose another name.")
}

pub fn peer_name_taken(name: &str, machine: &str) -> String {
    format!("“{name}” is already used for {machine}. Choose another name.")
}

// Top-level navigation tabs
pub const TABS_LABEL: &str = "Sections";
pub const TAB_FILES: &str = "Files";
pub const TAB_CHAT: &str = "Chat";
pub const TAB_MACHINES: &str = "Machines";
pub const TAB_DIAGNOSTICS: &str = "Diag";

/// Label of the Chat tab with its count of messages and offers not seen yet.
pub fn tab_chat_unread(count: usize) -> String {
    format!("{TAB_CHAT} ({count})")
}

// Chat tab
pub const CHAT_OP_LABEL: &str = "Chat";
pub const CHAT_START_HEADING: &str = "Host a chat";
pub const CHAT_START_DESCRIPTION: &str = "One person can join at a time.";
pub const CHAT_OPEN_CODE_BUTTON: &str = "Create one-time code";
pub const CHAT_OPEN_PEERS_NOTE: &str = "Invite a guest. Paired machines can also join.";
pub const CHAT_GUEST_NOTE: &str = "Invite someone with six words. No pairing needed.";
pub const CHAT_WAIT_PEERS_BUTTON: &str = "Open for paired machines";
pub const CHAT_WAIT_PEERS_NOTE: &str = "Only your paired machines can join. No code needed.";
pub const CHAT_PAIR_FIRST: &str = "Pair a machine in Machines to use this option.";
pub const CHAT_DIRECT_ONLY_CODE_NOTE: &str =
    "Code-based chat needs a relay. Use a paired machine in direct-only mode.";
pub const CHAT_JOIN_HEADING: &str = "Join existing chat";
pub const CHAT_JOIN_HINT: &str = "Choose a paired machine or enter a code.";
pub const CHAT_JOIN_DIRECT: &str = "Choose a paired machine.";
pub const CHAT_HOST_FIRST: &str = "The other person must open a chat first.";
pub const CHAT_JOIN_PEER_LABEL: &str = "Paired machine";
pub const CHAT_JOIN_PEER_BUTTON: &str = "Join";
pub const CHAT_JOIN_NO_PEERS: &str = "Enter the six words from the host.";
pub const CHAT_JOIN_CODE_LABEL: &str = "One-time code";
pub const CHAT_JOIN_CODE_PLACEHOLDER: &str = "Enter the six words";
pub const CHAT_JOIN_CODE_BUTTON: &str = "Join with code";
pub const CHAT_CODE_HINT: &str = "On the other machine, open Chat → Join existing chat and enter this code, or run iroh-toolbox chat connect code:";
pub const CHAT_WAITING_PEERS_STATUS: &str = "Waiting for a paired machine to join…";
pub const CHAT_ADMISSION_CODE: &str = "Admitted by code";
pub const CHAT_CONNECTED: &str = "Connected";
pub const CHAT_RECONNECTING: &str = "Reconnecting…";
pub const CHAT_ENDED_BADGE: &str = "Ended";
pub const CHAT_LEAVE_BUTTON: &str = "Leave chat";
pub const CHAT_LEAVE_TITLE: &str = "Leave this chat?";
pub const CHAT_LEAVE_DESCRIPTION: &str = "The messages in this session will disappear.";
pub const CHAT_NEW_BUTTON: &str = "New chat";
pub const CHAT_TRANSCRIPT_LABEL: &str = "Chat messages";
pub const CHAT_EMPTY_TRANSCRIPT: &str =
    "Chat ready. Messages stay in memory only and are never written to disk.";
pub const CHAT_YOU_LABEL: &str = "You";
pub const CHAT_PEER_FALLBACK: &str = "Peer";
pub const CHAT_SENT_LABEL: &str = "Sent";
pub const CHAT_DELIVERED_LABEL: &str = "Delivered";
pub const CHAT_COMPOSER_LABEL: &str = "Message";
pub const CHAT_COMPOSER_PLACEHOLDER: &str =
    "Write a message (Enter to send, Shift+Enter for a new line)…";
pub const CHAT_ATTACH_FILE: &str = "Attach file";
pub const CHAT_ATTACH_FOLDER: &str = "Attach folder";
pub const CHAT_SEND_BUTTON: &str = "Send";
pub const CHAT_ACCEPT_BUTTON: &str = "Accept…";
pub const CHAT_REFUSE_BUTTON: &str = "Refuse";
pub const CHAT_OFFER_WAITING: &str = "Waiting for the other machine to accept…";
pub const CHAT_OFFER_ACCEPTED: &str = "Accepted — starting transfer…";
pub const CHAT_OFFER_REFUSED: &str = "Refused.";
pub const CHAT_OFFER_WITHDRAWN: &str = "Withdrawn by sender.";
pub const CHAT_OFFER_CANCELLED: &str = "Cancelled.";
pub const CHAT_OFFER_EXPIRED: &str = "Offer expired.";
pub const CHAT_ENDED_BY_YOU: &str = "You left the chat.";
pub const CHAT_CODE_EXPIRED_NOTE: &str =
    "Nobody used the code in time. Your paired machines can still join.";
pub const CHAT_CODE_FAILED_NOTE: &str =
    "The code can no longer be used. Your paired machines can still join.";
pub const CHAT_SEND_FAILED: &str = "The message could not be sent. It is still in the text field.";

pub fn chat_too_long(limit_kib: usize) -> String {
    format!("The message is longer than {limit_kib} KiB. Shorten it or send it as a file.")
}

pub fn chat_new_message(sender: &str) -> String {
    format!("New message from {sender}")
}

pub fn chat_admission_peer(peer: &str) -> String {
    format!("Paired machine: {peer}")
}

pub fn chat_offer_preparing(name: &str) -> String {
    format!("Preparing {name}…")
}

pub fn chat_offer_outgoing_title(name: &str) -> String {
    format!("Sending {name}")
}

pub fn chat_offer_incoming_title(sender: &str, name: &str) -> String {
    format!("{sender} offers {name}")
}

pub fn chat_offer_meta(size: &str, files: &str) -> String {
    format!("{size} · {files}")
}

pub fn chat_offer_sent_done(files: &str, size: &str) -> String {
    format!("Sent — {files}, {size}, verified by the other machine.")
}

pub fn chat_offer_received_done(files: &str, size: &str) -> String {
    format!("Received — {files}, {size}, verified.")
}

pub fn chat_reconnected_notice(resent: usize) -> String {
    match resent {
        0 => "Reconnected.".to_owned(),
        1 => "Reconnected — 1 pending message sent.".to_owned(),
        n => format!("Reconnected — {n} pending messages sent."),
    }
}

pub fn chat_peer_left_notice(sender: &str) -> String {
    format!("{sender} left the chat.")
}

pub fn chat_undelivered_warning(count: usize) -> String {
    match count {
        1 => "1 message could not be confirmed before the chat ended.".to_owned(),
        n => format!("{n} messages could not be confirmed before the chat ended."),
    }
}

pub fn chat_starting_peer(peer: &str, step: &str) -> String {
    format!("Connecting to {peer} — {step}")
}

// Diagnostics & benchmarks
pub const THIS_MACHINE: &str = "This machine";
pub const DIAG_CLIENT: &str = "Client · Test a machine";
pub const DIAG_SERVER_HINT: &str = "Allow incoming tests from paired machines.";
pub const DIAG_PING_HINT: &str = "Measure round-trip time and check the route.";
pub const DIAG_BENCH_HINT: &str = "Measure upload and download speed.";
pub const DIAG_DETAILS: &str = "Details";
pub const DIAG_DETAILS_DONE: &str = "Done";
pub const DIAG_PING_RESULTS: &str = "Ping results";
pub const DIAG_BENCH_RESULTS: &str = "Bench results";

pub fn diag_ping_readout(peer: &str, count: usize, avg_ms: f64, route: &str) -> String {
    format!("{peer} · {route} · {count} replies · {avg_ms:.1} ms avg")
}

pub fn diag_bench_readout(direction: &str, mbps: f64) -> String {
    format!("{direction} {mbps:.1} Mbit/s")
}

pub fn diag_server(local: &str) -> String {
    format!("Server · {local}")
}
pub fn reminder_title(test: &str, peer: &str) -> String {
    format!("Enable the {test} server on {peer}")
}
pub fn reminder_body(test: &str, peer: &str, local: &str) -> String {
    format!(
        "On {peer}, open Diag and turn on {test} server. Leave the app open there.\n\nYou can leave both servers off on {local}."
    )
}
pub fn run_test(test: &str) -> String {
    format!("Run {test}")
}

pub const DIAG_RELAY_HEADING: &str = "Relay check";
pub const DIAG_RELAY_DESCRIPTION: &str =
    "Check that this machine can register with the configured iroh relay.";
pub const DIAG_RELAY_CHECK_BUTTON: &str = "Check relay";
pub const DIAG_RELAY_CHECKING: &str = "Checking relay…";
pub const DIAG_RELAY_DIRECT_ONLY_NOTE: &str = "Relay check is unavailable in direct-only mode.";
pub const DIAG_RELAY_ONLINE: &str = "Online";

pub fn diag_relay_summary(relay: &str, ms: f64, custom: bool) -> String {
    let kind = if custom {
        "custom relay"
    } else {
        "public relay"
    };
    format!("{relay} ({kind}) — registered in {ms:.1} ms")
}

pub const DIAG_TARGET_LABEL: &str = "Paired machine";
pub const DIAG_TARGET_NO_PEERS: &str = "Pair a machine first to run ping or throughput benchmarks.";

pub const DIAG_PING_HEADING: &str = "Ping";
pub const DIAG_PING_SERVE_LABEL: &str = "Ping server";
pub const DIAG_PING_SERVE_WAITING: &str = "Listening for paired machines";
pub const DIAG_PING_COUNT_LABEL: &str = "Ping count";
pub const DIAG_PING_START: &str = "Ping";
pub const DIAG_STEP_PINGING: &str = "Sending pings…";
pub const DIAG_STEP_BENCHMARKING: &str = "Measuring throughput…";

pub fn diag_ping_running(peer: &str, step: &str) -> String {
    format!("Pinging {peer} — {step}")
}

pub fn diag_ping_sample_line(seq: u64, rtt_ms: f64, route: &str, carrier: &str) -> String {
    format!("#{seq}   {rtt_ms:.2} ms   {route} ({carrier})")
}

pub fn diag_ping_summary(
    peer: &str,
    count: usize,
    min_ms: f64,
    avg_ms: f64,
    max_ms: f64,
    route: &str,
) -> String {
    format!(
        "{peer}: {count} replies — min {min_ms:.1} ms, avg {avg_ms:.1} ms, max {max_ms:.1} ms ({route})"
    )
}

pub const DIAG_BENCH_HEADING: &str = "Throughput benchmark";
pub const DIAG_BENCH_SERVE_LABEL: &str = "Bench server";
pub const DIAG_BENCH_SERVE_WAITING: &str = "Waiting for a paired machine";
pub const DIAG_BENCH_SERVE_BUSY: &str = "Measuring throughput…";
pub const DIAG_BENCH_DIRECTION_LABEL: &str = "Direction";
pub const DIAG_BENCH_DIR_UPLOAD: &str = "Upload";
pub const DIAG_BENCH_DIR_DOWNLOAD: &str = "Download";
pub const DIAG_BENCH_DIR_BOTH: &str = "Both";
pub const DIAG_BENCH_SIZE_LABEL: &str = "Transfer size";
pub const DIAG_BENCH_SIZE_4M: &str = "4 MiB";
pub const DIAG_BENCH_SIZE_16M: &str = "16 MiB";
pub const DIAG_BENCH_SIZE_64M: &str = "64 MiB";
pub const DIAG_BENCH_START: &str = "Bench";

pub fn diag_bench_running(peer: &str, step: &str) -> String {
    format!("Benchmarking {peer} — {step}")
}

pub fn diag_bench_live_value(done: &str, total: &str, mbps: f64, route: &str) -> String {
    format!("{done} / {total} · {mbps:.1} Mbit/s · {route}")
}

pub fn diag_bench_result_line(
    direction: &str,
    mbps: f64,
    size: &str,
    seconds: f64,
    route: &str,
    carrier: &str,
) -> String {
    format!("{direction}: {mbps:.1} Mbit/s ({size} in {seconds:.2} s) · {route} ({carrier})")
}
