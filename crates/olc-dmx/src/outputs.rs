//! Synchronous UDP [`DmxOutput`] adapters for [`crate::DmxEngine`].

use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, SocketAddr, UdpSocket};

use crate::artnet::ArtDmx;
use crate::config::{ArtNetSettings, Protocol, SacnSettings, UniverseMap};
use crate::engine::DmxOutput;
use crate::sacn::{SACN_PORT, SacnDataPacket, multicast_ipv4};
use crate::transport_error::{TransportError, bind_std_udp_multicast_if, bind_std_udp_reusable};
use crate::universe::DmxFrame;

/// Synchronous UDP sACN (E1.31) [`DmxOutput`] adapter for [`crate::DmxEngine`].
pub struct UdpSacnOutput {
    sockets: Vec<UdpSocket>,
    cid: [u8; 16],
    source_name: String,
    priority: u8,
    sync_address: u16,
    target_override: Option<SocketAddr>,
    sequences: HashMap<u16, u8>,
    settings: HashMap<u16, SacnSettings>,
    active_universes: BTreeSet<u16>,
}

impl UdpSacnOutput {
    /// Bind synchronous UDP sACN output sockets on `bind_addr` (multi-NIC multicast when possible).
    pub fn bind(
        bind_addr: SocketAddr,
        source_name: impl Into<String>,
        priority: u8,
        sync_address: u16,
        target_override: Option<SocketAddr>,
    ) -> Result<Self, TransportError> {
        let mut sockets = Vec::new();
        if target_override.is_none()
            && let Ok(ifaces) = if_addrs::get_if_addrs()
        {
            let mut seen_ips = BTreeSet::new();
            for iface in ifaces {
                if iface.is_loopback() {
                    continue;
                }
                if let IpAddr::V4(ipv4) = iface.ip()
                    && seen_ips.insert(ipv4)
                    && let Ok(sock) = bind_std_udp_multicast_if(bind_addr, ipv4)
                {
                    sockets.push(sock);
                }
            }
        }
        if sockets.is_empty() {
            let sock = bind_std_udp_reusable(bind_addr, false)?;
            let _ = sock.set_multicast_ttl_v4(20);
            let _ = sock.set_multicast_loop_v4(true);
            sockets.push(sock);
        }

        Ok(Self {
            sockets,
            cid: *uuid::Uuid::new_v4().as_bytes(),
            source_name: source_name.into(),
            priority,
            sync_address,
            target_override,
            sequences: HashMap::new(),
            settings: HashMap::new(),
            active_universes: BTreeSet::new(),
        })
    }

    /// Populate per-universe sACN priority and sync settings from `map`.
    pub fn apply_universe_map(&mut self, map: &UniverseMap) {
        self.settings.clear();
        for (&uid, cfg) in map.iter() {
            self.settings.insert(uid, cfg.sacn.clone());
        }
    }

    /// Set sACN priority and sync settings for a single `universe`.
    pub fn set_universe_settings(&mut self, universe: u16, settings: SacnSettings) {
        self.settings.insert(universe, settings);
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(0);
        let seq = *entry;
        *entry = entry.wrapping_add(1);
        seq
    }

    /// Send three E1.31 stream-termination packets for every active universe (ANSI E1.31 §6.2.6).
    pub fn send_terminate_all(&mut self) {
        let universes: Vec<u16> = self.active_universes.iter().copied().collect();
        self.active_universes.clear();
        for universe in universes {
            let (priority, _) = self
                .settings
                .get(&universe)
                .map_or((self.priority, self.sync_address), |s| {
                    (s.priority, s.sync_address)
                });
            let dst = self
                .target_override
                .unwrap_or_else(|| SocketAddr::from((multicast_ipv4(universe), SACN_PORT)));
            for _ in 0..3 {
                let sequence = self.next_sequence(universe);
                let pkt = SacnDataPacket {
                    cid: self.cid,
                    source_name: self.source_name.clone(),
                    universe,
                    priority,
                    sequence,
                    data: vec![0; 512],
                    stream_terminated: true,
                    preview_data: false,
                    sync_address: 0,
                };
                let raw = pkt.encode();
                for sock in &self.sockets {
                    let _ = sock.send_to(&raw, dst);
                }
            }
        }
    }
}

impl Drop for UdpSacnOutput {
    fn drop(&mut self) {
        self.send_terminate_all();
    }
}

impl DmxOutput for UdpSacnOutput {
    fn protocol(&self) -> Option<Protocol> {
        Some(Protocol::Sacn)
    }

    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        let (priority, sync_address) = self
            .settings
            .get(&universe)
            .map_or((self.priority, self.sync_address), |s| {
                (s.priority, s.sync_address)
            });
        self.active_universes.insert(universe);
        let sequence = self.next_sequence(universe);
        let pkt = SacnDataPacket {
            cid: self.cid,
            source_name: self.source_name.clone(),
            universe,
            priority,
            sequence,
            data: frame.to_vec(),
            stream_terminated: false,
            preview_data: false,
            sync_address,
        };
        let raw = pkt.encode();
        let dst = self
            .target_override
            .unwrap_or_else(|| SocketAddr::from((multicast_ipv4(universe), SACN_PORT)));
        let mut last_err = None;
        let mut any_ok = false;
        for sock in &self.sockets {
            match sock.send_to(&raw, dst) {
                Ok(_) => any_ok = true,
                Err(err) => last_err = Some(err),
            }
        }
        if !any_ok && let Some(err) = last_err {
            return Err(err.into());
        }
        Ok(())
    }
}

