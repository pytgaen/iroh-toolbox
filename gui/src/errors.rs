//! Translates structured core failures, steps and peer-name issues into
//! plain-English messages and suggested user actions.
//!
//! Toolkit-free: imports only `iroh_toolbox::app` and `crate::text`.

use iroh_toolbox::app::{self, Failure, FailureKind, PeerNameIssue, PeerRefusal, Step};

use crate::text;

/// Primary recovery action offered alongside an error message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorAction {
    TryAgain,
    NewCode,
    StartAgain,
    UseCommandLine,
    SendWithCode,
    Pair,
    Resume,
    SendAgain,
    ChangeFolder,
    CopyDetails,
}

impl ErrorAction {
    pub const fn label(self) -> &'static str {
        match self {
            Self::TryAgain => text::ACTION_TRY_AGAIN,
            Self::NewCode => text::ACTION_NEW_CODE,
            Self::StartAgain => text::ACTION_START_AGAIN,
            Self::UseCommandLine => text::ACTION_USE_CLI,
            Self::SendWithCode => text::ACTION_SEND_WITH_CODE,
            Self::Pair => text::ACTION_PAIR,
            Self::Resume => text::ACTION_RESUME,
            Self::SendAgain => text::ACTION_SEND_AGAIN,
            Self::ChangeFolder => text::ACTION_CHANGE_FOLDER,
            Self::CopyDetails => text::ACTION_COPY_DETAILS,
        }
    }
}

/// User-facing failure presentation: main sentence, optional action, and redacted details.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorNotice {
    pub kind: FailureKind,
    pub message: String,
    pub action: Option<ErrorAction>,
    pub details: String,
}

