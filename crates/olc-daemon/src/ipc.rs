//! ZeroMQ PUB/REP wire types and encoders compatible with `viz-source`.

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use zeromq::ZmqMessage;

/// JSON command requests accepted over the ZeroMQ REP socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DaemonRequest {
    GetPatch,
    Status,
    Exec {
        line: String,
    },
    Go {
        sequence: Option<u32>,
    },
    Back {
        sequence: Option<u32>,
    },
    Pause {
        sequence: Option<u32>,
    },
    Goto {
        sequence: Option<u32>,
        cue: f64,
    },
    GrandMaster {
        level: f32,
    },
    Blackout {
        active: bool,
    },
    Undo,
    Redo,
    SelectChannels {
        channels: Vec<u32>,
    },
    MoveDevice {
        id: u32,
        position: [f32; 3],
        orientation: Option<[f32; 3]>,
    },
    SetFocusPoint {
        id: u32,
        target: [f32; 3],
    },
    AddFocusPoint {
        name: String,
        position: [f32; 3],
    },
    AddTruss {
        name: String,
        position: [f32; 3],
        orientation: [f32; 3],
    },
    Shutdown,
}

/// Parse an incoming REP frame (`"get_patch"` raw string or tagged JSON [`DaemonRequest`]).
pub fn parse_request(raw: &[u8]) -> Result<DaemonRequest, String> {
    let text = std::str::from_utf8(raw)
        .map_err(|err| format!("invalid UTF-8 request: {err}"))?
        .trim();
    if text == "get_patch" {
        return Ok(DaemonRequest::GetPatch);
    }
    serde_json::from_str(text).map_err(|err| format!("invalid JSON request: {err}"))
}

/// JSON response returned for control commands on the ZeroMQ REP socket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    pub status: String,
    pub changed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl DaemonResponse {
    /// Construct a successful response.
    pub fn ok(status: impl Into<String>, changed: bool, data: Option<serde_json::Value>) -> Self {
        Self {
            ok: true,
            status: status.into(),
            changed,
            data,
            error: None,
        }
    }

    /// Construct an error response.
    pub fn err(error: impl Into<String>) -> Self {
        let msg = error.into();
        Self {
            ok: false,
            status: msg.clone(),
            changed: false,
            data: None,
            error: Some(msg),
        }
    }
}

/// Metadata JSON frame published alongside each 512-byte DMX frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PubMeta<'a> {
    pub hz: f32,
    pub frames: u64,
    pub deleted: bool,
    pub active_universes: &'a [u16],
    pub patch_version: u64,
}

/// Encode a 3-frame ZeroMQ PUB message (`universe:<id>`, JSON `Meta`, 512 raw DMX bytes).
pub fn encode_pub_frame(
    universe: u16,
    frame: &[u8; 512],
    hz: f32,
    frames: u64,
    active_universes: &[u16],
    patch_version: u64,
) -> ZmqMessage {
    let topic = Bytes::from(format!("universe:{universe}").into_bytes());
    let meta = PubMeta {
        hz,
        frames,
        deleted: false,
        active_universes,
        patch_version,
    };
    let meta_bytes = Bytes::from(serde_json::to_vec(&meta).unwrap_or_default());
    let payload = Bytes::copy_from_slice(frame);

    let mut msg = ZmqMessage::from(topic);
    msg.push_back(meta_bytes);
    msg.push_back(payload);
    msg
}

/// Encode the 3-frame ZeroMQ PUB shutdown notification (`system`, `{"status":"shutdown"}`, empty).
pub fn encode_shutdown_frame() -> ZmqMessage {
    let mut msg = ZmqMessage::from(Bytes::from_static(b"system"));
    msg.push_back(Bytes::from_static(br#"{"status":"shutdown"}"#));
    msg.push_back(Bytes::new());
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_raw_get_patch_and_json_commands() {
        assert_eq!(parse_request(b"get_patch"), Ok(DaemonRequest::GetPatch));
        assert_eq!(
            parse_request(br#"{"cmd":"exec","line":"1 AT 50"}"#),
            Ok(DaemonRequest::Exec {
                line: "1 AT 50".into()
            })
        );
        assert!(parse_request(b"not-json").is_err());
    }

    #[test]
    fn encodes_three_frame_pub_and_shutdown_messages() {
        let frame = [0xAAu8; 512];
        let msg = encode_pub_frame(1, &frame, 44.0, 10, &[1], 3);
        assert_eq!(msg.len(), 3);
        assert_eq!(
            msg.get(0).map(|b| b.as_ref()),
            Some(b"universe:1".as_slice())
        );
        assert_eq!(msg.get(2).map(|b| b.len()), Some(512));

        let shutdown = encode_shutdown_frame();
        assert_eq!(shutdown.len(), 3);
        assert_eq!(
            shutdown.get(0).map(|b| b.as_ref()),
            Some(b"system".as_slice())
        );
    }
}
