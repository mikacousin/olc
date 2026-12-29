//! Synchronous UDP [`DmxOutput`] adapters for [`crate::DmxEngine`].

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};

use crate::artnet::ArtDmx;
use crate::engine::DmxOutput;
use crate::sacn::{SACN_PORT, SacnDataPacket, multicast_ipv4};
use crate::transport_error::{TransportError, bind_std_udp_reusable};
use crate::universe::DmxFrame;

/// Synchronous UDP sACN (E1.31) [`DmxOutput`] adapter for [`crate::DmxEngine`].
pub struct UdpSacnOutput {
    socket: UdpSocket,
    cid: [u8; 16],
    source_name: String,
    priority: u8,
    sync_address: u16,
    target_override: Option<SocketAddr>,
    sequences: HashMap<u16, u8>,
}

impl UdpSacnOutput {
    /// Bind a synchronous UDP sACN output socket on `bind_addr`.
    pub fn bind(
        bind_addr: SocketAddr,
        source_name: impl Into<String>,
        priority: u8,
        sync_address: u16,
        target_override: Option<SocketAddr>,
    ) -> Result<Self, TransportError> {
        let socket = bind_std_udp_reusable(bind_addr, false)?;
        Ok(Self {
            socket,
            cid: *uuid::Uuid::new_v4().as_bytes(),
            source_name: source_name.into(),
            priority,
            sync_address,
            target_override,
            sequences: HashMap::new(),
        })
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(0);
        let seq = *entry;
        *entry = entry.wrapping_add(1);
        seq
    }
}

impl DmxOutput for UdpSacnOutput {
    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        let sequence = self.next_sequence(universe);
        let pkt = SacnDataPacket {
            cid: self.cid,
            source_name: self.source_name.clone(),
            universe,
            priority: self.priority,
            sequence,
            data: frame.to_vec(),
            stream_terminated: false,
            preview_data: false,
            sync_address: self.sync_address,
        };
        let dst = self
            .target_override
            .unwrap_or_else(|| SocketAddr::from((multicast_ipv4(universe), SACN_PORT)));
        self.socket.send_to(&pkt.encode(), dst)?;
        Ok(())
    }
}

/// Synchronous UDP Art-Net 4 [`DmxOutput`] adapter for [`crate::DmxEngine`].
pub struct UdpArtNetOutput {
    socket: UdpSocket,
    target: SocketAddr,
    sequences: HashMap<u16, u8>,
}

impl UdpArtNetOutput {
    /// Bind a synchronous UDP Art-Net output socket with broadcast enabled.
    pub fn bind(bind_addr: SocketAddr, target: SocketAddr) -> Result<Self, TransportError> {
        let socket = bind_std_udp_reusable(bind_addr, true)?;
        Ok(Self {
            socket,
            target,
            sequences: HashMap::new(),
        })
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(1);
        let seq = *entry;
        *entry = if seq == 255 { 1 } else { seq + 1 };
        seq
    }
}

impl DmxOutput for UdpArtNetOutput {
    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        let pkt = ArtDmx {
            sequence: self.next_sequence(universe),
            physical: 0,
            universe,
            data: frame.to_vec(),
        };
        self.socket.send_to(&pkt.encode(), self.target)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    use super::*;
    use crate::artnet::{ArtNetPacket, ArtNetReceiver};
    use crate::config::{Protocol, UniverseConfig, UniverseMap};
    use crate::engine::DmxEngine;
    use crate::sacn::SacnReceiver;

    #[tokio::test]
    async fn engine_udp_sacn_and_artnet_outputs_roundtrip() {
        let loop_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut sacn_rx = SacnReceiver::bind(loop_addr).await.expect("bind sacn rx");
        let sacn_addr = sacn_rx.local_addr().expect("sacn addr");

        let mut art_rx = ArtNetReceiver::bind(loop_addr)
            .await
            .expect("bind artnet rx");
        let art_addr = art_rx.local_addr().expect("art addr");

        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::Sacn).expect("enable sacn");
        map.insert(u1);

        let engine = DmxEngine::new(map);
        engine.add_output(Box::new(
            UdpSacnOutput::bind(loop_addr, "OLC Engine Test", 120, 0, Some(sacn_addr))
                .expect("bind sacn out"),
        ));
        engine.add_output(Box::new(
            UdpArtNetOutput::bind(loop_addr, art_addr).expect("bind art out"),
        ));

        engine.set_channel(1, 0, 222);
        engine.flush_once();

        let (sacn_pkt, _) = tokio::time::timeout(Duration::from_secs(3), sacn_rx.recv_data())
            .await
            .expect("sacn timeout")
            .expect("sacn decode");
        assert_eq!(sacn_pkt.universe, 1);
        assert_eq!(sacn_pkt.data[0], 222);

        let (art_pkt, _) = tokio::time::timeout(Duration::from_secs(3), art_rx.recv_packet())
            .await
            .expect("artnet timeout")
            .expect("artnet decode");
        assert!(matches!(
            art_pkt,
            ArtNetPacket::Dmx(ref d) if d.universe == 1 && d.data[0] == 222
        ));
    }
}
