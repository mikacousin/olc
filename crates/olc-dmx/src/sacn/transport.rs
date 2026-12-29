//! Cross-platform Tokio UDP sender and receiver for ANSI E1.31 (sACN).

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};

use tokio::net::UdpSocket;

use crate::sacn::protocol::{
    DISCOVERY_UNIVERSE, SACN_PORT, SacnDataPacket, SacnDiscoveryPacket, SacnSyncPacket,
    multicast_ipv4,
};
use crate::transport_error::{TransportError, bind_udp_reusable};
use crate::universe::DmxFrame;

/// Asynchronous sACN (E1.31) UDP sender tracking per-universe sequence numbers.
pub struct SacnSender {
    socket: UdpSocket,
    cid: [u8; 16],
    source_name: String,
    sequences: HashMap<u16, u8>,
}

impl SacnSender {
    /// Bind an sACN sender socket on `bind_addr` (e.g. `0.0.0.0:0`).
    pub async fn bind(
        bind_addr: SocketAddr,
        source_name: impl Into<String>,
    ) -> Result<Self, TransportError> {
        let socket = bind_udp_reusable(bind_addr, false)?;
        Ok(Self {
            socket,
            cid: *uuid::Uuid::new_v4().as_bytes(),
            source_name: source_name.into(),
            sequences: HashMap::new(),
        })
    }

    /// Return the 16-byte Component Identifier (CID) of this sender.
    pub fn cid(&self) -> [u8; 16] {
        self.cid
    }

    /// Return the bound local socket address.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.socket.local_addr()?)
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(0);
        let seq = *entry;
        *entry = entry.wrapping_add(1);
        seq
    }

    /// Send a 512-channel DMX frame for `universe`.
    ///
    /// Defaults to E1.31 multicast (`239.255.hi.lo:5568`) when `target` is `None`.
    pub async fn send_dmx(
        &mut self,
        universe: u16,
        frame: &DmxFrame,
        priority: u8,
        sync_address: u16,
        target: Option<SocketAddr>,
    ) -> Result<(), TransportError> {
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
        let dst = target.unwrap_or_else(|| SocketAddr::from((multicast_ipv4(universe), SACN_PORT)));
        self.socket.send_to(&pkt.encode(), dst).await?;
        Ok(())
    }

    /// Send three E1.31 stream-termination packets for `universe` per ANSI E1.31 §6.2.6.
    pub async fn send_terminate(
        &mut self,
        universe: u16,
        priority: u8,
        target: Option<SocketAddr>,
    ) -> Result<(), TransportError> {
        let dst = target.unwrap_or_else(|| SocketAddr::from((multicast_ipv4(universe), SACN_PORT)));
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
            self.socket.send_to(&pkt.encode(), dst).await?;
        }
        Ok(())
    }

    /// Send an E1.31 Synchronization packet for `sync_address`.
    pub async fn send_sync(
        &mut self,
        sync_address: u16,
        target: Option<SocketAddr>,
    ) -> Result<(), TransportError> {
        let sequence = self.next_sequence(sync_address);
        let pkt = SacnSyncPacket {
            cid: self.cid,
            sequence,
            sync_address,
        };
        let dst =
            target.unwrap_or_else(|| SocketAddr::from((multicast_ipv4(sync_address), SACN_PORT)));
        self.socket.send_to(&pkt.encode(), dst).await?;
        Ok(())
    }

    /// Send an E1.31 Universe Discovery packet listing `universes`.
    pub async fn send_discovery(
        &self,
        universes: &[u16],
        target: Option<SocketAddr>,
    ) -> Result<(), TransportError> {
        let pkt = SacnDiscoveryPacket {
            cid: self.cid,
            source_name: self.source_name.clone(),
            page: 0,
            last_page: 0,
            universes: universes.to_vec(),
        };
        let dst = target
            .unwrap_or_else(|| SocketAddr::from((multicast_ipv4(DISCOVERY_UNIVERSE), SACN_PORT)));
        self.socket.send_to(&pkt.encode(), dst).await?;
        Ok(())
    }
}

/// Asynchronous sACN (E1.31) UDP receiver with multicast group management.
pub struct SacnReceiver {
    socket: UdpSocket,
    buf: Vec<u8>,
}

impl SacnReceiver {
    /// Bind an sACN receiver socket on `bind_addr` (e.g. `0.0.0.0:5568` or `127.0.0.1:0`).
    pub async fn bind(bind_addr: SocketAddr) -> Result<Self, TransportError> {
        let socket = bind_udp_reusable(bind_addr, false)?;
        Ok(Self {
            socket,
            buf: vec![0u8; 1500],
        })
    }

    /// Return the bound local socket address.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.socket.local_addr()?)
    }

    /// Join the E1.31 IPv4 multicast group for `universe` on `interface`.
    pub fn join_universe(&self, universe: u16, interface: Ipv4Addr) -> Result<(), TransportError> {
        self.socket
            .join_multicast_v4(multicast_ipv4(universe), interface)?;
        Ok(())
    }

    /// Leave the E1.31 IPv4 multicast group for `universe` on `interface`.
    pub fn leave_universe(&self, universe: u16, interface: Ipv4Addr) -> Result<(), TransportError> {
        self.socket
            .leave_multicast_v4(multicast_ipv4(universe), interface)?;
        Ok(())
    }

    /// Receive and decode the next incoming [`SacnDataPacket`].
    pub async fn recv_data(&mut self) -> Result<(SacnDataPacket, SocketAddr), TransportError> {
        let (len, src) = self.socket.recv_from(&mut self.buf).await?;
        let pkt = SacnDataPacket::decode(&self.buf[..len])?;
        Ok((pkt, src))
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::time::Duration;

    use super::*;
    use crate::universe::NUM_CHANNELS;

    #[tokio::test]
    async fn sacn_udp_loopback_roundtrip() {
        let loop_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut rx = SacnReceiver::bind(loop_addr).await.expect("bind sacn rx");
        let rx_addr = rx.local_addr().expect("rx addr");

        let mut tx = SacnSender::bind(loop_addr, "OLC Loopback Test")
            .await
            .expect("bind sacn tx");

        let mut frame = [0u8; NUM_CHANNELS];
        frame[0] = 255;
        frame[17] = 123;
        frame[511] = 42;

        tx.send_dmx(4, &frame, 140, 0, Some(rx_addr))
            .await
            .expect("send sacn dmx");

        let (pkt, _src) = tokio::time::timeout(Duration::from_secs(3), rx.recv_data())
            .await
            .expect("timeout waiting for sacn")
            .expect("decode sacn");
        assert_eq!(pkt.universe, 4);
        assert_eq!(pkt.priority, 140);
        assert_eq!(pkt.source_name, "OLC Loopback Test");
        assert_eq!(pkt.data.as_slice(), &frame[..]);
        assert!(!pkt.stream_terminated);

        tx.send_terminate(4, 140, Some(rx_addr))
            .await
            .expect("send terminate");
        let (term_pkt, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv_data())
            .await
            .expect("timeout waiting for sacn term")
            .expect("decode sacn term");
        assert!(term_pkt.stream_terminated);
    }
}
