//! Frames, the closed set of pairing messages, and the channel that carries
//! them while hashing the transcript.
use std::{borrow::Cow, time::Duration};

use anyhow::{Result, ensure};
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

const FRAME_LIMIT: usize = 4096;
const CLOSED: &str = "pairing connection closed";
/// How long a failed read or write waits for the connection's close reason.
const CLOSE_GRACE: Duration = Duration::from_millis(500);

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Frame {
    Hello {
        version: u32,
        purpose: String,
        verify: bool,
        pake: String,
    },
    Confirm {
        mac: String,
    },
    Commit {
        commitment: String,
    },
    Nonce {
        nonce: String,
    },
    Reveal {
        nonce: String,
    },
    Ready {},
    Payload(Body),
    Done {
        mac: String,
    },
    Abort {
        reason: Reason,
    },
}

/// What a `payload` frame carries: the host's ticket (files, chat), the
/// joiner's transfer endpoint (files, chat) or a machine record (pair). Each
/// form has its own required field and `deny_unknown_fields` closes it, so a
/// frame matches exactly one form.
#[derive(Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Body {
    Peer {
        peer: PeerRecord,
    },
    Ticket {
        ticket: String,
    },
    /// The endpoint ID the joiner will transfer from, lowercase hex.
    Endpoint {
        endpoint: String,
    },
}

/// A machine presenting itself: key, address salt and announced name, signed
/// with the machine key over the session transcript. Fields are text so that
/// the frame stays JSON; `deny_unknown_fields` keeps the record closed.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PeerRecord {
    pub(super) machine: String,
    pub(super) salt: String,
    pub(super) name: String,
    pub(super) signature: String,
}

/// Marker error when the SPAKE2 key confirmation fails (wrong code or burned attempt).
#[derive(Debug)]
pub(crate) struct WrongCode;

impl std::fmt::Display for WrongCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(WRONG_CODE)
    }
}

impl std::error::Error for WrongCode {}

/// Marker error when the 6-digit confirmation numbers were declined or mismatched.
#[derive(Debug)]
pub(crate) struct NumberRefused(pub(crate) &'static str);

impl std::fmt::Display for NumberRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for NumberRefused {}

/// Marker error when the person cancels the number question in the desktop app,
/// unlike [`NumberRefused`], which reports wrong numbers.
#[derive(Debug)]
pub(crate) struct NumberCancelled;

impl std::fmt::Display for NumberCancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the confirmation number was cancelled")
    }
}

impl std::error::Error for NumberCancelled {}

/// Marker error when the other machine disabled the confirmation number (`--no-verify`).
#[derive(Debug)]
pub(crate) struct NumberSkipped(pub(crate) &'static str);

impl std::fmt::Display for NumberSkipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for NumberSkipped {}

/// Marker error when the machines cannot pair together: another command, an
/// incompatible version, or `Reason::Mismatch` received, which does not say which.
#[derive(Debug)]
pub(crate) struct Mismatch(pub(crate) Cow<'static, str>);

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Mismatch {}

/// Marker context when the other machine closed the pairing itself, without a
/// [`Reason`]. A lost network keeps the same text, as [`Interrupted`].
#[derive(Debug)]
pub(crate) struct PeerClosed;

impl std::fmt::Display for PeerClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(CLOSED)
    }
}

impl std::error::Error for PeerClosed {}

/// Marker for a pairing that both machines had started and that a lost network
/// or the time limit ended.
#[derive(Debug)]
pub(crate) struct Interrupted(pub(crate) &'static str);

impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Interrupted {}

/// Marker error when a person gave no free name for the new machine: `here`, or
/// on the other machine.
#[derive(Debug)]
pub(crate) struct NameDeclined {
    pub(crate) here: bool,
    pub(crate) message: &'static str,
}

impl std::fmt::Display for NameDeclined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for NameDeclined {}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reason {
    Mismatch,
    Failed,
    Declined,
    NameTaken,
}

impl Reason {
    /// QUIC application close codes: the reason survives even when the
    /// connection closes before the Abort frame is read.
    fn code(self) -> u32 {
        match self {
            Self::Mismatch => 10,
            Self::Failed => 11,
            Self::Declined => 12,
            Self::NameTaken => 13,
        }
    }

    fn from_code(code: u64) -> Option<Self> {
        [
            Self::Mismatch,
            Self::Failed,
            Self::Declined,
            Self::NameTaken,
        ]
        .into_iter()
        .find(|reason| u64::from(reason.code()) == code)
    }

    fn message(self) -> &'static str {
        match self {
            Self::Mismatch => {
                "the other machine uses a different command or --no-verify setting; run matching commands with a new code"
            }
            Self::Failed => WRONG_CODE,
            Self::Declined => {
                "the other machine did not confirm the confirmation numbers; create a new code"
            }
            Self::NameTaken => {
                "the other machine has no free name for this one; ask it to pair again with --name ALIAS"
            }
        }
    }

    fn into_error(self) -> anyhow::Error {
        match self {
            Self::Mismatch => anyhow::Error::new(Mismatch(self.message().into())),
            Self::Failed => anyhow::Error::new(WrongCode),
            Self::Declined => anyhow::Error::new(NumberRefused(self.message())),
            Self::NameTaken => anyhow::Error::new(NameDeclined {
                here: false,
                message: self.message(),
            }),
        }
    }
}