/// Synchronous UDP Art-Net 4 [`DmxOutput`] adapter for [`crate::DmxEngine`].
pub struct UdpArtNetOutput {
    socket: UdpSocket,
    target: SocketAddr,
    sequences: HashMap<u16, u8>,
    settings: HashMap<u16, ArtNetSettings>,
}

impl UdpArtNetOutput {
    /// Bind a synchronous UDP Art-Net output socket with broadcast enabled.
    pub fn bind(bind_addr: SocketAddr, target: SocketAddr) -> Result<Self, TransportError> {
        let socket = bind_std_udp_reusable(bind_addr, true)?;
        Ok(Self {
            socket,
            target,
            sequences: HashMap::new(),
            settings: HashMap::new(),
        })
    }

    /// Populate per-universe Art-Net Net/Sub settings from `map`.
    pub fn apply_universe_map(&mut self, map: &UniverseMap) {
        self.settings.clear();
        for (&uid, cfg) in map.iter() {
            self.settings.insert(uid, cfg.artnet.clone());
        }
    }

    /// Set Art-Net Net/Sub settings for a single `universe`.
    pub fn set_universe_settings(&mut self, universe: u16, settings: ArtNetSettings) {
        self.settings.insert(universe, settings);
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(1);
        let seq = *entry;
        *entry = if seq == 255 { 1 } else { seq + 1 };
        seq
    }
}

impl DmxOutput for UdpArtNetOutput {
    fn protocol(&self) -> Option<Protocol> {
        Some(Protocol::ArtNet)
    }

    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        let wire_universe = self
            .settings
            .get(&universe)
            .map_or(universe, |s| s.artnet_universe(universe));
        let pkt = ArtDmx {
            sequence: self.next_sequence(universe),
            physical: 0,
            universe: wire_universe,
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
        u1.enable(Protocol::ArtNet).expect("enable artnet");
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
            .expect("timeout")
            .expect("decode");
        assert!(matches!(
            art_pkt,
            ArtNetPacket::Dmx(ref d) if d.universe == 1 && d.data[0] == 222
        ));
    }

    #[tokio::test]
    async fn per_universe_artnet_net_sub_and_sacn_priority_terminate_roundtrip() {
        let loop_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut sacn_rx = SacnReceiver::bind(loop_addr).await.expect("bind sacn rx");
        let sacn_addr = sacn_rx.local_addr().expect("sacn addr");

        let mut art_rx = ArtNetReceiver::bind(loop_addr)
            .await
            .expect("bind artnet rx");
        let art_addr = art_rx.local_addr().expect("art addr");

        let mut map = UniverseMap::new();
        let mut u2 = UniverseConfig::new(2);
        u2.enable(Protocol::Sacn).expect("enable sacn");
        u2.enable(Protocol::ArtNet).expect("enable artnet");
        u2.sacn.priority = 175;
        u2.sacn.sync_address = 12;
        u2.artnet.net = 1;
        u2.artnet.sub = 3;
        map.insert(u2);

        let mut sacn_out = UdpSacnOutput::bind(loop_addr, "OLC Per-Uni", 100, 0, Some(sacn_addr))
            .expect("bind sacn out");
        sacn_out.apply_universe_map(&map);

        let mut art_out = UdpArtNetOutput::bind(loop_addr, art_addr).expect("bind art out");
        art_out.apply_universe_map(&map);

        let mut frame = [0u8; 512];
        frame[0] = 180;
        sacn_out.send_frame(2, &frame).expect("send sacn");
        art_out.send_frame(2, &frame).expect("send artnet");

        let (sacn_pkt, _) = tokio::time::timeout(Duration::from_secs(3), sacn_rx.recv_data())
            .await
            .expect("sacn timeout")
            .expect("sacn decode");
        assert_eq!(sacn_pkt.universe, 2);
        assert_eq!(sacn_pkt.priority, 175);
        assert_eq!(sacn_pkt.sync_address, 12);
        assert!(!sacn_pkt.stream_terminated);

        let (art_pkt, _) = tokio::time::timeout(Duration::from_secs(3), art_rx.recv_packet())
            .await
            .expect("artnet timeout")
            .expect("artnet decode");
        let expected_wire = (1 << 8) | (3 << 4) | 2;
        assert!(matches!(
            art_pkt,
            ArtNetPacket::Dmx(ref d) if d.universe == expected_wire && d.data[0] == 180
        ));

        drop(sacn_out);
        let (term_pkt, _) = tokio::time::timeout(Duration::from_secs(3), sacn_rx.recv_data())
            .await
            .expect("sacn term timeout")
            .expect("sacn term decode");
        assert!(term_pkt.stream_terminated);
        assert_eq!(term_pkt.priority, 175);
    }
}