/// Maps any [`Failure`] into a safe main message, action, and sanitized details string.
pub fn describe_failure(failure: &Failure) -> ErrorNotice {
    let (message, action) = match &failure.kind {
        FailureKind::NoAnswer => (text::ERR_NO_ANSWER.to_owned(), Some(ErrorAction::TryAgain)),
        FailureKind::WrongCode => (text::ERR_WRONG_CODE.to_owned(), Some(ErrorAction::NewCode)),
        FailureKind::NumberRefused => (
            text::ERR_NUMBER_REFUSED.to_owned(),
            Some(ErrorAction::StartAgain),
        ),
        FailureKind::NumberSkipped => (
            text::ERR_NUMBER_SKIPPED.to_owned(),
            Some(ErrorAction::TryAgain),
        ),
        FailureKind::CodeExpired => (
            text::ERR_CODE_EXPIRED.to_owned(),
            Some(ErrorAction::NewCode),
        ),
        FailureKind::CodeMismatch => (
            text::ERR_CODE_MISMATCH.to_owned(),
            Some(ErrorAction::NewCode),
        ),
        FailureKind::OtherStopped => (
            text::ERR_OTHER_STOPPED.to_owned(),
            Some(ErrorAction::StartAgain),
        ),
        FailureKind::PairingInterrupted => (
            text::ERR_PAIRING_INTERRUPTED.to_owned(),
            Some(ErrorAction::StartAgain),
        ),
        FailureKind::NamesRefused { hidden } => (
            if *hidden {
                text::ERR_HIDDEN_NAMES.to_owned()
            } else {
                text::ERR_UNSAFE_NAMES.to_owned()
            },
            None,
        ),
        FailureKind::NotReceived => (
            text::ERR_NOT_RECEIVED.to_owned(),
            Some(ErrorAction::SendAgain),
        ),
        FailureKind::SenderStopped => (
            text::ERR_SENDER_STOPPED.to_owned(),
            Some(ErrorAction::NewCode),
        ),
        FailureKind::TooLarge => (
            text::ERR_TOO_LARGE.to_owned(),
            Some(ErrorAction::UseCommandLine),
        ),
        FailureKind::PeerNotReceiving { peer } => {
            let safe = app::safe_text(peer);
            (
                text::err_peer_not_receiving(&safe),
                Some(ErrorAction::SendWithCode),
            )
        }
        FailureKind::PeerUnavailable { peer } => {
            let safe = app::safe_text(peer);
            (
                text::err_peer_unavailable(&safe),
                Some(ErrorAction::TryAgain),
            )
        }
        FailureKind::PeerRefused { peer, reason } => {
            let safe = app::safe_text(peer);
            describe_peer_refusal(&safe, *reason)
        }
        FailureKind::NotPaired { peer } => {
            let safe = app::safe_text(peer);
            (text::err_not_paired(&safe), Some(ErrorAction::Pair))
        }
        FailureKind::Lost { kept: Some(bytes) } => {
            let size = app::format_size(*bytes);
            (text::err_lost_kept(&size), Some(ErrorAction::Resume))
        }
        FailureKind::Lost { kept: None } => {
            (text::ERR_LOST_NONE.to_owned(), Some(ErrorAction::TryAgain))
        }
        FailureKind::OutcomeUnknown { peer } => {
            let safe = app::safe_text(peer);
            (
                text::err_outcome_unknown(&safe),
                Some(ErrorAction::SendAgain),
            )
        }
        FailureKind::Destination => (
            text::ERR_DESTINATION.to_owned(),
            Some(ErrorAction::ChangeFolder),
        ),
        FailureKind::DestinationCodeUsed => (
            text::ERR_DESTINATION_CODE_USED.to_owned(),
            Some(ErrorAction::NewCode),
        ),
        FailureKind::TimedOut { kept: Some(bytes) } => {
            let size = app::format_size(*bytes);
            (text::err_timed_out_kept(&size), Some(ErrorAction::Resume))
        }
        FailureKind::TimedOut { kept: None } => {
            (text::ERR_TIMED_OUT.to_owned(), Some(ErrorAction::TryAgain))
        }
        FailureKind::SlotBusy => (text::ERR_SLOT_BUSY.to_owned(), Some(ErrorAction::TryAgain)),
        FailureKind::Passphrase => (text::ERR_PASSPHRASE.to_owned(), Some(ErrorAction::TryAgain)),
        FailureKind::Offline => (text::ERR_OFFLINE.to_owned(), Some(ErrorAction::TryAgain)),
        FailureKind::Stopped { kept: Some(bytes) } => {
            let size = app::format_size(*bytes);
            (text::err_stopped_kept(&size), Some(ErrorAction::Resume))
        }
        FailureKind::Stopped { kept: None } => (text::ERR_STOPPED_NONE.to_owned(), None),
        FailureKind::Other => (text::ERR_OTHER.to_owned(), Some(ErrorAction::CopyDetails)),
    };

    ErrorNotice {
        kind: failure.kind.clone(),
        message,
        action,
        details: app::safe_text(&failure.details),
    }
}

fn describe_peer_refusal(safe_peer: &str, reason: PeerRefusal) -> (String, Option<ErrorAction>) {
    match reason {
        PeerRefusal::TooLarge => (
            text::err_peer_refused_too_large(safe_peer),
            Some(ErrorAction::SendWithCode),
        ),
        PeerRefusal::Exists => (
            text::err_peer_refused_exists(safe_peer),
            Some(ErrorAction::SendWithCode),
        ),
        PeerRefusal::UnsafeNames => (
            text::err_peer_refused_unsafe_names(safe_peer),
            Some(ErrorAction::CopyDetails),
        ),
        PeerRefusal::HiddenNames => (
            text::err_peer_refused_hidden_names(safe_peer),
            Some(ErrorAction::CopyDetails),
        ),
        PeerRefusal::Busy => (
            text::err_peer_refused_busy(safe_peer),
            Some(ErrorAction::TryAgain),
        ),
        PeerRefusal::Failed => (
            text::err_peer_refused_failed(safe_peer),
            Some(ErrorAction::TryAgain),
        ),
    }
}

/// Plain-English description for why our inbox refused an incoming offer.
pub const fn incoming_refusal_reason(reason: PeerRefusal) -> &'static str {
    match reason {
        PeerRefusal::TooLarge => text::INCOMING_REFUSAL_TOO_LARGE,
        PeerRefusal::Exists => text::INCOMING_REFUSAL_EXISTS,
        PeerRefusal::UnsafeNames => text::INCOMING_REFUSAL_UNSAFE_NAMES,
        PeerRefusal::HiddenNames => text::INCOMING_REFUSAL_HIDDEN_NAMES,
        PeerRefusal::Busy => text::INCOMING_REFUSAL_BUSY,
        PeerRefusal::Failed => text::INCOMING_REFUSAL_FAILED,
    }
}