pub(super) struct Channel {
    conn: Connection,
    pub(super) send: SendStream,
    recv: RecvStream,
    transcript: Sha256,
}

/// Decodes one frame body. Do not echo untrusted bytes, tickets or keys in errors.
pub(super) fn parse_frame(bytes: &[u8]) -> Result<Frame> {
    serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("invalid pairing message"))
}

impl Channel {
    pub(super) fn new(conn: &Connection, send: SendStream, recv: RecvStream) -> Self {
        Self {
            conn: conn.clone(),
            send,
            recv,
            transcript: Sha256::new(),
        }
    }

    /// Explains a closed connection by the peer's abort reason, if it sent one.
    fn explain(&self, error: anyhow::Error) -> anyhow::Error {
        let Some(ConnectionError::ApplicationClosed(close)) = self.conn.close_reason() else {
            return error.context(Interrupted(CLOSED));
        };
        match Reason::from_code(close.error_code.into()) {
            Some(reason) => reason.into_error(),
            None => error.context(PeerClosed),
        }
    }

    /// Like [`Self::explain`], for a failed read or write. A peer that leaves
    /// may end its stream just before the connection: wait for the close that
    /// tells why.
    async fn closed(&self, error: impl Into<anyhow::Error>) -> anyhow::Error {
        let _ = timeout(CLOSE_GRACE, self.conn.closed()).await;
        self.explain(error.into())
    }

    /// Resolves once the connection ended, whoever ended it.
    pub(super) fn ended(&self) -> impl Future<Output = ()> + Send + 'static {
        let conn = self.conn.clone();
        async move {
            conn.closed().await;
        }
    }

    /// Fails with the peer's reason when it already closed the connection.
    pub(super) fn check_open(&self) -> Result<()> {
        if self.conn.close_reason().is_some() {
            return Err(self.explain(anyhow::anyhow!("the other machine ended the pairing")));
        }
        Ok(())
    }

    fn record(&mut self, bytes: &[u8]) {
        self.transcript.update((bytes.len() as u32).to_be_bytes());
        self.transcript.update(bytes);
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        self.transcript.clone().finalize().into()
    }

    pub(super) async fn write(&mut self, frame: &Frame) -> Result<()> {
        let bytes = serde_json::to_vec(frame)?;
        ensure!(bytes.len() <= FRAME_LIMIT, "pairing message exceeds limit");
        self.record(&bytes);
        // The other machine may have aborted while this one was busy.
        if let Err(error) = self.send.write_u16(bytes.len() as u16).await {
            return Err(self.closed(error).await);
        }
        if let Err(error) = self.send.write_all(&bytes).await {
            return Err(self.closed(error).await);
        }
        Ok(())
    }

    pub(super) async fn read(&mut self) -> Result<Frame> {
        let size = match self.recv.read_u16().await {
            Ok(size) => usize::from(size),
            Err(error) => return Err(self.closed(error).await),
        };
        ensure!(size <= FRAME_LIMIT, "pairing message exceeds limit");
        let mut bytes = vec![0; size];
        if let Err(error) = self.recv.read_exact(&mut bytes).await {
            return Err(self.closed(error).await);
        }
        let frame = parse_frame(&bytes)?;
        self.record(&bytes);
        if let Frame::Abort { reason } = frame {
            return Err(reason.into_error());
        }
        Ok(frame)
    }

    pub(super) async fn abort(&mut self, reason: Reason) {
        let _ = timeout(
            Duration::from_millis(500),
            self.write(&Frame::Abort { reason }),
        )
        .await;
        self.conn.close(reason.code().into(), b"pairing aborted");
    }
}

