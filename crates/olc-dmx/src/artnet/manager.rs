//! Art-Net 4 node/controller discovery (`ArtPoll` / `ArtPollReply`) and unicast target lookup.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::artnet::protocol::{ArtPoll, ArtPollReply, OpCode, peek_opcode};
use crate::transport_error::{TransportError, bind_std_udp_reusable};

const POLL_INTERVAL: Duration = Duration::from_secs(3);
const NODE_TIMEOUT: Duration = Duration::from_secs(10);

/// Role of a discovered Art-Net device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtNetDeviceKind {
    Node,
    Controller,
}

/// Snapshot of a discovered Art-Net node or controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtNetDeviceInfo {
    pub name: String,
    pub ip: Ipv4Addr,
    pub mac: [u8; 6],
    pub kind: ArtNetDeviceKind,
    pub universes: BTreeSet<u16>,
    pub last_seen_secs: u64,
}

#[derive(Debug, Clone)]
struct DeviceEntry {
    name: String,
    ip: Ipv4Addr,
    mac: [u8; 6],
    kind: ArtNetDeviceKind,
    universes: BTreeSet<u16>,
    output_universes: BTreeSet<u16>,
    last_seen: Instant,
}

#[derive(Debug, Default)]
struct DiscoveryState {
    devices: BTreeMap<([u8; 6], u8, Ipv4Addr), DeviceEntry>,
    local_universes: Vec<u16>,
    force_poll: bool,
}

impl DiscoveryState {
    fn node_ips_for_universe(&self, wire_universe: u16) -> Vec<Ipv4Addr> {
        let now = Instant::now();
        let mut ips = Vec::new();
        for entry in self.devices.values() {
            if now.duration_since(entry.last_seen) > NODE_TIMEOUT {
                continue;
            }
            if entry.kind == ArtNetDeviceKind::Node
                && entry.output_universes.contains(&wire_universe)
                && !entry.ip.is_loopback()
                && !entry.ip.is_unspecified()
                && !ips.contains(&entry.ip)
            {
                ips.push(entry.ip);
            }
        }
        ips
    }
}

/// Thread-safe handle queried by [`crate::UdpArtNetOutput`] for automatic unicast routing.
#[derive(Clone)]
pub struct ArtNetNodeLookup {
    state: Arc<Mutex<DiscoveryState>>,
}

impl ArtNetNodeLookup {
    /// Return discovered active Art-Net node IPs subscribed to `wire_universe`.
    pub fn node_ips_for_universe(&self, wire_universe: u16) -> Vec<Ipv4Addr> {
        self.state.lock().node_ips_for_universe(wire_universe)
    }
}

/// Background Art-Net 4 discovery manager (`ArtPoll` TX/RX & `ArtPollReply` tracking).
pub struct ArtNetDiscovery {
    local_addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<DiscoveryState>>,
    thread: Option<JoinHandle<()>>,
}

impl ArtNetDiscovery {
    /// Start background Art-Net discovery bound to `bind_addr`, polling `poll_target`.
    pub fn start(
        bind_addr: SocketAddr,
        poll_target: SocketAddr,
        local_universes: Vec<u16>,
    ) -> Result<Self, TransportError> {
        let socket = bind_std_udp_reusable(bind_addr, true)?;
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        let local_addr = socket.local_addr()?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(DiscoveryState {
            devices: BTreeMap::new(),
            local_universes,
            force_poll: true,
        }));

        let stop_clone = Arc::clone(&stop_flag);
        let state_clone = Arc::clone(&state);
        let thread = thread::Builder::new()
            .name("olc-artnet-discovery".to_string())
            .spawn(move || {
                run_discovery_loop(socket, poll_target, stop_clone, state_clone);
            })?;

        Ok(Self {
            local_addr,
            stop_flag,
            state,
            thread: Some(thread),
        })
    }

    /// Return the local bound socket address.
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Trigger an immediate `ArtPoll` broadcast.
    pub fn poll_now(&self) {
        self.state.lock().force_poll = true;
    }

    /// Update the list of local 15-bit Art-Net universes announced in `ArtPollReply`.
    pub fn set_local_universes(&self, universes: Vec<u16>) {
        self.state.lock().local_universes = universes;
    }

    /// Return discovered active Art-Net node IPs subscribed to `wire_universe`.
    pub fn node_ips_for_universe(&self, wire_universe: u16) -> Vec<Ipv4Addr> {
        self.state.lock().node_ips_for_universe(wire_universe)
    }

    /// Return a cloneable lookup handle for [`crate::UdpArtNetOutput`].
    pub fn node_lookup(&self) -> ArtNetNodeLookup {
        ArtNetNodeLookup {
            state: Arc::clone(&self.state),
        }
    }

    /// Return a snapshot of all active discovered Art-Net devices.
    pub fn devices_snapshot(&self) -> Vec<ArtNetDeviceInfo> {
        let now = Instant::now();
        let mut guard = self.state.lock();
        guard
            .devices
            .retain(|_, e| now.duration_since(e.last_seen) <= NODE_TIMEOUT);
        guard
            .devices
            .values()
            .map(|e| ArtNetDeviceInfo {
                name: e.name.clone(),
                ip: e.ip,
                mac: e.mac,
                kind: e.kind,
                universes: e.universes.clone(),
                last_seen_secs: now.duration_since(e.last_seen).as_secs(),
            })
            .collect()
    }
}

