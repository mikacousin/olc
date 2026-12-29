//! Bit-for-bit wire-format contract tests between Python `src/dmx_engine/`
//! and Rust `crates/olc-dmx` against `doc/protocol/golden/dmx_wire.json`.

use olc_dmx::artnet::{ArtDmx, ArtPoll};
use olc_dmx::enttec::{decode_frame, encode_dmx_frame};
use olc_dmx::sacn::{SacnDataPacket, SacnDiscoveryPacket, SacnSyncPacket};
use serde_json::Value;

const GOLDEN_WIRE: &str = include_str!("../../../doc/protocol/golden/dmx_wire.json");

fn decode_hex(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0, "hex string must have even length");
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("valid hex byte"))
        .collect()
}

fn golden_bytes(key: &str) -> Vec<u8> {
    let root: Value = serde_json::from_str(GOLDEN_WIRE).expect("valid dmx_wire.json");
    let hex = root[key].as_str().expect("missing golden hex key");
    decode_hex(hex)
}

#[test]
fn sacn_packets_match_python_wire_bytes_exactly() {
    let mut dmx = vec![0u8; 512];
    dmx[0] = 255;
    dmx[1] = 128;
    dmx[2] = 64;
    dmx[511] = 42;

    let data_pkt = SacnDataPacket {
        cid: [0xAB; 16],
        source_name: "OLC Wire Test".to_string(),
        universe: 3,
        priority: 150,
        sequence: 77,
        data: dmx,
        stream_terminated: true,
        preview_data: true,
        sync_address: 6000,
    };
    let expected_data = golden_bytes("sacn_data_hex");
    assert_eq!(data_pkt.encode(), expected_data);
    assert_eq!(SacnDataPacket::decode(&expected_data), Ok(data_pkt));

    let sync_pkt = SacnSyncPacket {
        cid: [0x11; 16],
        sequence: 12,
        sync_address: 4000,
    };
    let expected_sync = golden_bytes("sacn_sync_hex");
    assert_eq!(sync_pkt.encode(), expected_sync);
    assert_eq!(SacnSyncPacket::decode(&expected_sync), Ok(sync_pkt));

    let disc_pkt = SacnDiscoveryPacket {
        cid: [0x22; 16],
        source_name: "OLC".to_string(),
        page: 0,
        last_page: 1,
        universes: vec![5, 1, 3],
    };
    let expected_disc = golden_bytes("sacn_discovery_hex");
    assert_eq!(disc_pkt.encode(), expected_disc);
    let decoded_disc = SacnDiscoveryPacket::decode(&expected_disc).expect("decode discovery");
    assert_eq!(decoded_disc.universes, vec![1, 3, 5]);
}

#[test]
fn artnet_packets_match_python_wire_bytes_exactly() {
    let mut dmx = vec![0u8; 512];
    dmx[0] = 255;
    dmx[1] = 128;
    dmx[511] = 99;

    let art_dmx = ArtDmx {
        sequence: 1,
        physical: 0,
        universe: (2 << 8) | 0x15,
        data: dmx,
    };
    let expected_dmx = golden_bytes("artnet_dmx_hex");
    assert_eq!(art_dmx.encode(), expected_dmx);
    assert_eq!(ArtDmx::decode(&expected_dmx), Ok(art_dmx));

    let poll = ArtPoll::default();
    let expected_poll = golden_bytes("artnet_poll_hex");
    assert_eq!(poll.encode(), expected_poll);
    assert_eq!(ArtPoll::decode(&expected_poll), Ok(poll));
}

#[test]
fn enttec_frames_match_python_wire_bytes_exactly() {
    let expected_p1 = golden_bytes("enttec_port1_hex");
    assert_eq!(encode_dmx_frame(1, &[255, 128, 64]), expected_p1);
    assert_eq!(decode_frame(&expected_p1), Ok((6, vec![0, 255, 128, 64])));

    let expected_p2 = golden_bytes("enttec_port2_hex");
    assert_eq!(encode_dmx_frame(2, &[10, 20, 30]), expected_p2);
    assert_eq!(decode_frame(&expected_p2), Ok((169, vec![0, 10, 20, 30])));
}