pub(super) const WRONG_CODE: &str =
    "pairing failed: wrong code, or someone else tried to use it; create a new code";

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0101010101010101010101010101010101010101010101010101010101010101";

    #[test]
    fn payload_frames_stay_closed_and_match_one_form() {
        let ticket = serde_json::to_string(&Frame::Payload(Body::Ticket {
            ticket: "blob".into(),
        }))
        .unwrap();
        assert_eq!(ticket, r#"{"type":"payload","ticket":"blob"}"#);
        let endpoint = format!(r#"{{"type":"payload","endpoint":"{ID}"}}"#);
        let written = serde_json::to_string(&Frame::Payload(Body::Endpoint {
            endpoint: ID.into(),
        }))
        .unwrap();
        assert_eq!(written, endpoint);
        // Each form round-trips to its own variant.
        assert!(matches!(
            serde_json::from_str::<Frame>(&ticket).unwrap(),
            Frame::Payload(Body::Ticket { ticket }) if ticket == "blob"
        ));
        assert!(matches!(
            serde_json::from_str::<Frame>(&endpoint).unwrap(),
            Frame::Payload(Body::Endpoint { endpoint }) if endpoint == ID
        ));
        // `Ready {}` keeps its wire form and rejects unknown fields.
        assert_eq!(
            serde_json::to_string(&Frame::Ready {}).unwrap(),
            r#"{"type":"ready"}"#
        );
        assert!(matches!(
            serde_json::from_str::<Frame>(r#"{"type":"ready"}"#).unwrap(),
            Frame::Ready {}
        ));
        assert!(serde_json::from_str::<Frame>(r#"{"type":"ready","x":1}"#).is_err());
        let record = r#"{"machine":"a","salt":"b","name":"c","signature":"d"}"#;
        let peer = format!(r#"{{"type":"payload","peer":{record}}}"#);
        assert!(matches!(
            serde_json::from_str::<Frame>(&peer).unwrap(),
            Frame::Payload(Body::Peer { .. })
        ));
        let extra = r#"{"type":"payload","peer":{"machine":"a","salt":"b","name":"c","signature":"d","x":1}}"#;
        // Refused: a record with an unknown field, an empty payload, the old
        // `ticket: null`, unknown fields beside any form, and any two forms.
        for refused in [
            extra.to_owned(),
            r#"{"type":"payload"}"#.to_owned(),
            r#"{"type":"payload","ticket":null}"#.to_owned(),
            format!(r#"{{"type":"payload","endpoint":"{ID}","x":1}}"#),
            r#"{"type":"payload","ticket":"blob","x":1}"#.to_owned(),
            format!(r#"{{"type":"payload","peer":{record},"x":1}}"#),
            format!(r#"{{"type":"payload","ticket":"blob","endpoint":"{ID}"}}"#),
            format!(r#"{{"type":"payload","endpoint":"{ID}","peer":{record}}}"#),
            format!(r#"{{"type":"payload","ticket":"blob","peer":{record}}}"#),
            format!(r#"{{"type":"payload","ticket":"blob","endpoint":"{ID}","peer":{record}}}"#),
            r#"{"type":"payload","endpoint":null}"#.to_owned(),
        ] {
            assert!(
                serde_json::from_str::<Frame>(&refused).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn pairing_frame_parser_survives_mutated_and_random_input() {
        let endpoint = format!(r#"{{"type":"payload","endpoint":"{ID}"}}"#);
        let peer =
            r#"{"type":"payload","peer":{"machine":"a","salt":"b","name":"c","signature":"d"}}"#;
        crate::fuzz::check_decoder(
            &[
                r#"{"type":"hello","version":1,"purpose":"files","verify":true,"pake":"00"}"#,
                r#"{"type":"confirm","mac":"00"}"#,
                r#"{"type":"commit","commitment":"00"}"#,
                r#"{"type":"nonce","nonce":"00"}"#,
                r#"{"type":"reveal","nonce":"00"}"#,
                r#"{"type":"ready"}"#,
                r#"{"type":"payload","ticket":"blob"}"#,
                endpoint.as_str(),
                peer,
                r#"{"type":"done","mac":"00"}"#,
                r#"{"type":"abort","reason":"mismatch"}"#,
            ],
            &[
                ("hello", &["version", "purpose", "verify", "pake"]),
                ("confirm", &["mac"]),
                ("commit", &["commitment"]),
                ("nonce", &["nonce"]),
                ("reveal", &["nonce"]),
                ("ready", &[]),
                ("payload", &["ticket", "endpoint", "peer"]),
                ("done", &["mac"]),
                ("abort", &["reason"]),
            ],
            parse_frame,
        );
    }
}