impl Drop for ArtNetDiscovery {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn run_discovery_loop(
    socket: UdpSocket,
    poll_target: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<DiscoveryState>>,
) {
    let mut buf = [0u8; 1500];
    let mut last_poll = Instant::now() - POLL_INTERVAL;

    while !stop_flag.load(Ordering::Relaxed) {
        let now = Instant::now();
        let should_poll = {
            let mut guard = state.lock();
            if guard.force_poll || now.duration_since(last_poll) >= POLL_INTERVAL {
                guard.force_poll = false;
                true
            } else {
                false
            }
        };

        if should_poll {
            let raw = ArtPoll::default().encode();
            let _ = socket.send_to(&raw, poll_target);
            last_poll = now;
        }

        match socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                let data = &buf[..len];
                if let Ok(opcode) = peek_opcode(data) {
                    match opcode {
                        OpCode::OpPoll => {
                            let universes = state.lock().local_universes.clone();
                            send_poll_replies(&socket, src, &universes);
                        }
                        OpCode::OpPollReply => {
                            if let Ok(reply) = ArtPollReply::decode(data) {
                                record_poll_reply(&state, &reply, src);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                state
                    .lock()
                    .devices
                    .retain(|_, e| Instant::now().duration_since(e.last_seen) <= NODE_TIMEOUT);
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn local_ipv4_addrs() -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let std::net::IpAddr::V4(v4) = iface.addr.ip()
                && !v4.is_loopback()
                && !v4.is_unspecified()
                && !addrs.contains(&v4)
            {
                addrs.push(v4);
            }
        }
    }
    addrs
}

fn send_poll_replies(socket: &UdpSocket, dst: SocketAddr, universes: &[u16]) {
    let local_ip = local_ipv4_addrs()
        .first()
        .copied()
        .unwrap_or(Ipv4Addr::LOCALHOST);
    let chunks: Vec<&[u16]> = if universes.is_empty() {
        vec![&[]]
    } else {
        universes.chunks(4).collect()
    };

    for (chunk_idx, chunk) in chunks.iter().enumerate() {
        let mut sw_out = [0u8; 4];
        let mut net_switch = 0u8;
        let mut sub_switch = 0u8;
        if let Some(&first) = chunk.first() {
            net_switch = ((first >> 8) & 0x7F) as u8;
            sub_switch = ((first >> 4) & 0x0F) as u8;
        }
        for (idx, &u) in chunk.iter().enumerate() {
            sw_out[idx] = (u & 0x0F) as u8;
        }
        let reply = ArtPollReply {
            ip: local_ip,
            net_switch,
            sub_switch,
            num_ports: chunk.len() as u16,
            sw_out,
            bind_index: (chunk_idx + 1) as u8,
            ..Default::default()
        };
        let _ = socket.send_to(&reply.encode(), dst);
    }
}

fn record_poll_reply(state: &Arc<Mutex<DiscoveryState>>, reply: &ArtPollReply, src: SocketAddr) {
    let ip = if !reply.ip.is_unspecified() {
        reply.ip
    } else if let SocketAddr::V4(v4) = src {
        *v4.ip()
    } else {
        Ipv4Addr::UNSPECIFIED
    };

    let kind = if reply.style == 0x01 {
        ArtNetDeviceKind::Controller
    } else {
        ArtNetDeviceKind::Node
    };

    let port_count = usize::from(reply.num_ports).min(4);
    let net_base = u16::from(reply.net_switch & 0x7F) << 8;
    let sub_base = u16::from(reply.sub_switch & 0x0F) << 4;
    let mut output_universes = BTreeSet::new();
    let mut all_universes = BTreeSet::new();
    for i in 0..port_count {
        let is_output = (reply.port_types[i] & 0x80) != 0 || reply.good_output_a[i] != 0;
        let is_input = (reply.port_types[i] & 0x40) != 0 || reply.good_input[i] != 0;
        if is_output {
            let u = net_base | sub_base | u16::from(reply.sw_out[i] & 0x0F);
            output_universes.insert(u);
            all_universes.insert(u);
        }
        if is_input {
            all_universes.insert(net_base | sub_base | u16::from(reply.sw_in[i] & 0x0F));
        }
    }
    if all_universes.is_empty() && port_count > 0 {
        for &sw in &reply.sw_out[..port_count] {
            let u = net_base | sub_base | u16::from(sw & 0x0F);
            output_universes.insert(u);
            all_universes.insert(u);
        }
    }

    let name = if !reply.long_name.trim().is_empty() {
        reply.long_name.trim().to_string()
    } else if !reply.short_name.trim().is_empty() {
        reply.short_name.trim().to_string()
    } else {
        ip.to_string()
    };

    let mut guard = state.lock();
    let entry = guard
        .devices
        .entry((reply.mac, reply.bind_index, ip))
        .or_insert_with(|| DeviceEntry {
            name: name.clone(),
            ip,
            mac: reply.mac,
            kind,
            universes: BTreeSet::new(),
            output_universes: BTreeSet::new(),
            last_seen: Instant::now(),
        });
    entry.name = name;
    entry.kind = kind;
    entry.universes = all_universes;
    entry.output_universes = output_universes;
    entry.last_seen = Instant::now();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artnet::protocol::ArtPollReply;
    use crate::artnet::transport::ArtNetReceiver;

    #[tokio::test]
    async fn artnet_discovery_replies_to_poll_and_tracks_nodes() {
        let loop_addr = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0);
        let mut peer_rx = ArtNetReceiver::bind(loop_addr).await.expect("bind peer rx");
        let peer_addr = peer_rx.local_addr().expect("peer addr");

        let disc = ArtNetDiscovery::start(loop_addr, peer_addr, vec![1, 2])
            .expect("start artnet discovery");
        let disc_addr = disc.local_addr();

        // Expect initial ArtPoll sent by discovery
        let (pkt, _) = tokio::time::timeout(Duration::from_secs(3), peer_rx.recv_packet())
            .await
            .expect("timeout artpoll")
            .expect("decode artpoll");
        assert!(matches!(
            pkt,
            crate::artnet::transport::ArtNetPacket::Poll(_)
        ));

        // Send ArtPoll from peer_sock to discovery and expect ArtPollReply back on peer_sock
        let peer_sock = bind_std_udp_reusable(loop_addr, true).expect("bind peer sock");
        peer_sock
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set timeout");
        peer_sock
            .send_to(&ArtPoll::default().encode(), disc_addr)
            .expect("send poll");

        let mut buf = [0u8; 1500];
        let (len, _) = peer_sock.recv_from(&mut buf).expect("recv reply");
        let reply_pkt = ArtPollReply::decode(&buf[..len]).expect("decode reply");
        assert_eq!(reply_pkt.num_ports, 2);

        // Simulate external node ArtPollReply for universe 2
        let node_ip = Ipv4Addr::new(192, 168, 1, 55);
        let node_reply = ArtPollReply {
            ip: node_ip,
            style: 0x00, // StNode
            long_name: "Test DMX Node".into(),
            num_ports: 1,
            port_types: [0x80, 0, 0, 0],
            good_output_a: [0x80, 0, 0, 0],
            sw_out: [2, 0, 0, 0],
            mac: [0xAA, 0xBB, 0xCC, 0x01, 0x02, 0x03],
            ..Default::default()
        };
        peer_sock
            .send_to(&node_reply.encode(), disc_addr)
            .expect("send node reply");

        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(disc.node_ips_for_universe(2), vec![node_ip]);
        let devices = disc.devices_snapshot();
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name, "Test DMX Node");
        assert_eq!(devices[0].kind, ArtNetDeviceKind::Node);
    }

    #[test]
    fn record_poll_reply_handles_bind_index_input_only_and_universe_purge() {
        let state = Arc::new(Mutex::new(DiscoveryState::default()));
        let ip = Ipv4Addr::new(192, 168, 1, 77);
        let mac = [1, 2, 3, 4, 5, 6];
        let src = SocketAddr::new(ip.into(), 6454);

        // BindIndex 1: Output universe 2
        let r1 = ArtPollReply {
            ip,
            mac,
            bind_index: 1,
            style: 0x00,
            num_ports: 1,
            port_types: [0x85, 0, 0, 0],
            good_output_a: [0x80, 0, 0, 0],
            sw_out: [2, 0, 0, 0],
            ..Default::default()
        };
        // BindIndex 2: Input-only universe 5 (must NOT appear in node_ips_for_universe)
        let r2 = ArtPollReply {
            ip,
            mac,
            bind_index: 2,
            style: 0x00,
            num_ports: 1,
            port_types: [0x45, 0, 0, 0],
            good_input: [0x80, 0, 0, 0],
            good_output_a: [0, 0, 0, 0],
            sw_in: [5, 0, 0, 0],
            ..Default::default()
        };
        record_poll_reply(&state, &r1, src);
        record_poll_reply(&state, &r2, src);

        {
            let guard = state.lock();
            assert_eq!(guard.devices.len(), 2);
            assert_eq!(guard.node_ips_for_universe(2), vec![ip]);
            assert!(guard.node_ips_for_universe(5).is_empty());
        }

        // Update BindIndex 1 to universe 3 -> universe 2 must be purged
        let r1_updated = ArtPollReply {
            sw_out: [3, 0, 0, 0],
            ..r1
        };
        record_poll_reply(&state, &r1_updated, src);
        let guard = state.lock();
        assert!(guard.node_ips_for_universe(2).is_empty());
        assert_eq!(guard.node_ips_for_universe(3), vec![ip]);
    }
}
