//! Non-blocking UDP transport and subscriber registry for OSC 1.0.

use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};

use thiserror::Error;

use crate::osc::codec::{OscCodecError, OscPacket, decode_packet, encode_packet};

const MAX_OSC_UDP_BYTES: usize = 65507;

/// Errors returned by OSC UDP transport operations.
#[derive(Debug, Error)]
pub enum OscTransportError {
    #[error("OSC I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("OSC codec error: {0}")]
    Codec(#[from] OscCodecError),
}

/// Tracks subscribed OSC peer addresses for feedback broadcasts.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OscSubscriptionManager {
    peers: BTreeSet<SocketAddr>,
}

impl OscSubscriptionManager {
    /// Create an empty subscriber registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add `addr` to the subscriber set, returning `true` if newly inserted.
    pub fn subscribe(&mut self, addr: SocketAddr) -> bool {
        self.peers.insert(addr)
    }

    /// Remove `addr` from the subscriber set, returning `true` if present.
    pub fn unsubscribe(&mut self, addr: SocketAddr) -> bool {
        self.peers.remove(&addr)
    }

    /// Return `true` if `addr` is currently subscribed.
    pub fn contains(&self, addr: SocketAddr) -> bool {
        self.peers.contains(&addr)
    }

    /// Number of subscribed peers.
    pub fn len(&self) -> usize {
        self.peers.len()
    }

    /// Return `true` if no peers are subscribed.
    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    /// Iterate over all subscribed peer addresses.
    pub fn iter(&self) -> impl Iterator<Item = &SocketAddr> {
        self.peers.iter()
    }
}

/// Non-blocking UDP endpoint for sending and receiving [`OscPacket`]s.
pub struct OscUdpEndpoint {
    socket: UdpSocket,
}

impl OscUdpEndpoint {
    /// Bind a non-blocking UDP socket to `addr`.
    pub fn bind(addr: SocketAddr) -> std::io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self { socket })
    }

    /// Return the local socket address bound to this endpoint.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    /// Encode and send `packet` to `target`.
    pub fn send_to(
        &self,
        packet: &OscPacket,
        target: SocketAddr,
    ) -> Result<usize, OscTransportError> {
        let bytes = encode_packet(packet)?;
        Ok(self.socket.send_to(&bytes, target)?)
    }

    /// Broadcast `packet` to every peer in `subs`, returning total bytes sent.
    pub fn broadcast(
        &self,
        packet: &OscPacket,
        subs: &OscSubscriptionManager,
    ) -> Result<usize, OscTransportError> {
        let bytes = encode_packet(packet)?;
        let mut total = 0usize;
        for &peer in subs.iter() {
            total += self.socket.send_to(&bytes, peer)?;
        }
        Ok(total)
    }

    /// Poll for a single incoming OSC packet without blocking.
    pub fn try_recv(&self) -> Result<Option<(OscPacket, SocketAddr)>, OscTransportError> {
        let mut buf = [0u8; MAX_OSC_UDP_BYTES];
        match self.socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                let pkt = decode_packet(&buf[..len])?;
                Ok(Some((pkt, src)))
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(err) => Err(OscTransportError::Io(err)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::{Duration, Instant};

    use crate::osc::codec::{OscArg, OscMessage};

    use super::*;

    #[test]
    fn loopback_udp_sends_and_receives_osc_packet() {
        let localhost = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
        let rx = OscUdpEndpoint::bind(localhost).expect("bind rx");
        let tx = OscUdpEndpoint::bind(localhost).expect("bind tx");
        let rx_addr = rx.local_addr().expect("rx addr");

        let mut subs = OscSubscriptionManager::new();
        assert!(subs.subscribe(rx_addr));

        let pkt = OscPacket::Message(OscMessage::new(
            "/olc/grand_master",
            vec![OscArg::Float(0.65)],
        ));
        tx.broadcast(&pkt, &subs).expect("broadcast");

        let deadline = Instant::now() + Duration::from_millis(500);
        let mut received = None;
        while Instant::now() < deadline {
            if let Some(item) = rx.try_recv().expect("try_recv") {
                received = Some(item);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(received.is_some());
        if let Some((got, _)) = received {
            assert_eq!(got, pkt);
        }
    }
}
