//! Shared transport and engine errors for `olc-dmx`.

use thiserror::Error;

/// Errors produced by DMX network transports or real-time loop management.
#[derive(Debug, Error)]
pub enum TransportError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sACN decode error: {0}")]
    SacnDecode(#[from] crate::sacn::SacnDecodeError),
    #[error("Art-Net decode error: {0}")]
    ArtNetDecode(#[from] crate::artnet::ArtNetDecodeError),
    #[error("DMX loop is already running")]
    AlreadyRunning,
    #[error("invalid loop frequency: {0} Hz")]
    InvalidFrequency(f64),
}

/// Bind a non-blocking IPv4 UDP socket with `SO_REUSEADDR` enabled.
pub(crate) fn bind_udp_reusable(
    addr: std::net::SocketAddr,
    broadcast: bool,
) -> std::io::Result<tokio::net::UdpSocket> {
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    sock.set_reuse_address(true)?;
    if broadcast {
        sock.set_broadcast(true)?;
    }
    sock.set_nonblocking(true)?;
    sock.bind(&addr.into())?;
    let std_sock: std::net::UdpSocket = sock.into();
    tokio::net::UdpSocket::from_std(std_sock)
}
