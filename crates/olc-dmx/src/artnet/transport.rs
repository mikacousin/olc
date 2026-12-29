//! Cross-platform Tokio UDP sender and receiver for Art-Net 4.

use std::collections::HashMap;
use std::net::SocketAddr;

use tokio::net::UdpSocket;

use crate::artnet::protocol::{
    ArtDmx, ArtNetDecodeError, ArtPoll, ArtPollReply, ArtSync, OpCode, peek_opcode,
};
use crate::transport_error::{TransportError, bind_udp_reusable};
use crate::universe::DmxFrame;

/// Decoded Art-Net 4 packet variants handled by [`ArtNetReceiver`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtNetPacket {
    Dmx(ArtDmx),
    Poll(ArtPoll),
    PollReply(ArtPollReply),
    Sync(ArtSync),
}

/// Asynchronous Art-Net 4 UDP sender with per-universe `1..=255` sequence tracking.
pub struct ArtNetSender {
    socket: UdpSocket,
    sequences: HashMap<u16, u8>,
}

impl ArtNetSender {
    /// Bind an Art-Net sender socket on `bind_addr` with broadcast enabled.
    pub async fn bind(bind_addr: SocketAddr) -> Result<Self, TransportError> {
        let socket = bind_udp_reusable(bind_addr, true)?;
        Ok(Self {
            socket,
            sequences: HashMap::new(),
        })
    }

    /// Return the bound local socket address.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.socket.local_addr()?)
    }

    fn next_sequence(&mut self, universe: u16) -> u8 {
        let entry = self.sequences.entry(universe).or_insert(1);
        let seq = *entry;
        *entry = if seq == 255 { 1 } else { seq + 1 };
        seq
    }

    /// Send an `ArtDmx` frame for `universe` to `target`.
    pub async fn send_dmx(
        &mut self,
        universe: u16,
        frame: &DmxFrame,
        target: SocketAddr,
    ) -> Result<(), TransportError> {
        let pkt = ArtDmx {
            sequence: self.next_sequence(universe),
            physical: 0,
            universe,
            data: frame.to_vec(),
        };
        self.socket.send_to(&pkt.encode(), target).await?;
        Ok(())
    }

    /// Send an `ArtSync` frame synchronization packet to `target`.
    pub async fn send_sync(&self, target: SocketAddr) -> Result<(), TransportError> {
        let raw = ArtSync.encode();
        self.socket.send_to(&raw, target).await?;
        Ok(())
    }

    /// Send an `ArtPoll` discovery request to `target`.
    pub async fn send_poll(
        &self,
        poll: &ArtPoll,
        target: SocketAddr,
    ) -> Result<(), TransportError> {
        self.socket.send_to(&poll.encode(), target).await?;
        Ok(())
    }

    /// Send an `ArtPollReply` announcement to `target`.
    pub async fn send_poll_reply(
        &self,
        reply: &ArtPollReply,
        target: SocketAddr,
    ) -> Result<(), TransportError> {
        self.socket.send_to(&reply.encode(), target).await?;
        Ok(())
    }
}

/// Asynchronous Art-Net 4 UDP receiver.
pub struct ArtNetReceiver {
    socket: UdpSocket,
    buf: Vec<u8>,
}

impl ArtNetReceiver {
    /// Bind an Art-Net receiver socket on `bind_addr` (e.g. `0.0.0.0:6454` or `127.0.0.1:0`).
    pub async fn bind(bind_addr: SocketAddr) -> Result<Self, TransportError> {
        let socket = bind_udp_reusable(bind_addr, true)?;
        Ok(Self {
            socket,
            buf: vec![0u8; 1500],
        })
    }

    /// Return the bound local socket address.
    pub fn local_addr(&self) -> Result<SocketAddr, TransportError> {
        Ok(self.socket.local_addr()?)
    }

    /// Receive and decode the next incoming Art-Net packet.
    pub async fn recv_packet(&mut self) -> Result<(ArtNetPacket, SocketAddr), TransportError> {
        let (len, src) = self.socket.recv_from(&mut self.buf).await?;
        let data = &self.buf[..len];
        let pkt = match peek_opcode(data)? {
            OpCode::OpDmx => ArtNetPacket::Dmx(ArtDmx::decode(data)?),
            OpCode::OpPoll => ArtNetPacket::Poll(ArtPoll::decode(data)?),
            OpCode::OpPollReply => ArtNetPacket::PollReply(ArtPollReply::decode(data)?),
            OpCode::OpSync => ArtNetPacket::Sync(ArtSync::decode(data)?),
            other => {
                return Err(ArtNetDecodeError::UnexpectedOpCode {
                    expected: OpCode::OpDmx.to_u16(),
                    actual: other.to_u16(),
                }
                .into());
            }
        };
        Ok((pkt, src))
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    use super::*;
    use crate::universe::NUM_CHANNELS;

    #[tokio::test]
    async fn artnet_udp_loopback_roundtrip() {
        let loop_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let mut rx = ArtNetReceiver::bind(loop_addr)
            .await
            .expect("bind artnet rx");
        let rx_addr = rx.local_addr().expect("rx addr");

        let mut tx = ArtNetSender::bind(loop_addr).await.expect("bind artnet tx");

        let mut frame = [0u8; NUM_CHANNELS];
        frame[0] = 200;
        frame[511] = 99;
        tx.send_dmx(2, &frame, rx_addr).await.expect("send artdmx");

        let (pkt, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv_packet())
            .await
            .expect("timeout artdmx")
            .expect("decode artdmx");
        assert!(matches!(
            pkt,
            ArtNetPacket::Dmx(ref d) if d.universe == 2 && d.sequence == 1 && d.data == frame
        ));

        tx.send_poll(&ArtPoll::default(), rx_addr)
            .await
            .expect("send artpoll");
        let (pkt_poll, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv_packet())
            .await
            .expect("timeout artpoll")
            .expect("decode artpoll");
        assert!(matches!(pkt_poll, ArtNetPacket::Poll(_)));

        tx.send_sync(rx_addr).await.expect("send artsync");
        let (pkt_sync, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv_packet())
            .await
            .expect("timeout artsync")
            .expect("decode artsync");
        assert_eq!(pkt_sync, ArtNetPacket::Sync(ArtSync));

        let reply = ArtPollReply {
            ip: Ipv4Addr::LOCALHOST,
            num_ports: 1,
            ..Default::default()
        };
        tx.send_poll_reply(&reply, rx_addr)
            .await
            .expect("send artpollreply");
        let (pkt_reply, _) = tokio::time::timeout(Duration::from_secs(3), rx.recv_packet())
            .await
            .expect("timeout artpollreply")
            .expect("decode artpollreply");
        assert_eq!(pkt_reply, ArtNetPacket::PollReply(reply));
    }
}
