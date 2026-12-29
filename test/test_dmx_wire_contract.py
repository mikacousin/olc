"""Cross-language DMX wire-format contract tests against doc/protocol/golden/."""

import json
import struct
from pathlib import Path

from olc.dmx_engine.artnet.protocol import ArtDmx, ArtPoll
from olc.dmx_engine.sacn.protocol import (
    SacnDiscoveryPacket,
    SacnPacket,
    SacnSyncPacket,
)

GOLDEN_PATH = (
    Path(__file__).resolve().parents[1]
    / "doc"
    / "protocol"
    / "golden"
    / "dmx_wire.json"
)


def _load_golden() -> dict[str, bytes]:
    raw = json.loads(GOLDEN_PATH.read_text(encoding="utf-8"))
    return {k: bytes.fromhex(v) for k, v in raw.items()}


def test_sacn_wire_contract_matches_golden() -> None:
    """Verify Python sACN encoders/decoders match golden bytes."""
    golden = _load_golden()

    dmx = [0] * 512
    dmx[0] = 255
    dmx[1] = 128
    dmx[2] = 64
    dmx[511] = 42

    pkt = SacnPacket(
        cid=bytes([0xAB] * 16),
        source_name="OLC Wire Test",
        universe=3,
        priority=150,
        sequence=77,
        data=dmx,
        stream_terminated=True,
        preview_data=True,
        sync_address=6000,
    )
    assert pkt.encode() == golden["sacn_data_hex"]

    decoded = SacnPacket()
    decoded.decode(golden["sacn_data_hex"])
    assert decoded.universe == 3
    assert decoded.priority == 150
    assert decoded.data[511] == 42

    sync = SacnSyncPacket(cid=bytes([0x11] * 16), sequence=12, sync_address=4000)
    assert sync.encode() == golden["sacn_sync_hex"]

    disc = SacnDiscoveryPacket(
        cid=bytes([0x22] * 16),
        source_name="OLC",
        universes=[5, 1, 3],
        page=0,
        last_page=1,
    )
    assert disc.encode() == golden["sacn_discovery_hex"]


def test_artnet_and_enttec_wire_contract_match_golden() -> None:
    """Verify Python Art-Net and Enttec framing match golden bytes."""
    golden = _load_golden()

    dmx = bytearray(512)
    dmx[0] = 255
    dmx[1] = 128
    dmx[511] = 99
    art_dmx = ArtDmx()
    assert art_dmx.encode((2 << 8) | 0x15, bytes(dmx)) == golden["artnet_dmx_hex"]

    decoded = ArtDmx()
    decoded.decode(golden["artnet_dmx_hex"])
    assert decoded.universe == ((2 << 8) | 0x15)
    assert decoded.data[511] == 99

    assert ArtPoll().encode() == golden["artnet_poll_hex"]

    def enttec_frame(label: int, data: bytes) -> bytes:
        payload = b"\x00" + data
        return (
            b"\x7e"
            + bytes([label])
            + struct.pack("<H", len(payload))
            + payload
            + b"\xe7"
        )

    assert enttec_frame(6, bytes([255, 128, 64])) == golden["enttec_port1_hex"]
    assert enttec_frame(169, bytes([10, 20, 30])) == golden["enttec_port2_hex"]
