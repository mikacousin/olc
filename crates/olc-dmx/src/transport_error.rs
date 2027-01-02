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

/// Bind a blocking IPv4 UDP socket with `SO_REUSEADDR` (and optional `SO_BROADCAST`).
pub(crate) fn bind_std_udp_reusable(
    addr: std::net::SocketAddr,
    broadcast: bool,
) -> std::io::Result<std::net::UdpSocket> {
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    sock.set_reuse_address(true)?;
    #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
    let _ = sock.set_reuse_port(true);
    if broadcast {
        sock.set_broadcast(true)?;
    }
    sock.bind(&addr.into())?;
    Ok(sock.into())
}

/// Bind a blocking IPv4 UDP socket with `IP_MULTICAST_IF` pinned to `interface_ip`.
pub(crate) fn bind_std_udp_multicast_if(
    addr: std::net::SocketAddr,
    interface_ip: std::net::Ipv4Addr,
) -> std::io::Result<std::net::UdpSocket> {
    let sock = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    sock.set_reuse_address(true)?;
    sock.set_multicast_ttl_v4(20)?;
    let _ = sock.set_multicast_loop_v4(true);
    sock.set_multicast_if_v4(&interface_ip)?;
    sock.bind(&addr.into())?;
    Ok(sock.into())
}

/// Bind a non-blocking IPv4 UDP socket with `SO_REUSEADDR` enabled.
pub(crate) fn bind_udp_reusable(
    addr: std::net::SocketAddr,
    broadcast: bool,
) -> std::io::Result<tokio::net::UdpSocket> {
    let std_sock = bind_std_udp_reusable(addr, broadcast)?;
    std_sock.set_nonblocking(true)?;
    tokio::net::UdpSocket::from_std(std_sock)
}