/// Human-readable label for a structured [`Step`].
pub fn step_label(step: Step, peer: Option<&str>, sending: bool) -> String {
    match step {
        Step::Preparing => text::STEP_PREPARING.to_owned(),
        Step::Registering => text::STEP_REGISTERING.to_owned(),
        Step::WaitingForPeer => text::STEP_WAITING_FOR_PEER.to_owned(),
        Step::CheckingCode => text::STEP_CHECKING_CODE.to_owned(),
        Step::Connecting => match peer {
            Some(name) => text::step_connecting(&app::safe_text(name)),
            None => text::STEP_CONNECTING_GENERIC.to_owned(),
        },
        Step::WaitingForTurn => match peer.filter(|_| sending) {
            Some(name) => text::step_waiting_for_turn(&app::safe_text(name)),
            None => text::STEP_WAITING_FOR_TURN_GENERIC.to_owned(),
        },
        Step::Transferring => {
            if sending {
                text::STEP_SENDING.to_owned()
            } else {
                text::STEP_RECEIVING.to_owned()
            }
        }
        Step::Reconnecting => text::STEP_RECONNECTING.to_owned(),
        Step::Publishing => text::STEP_PUBLISHING.to_owned(),
    }
}

/// Explains why a candidate local peer name cannot be used during pairing.
pub fn peer_name_issue_message(issue: &PeerNameIssue) -> String {
    match issue {
        PeerNameIssue::Invalid { name } => text::peer_name_invalid(&app::safe_text(name)),
        PeerNameIssue::Reserved { name } => text::peer_name_reserved(&app::safe_text(name)),
        PeerNameIssue::Taken { name, machine } => {
            text::peer_name_taken(&app::safe_text(name), &app::safe_text(machine))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_failure(kind: FailureKind) -> Failure {
        Failure {
            kind,
            details: "core detail mentioning --max-bytes and --force".into(),
        }
    }

    #[test]
    fn every_failure_kind_has_plain_message_expected_action_and_no_cli_flags() {
        let cases = vec![
            (FailureKind::NoAnswer, Some(ErrorAction::TryAgain)),
            (FailureKind::WrongCode, Some(ErrorAction::NewCode)),
            (FailureKind::NumberRefused, Some(ErrorAction::StartAgain)),
            (FailureKind::NumberSkipped, Some(ErrorAction::TryAgain)),
            (FailureKind::CodeExpired, Some(ErrorAction::NewCode)),
            (FailureKind::CodeMismatch, Some(ErrorAction::NewCode)),
            (FailureKind::OtherStopped, Some(ErrorAction::StartAgain)),
            (
                FailureKind::PairingInterrupted,
                Some(ErrorAction::StartAgain),
            ),
            (FailureKind::NamesRefused { hidden: true }, None),
            (FailureKind::NamesRefused { hidden: false }, None),
            (FailureKind::NotReceived, Some(ErrorAction::SendAgain)),
            (FailureKind::TooLarge, Some(ErrorAction::UseCommandLine)),
            (
                FailureKind::PeerNotReceiving { peer: "nas".into() },
                Some(ErrorAction::SendWithCode),
            ),
            (
                FailureKind::PeerUnavailable { peer: "nas".into() },
                Some(ErrorAction::TryAgain),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::TooLarge,
                },
                Some(ErrorAction::SendWithCode),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::Exists,
                },
                Some(ErrorAction::SendWithCode),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::UnsafeNames,
                },
                Some(ErrorAction::CopyDetails),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::HiddenNames,
                },
                Some(ErrorAction::CopyDetails),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::Busy,
                },
                Some(ErrorAction::TryAgain),
            ),
            (
                FailureKind::PeerRefused {
                    peer: "nas".into(),
                    reason: PeerRefusal::Failed,
                },
                Some(ErrorAction::TryAgain),
            ),
            (
                FailureKind::NotPaired { peer: "nas".into() },
                Some(ErrorAction::Pair),
            ),
            (
                FailureKind::Lost {
                    kept: Some(4 * 1024 * 1024),
                },
                Some(ErrorAction::Resume),
            ),
            (
                FailureKind::Lost { kept: None },
                Some(ErrorAction::TryAgain),
            ),
            (
                FailureKind::OutcomeUnknown { peer: "nas".into() },
                Some(ErrorAction::SendAgain),
            ),
            (FailureKind::Destination, Some(ErrorAction::ChangeFolder)),
            (FailureKind::DestinationCodeUsed, Some(ErrorAction::NewCode)),
            (FailureKind::SenderStopped, Some(ErrorAction::NewCode)),
            (
                FailureKind::TimedOut { kept: Some(1024) },
                Some(ErrorAction::Resume),
            ),
            (
                FailureKind::TimedOut { kept: None },
                Some(ErrorAction::TryAgain),
            ),
            (FailureKind::SlotBusy, Some(ErrorAction::TryAgain)),
            (FailureKind::Passphrase, Some(ErrorAction::TryAgain)),
            (FailureKind::Offline, Some(ErrorAction::TryAgain)),
            (
                FailureKind::Stopped {
                    kept: Some(2 * 1024 * 1024),
                },
                Some(ErrorAction::Resume),
            ),
            (FailureKind::Stopped { kept: None }, None),
            (FailureKind::Other, Some(ErrorAction::CopyDetails)),
        ];

        for (kind, expected_action) in cases {
            let notice = describe_failure(&sample_failure(kind.clone()));
            assert!(!notice.message.is_empty(), "empty message for {kind:?}");
            assert_eq!(notice.action, expected_action, "wrong action for {kind:?}");
            assert!(
                !notice.message.contains("--max-bytes"),
                "main message leaked --max-bytes for {kind:?}"
            );
            assert!(
                !notice.message.contains("--force"),
                "main message leaked --force for {kind:?}"
            );
            assert!(notice.details.contains("--max-bytes"));
        }
    }

    #[test]
    fn remote_peer_names_and_details_are_escaped() {
        let failure = Failure {
            kind: FailureKind::PeerNotReceiving {
                peer: "nas\x1b[31m\u{202e}evil".into(),
            },
            details: "line\x1b[0m\u{202e}detail".into(),
        };
        let notice = describe_failure(&failure);
        assert!(!notice.message.contains('\x1b'));
        assert!(!notice.message.contains('\u{202e}'));
        assert!(!notice.details.contains('\x1b'));
        assert!(!notice.details.contains('\u{202e}'));
    }

    #[test]
    fn step_and_peer_name_issue_labels_cover_all_variants() {
        assert_eq!(
            step_label(Step::Preparing, None, true),
            text::STEP_PREPARING
        );
        assert_eq!(
            step_label(Step::Registering, None, true),
            text::STEP_REGISTERING
        );
        assert_eq!(
            step_label(Step::WaitingForPeer, None, true),
            text::STEP_WAITING_FOR_PEER
        );
        assert_eq!(
            step_label(Step::CheckingCode, None, false),
            text::STEP_CHECKING_CODE
        );
        assert_eq!(
            step_label(Step::Connecting, Some("nas"), true),
            "Connecting to nas"
        );
        assert_eq!(
            step_label(Step::WaitingForTurn, Some("nas"), true),
            "nas is receiving another transfer"
        );
        assert_eq!(
            step_label(Step::WaitingForTurn, Some("nas"), false),
            text::STEP_WAITING_FOR_TURN_GENERIC
        );
        assert_eq!(
            step_label(Step::Transferring, None, true),
            text::STEP_SENDING
        );
        assert_eq!(
            step_label(Step::Transferring, None, false),
            text::STEP_RECEIVING
        );
        assert_eq!(
            step_label(Step::Publishing, None, false),
            text::STEP_PUBLISHING
        );
        assert_eq!(
            step_label(Step::Reconnecting, Some("nas"), true),
            text::STEP_RECONNECTING
        );

        let taken = peer_name_issue_message(&PeerNameIssue::Taken {
            name: "nas".into(),
            machine: "abcd1234".into(),
        });
        assert!(taken.contains("nas") && taken.contains("abcd1234"));
    }
}
