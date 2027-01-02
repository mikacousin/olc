//! ANSI E1.31 (sACN) Universe Discovery TX/RX manager (`DISCOVERY_UNIVERSE = 64214`).

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::sacn::protocol::{DISCOVERY_UNIVERSE, SACN_PORT, SacnDiscoveryPacket, multicast_ipv4};
use crate::transport_error::{TransportError, bind_std_udp_reusable};

const DISCOVERY_INTERVAL: Duration = Duration::from_secs(10);
const SOURCE_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(25);

/// Snapshot of a discovered sACN source from E1.31 Universe Discovery packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SacnSourceInfo {
    pub cid: [u8; 16],
    pub source_name: String,
    pub ip: Ipv4Addr,
    pub universes: BTreeSet<u16>,
    pub last_seen_secs: u64,
}

#[derive(Debug, Clone)]
struct SourceEntry {
    cid: [u8; 16],
    source_name: String,
    ip: Ipv4Addr,
    pages: BTreeMap<u8, Vec<u16>>,
    universes: BTreeSet<u16>,
    last_seen: Instant,
}

#[derive(Debug, Default)]
struct SacnDiscoveryState {
    sources: BTreeMap<[u8; 16], SourceEntry>,
    active_universes: Vec<u16>,
    force_broadcast: bool,
}

/// Background E1.31 Universe Discovery TX/RX manager.
pub struct SacnDiscovery {
    local_addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<SacnDiscoveryState>>,
    thread: Option<JoinHandle<()>>,
}

impl SacnDiscovery {
    /// Start background sACN Universe Discovery bound to `bind_addr`.
    pub fn start(
        bind_addr: SocketAddr,
        cid: [u8; 16],
        source_name: String,
        active_universes: Vec<u16>,
        target_override: Option<SocketAddr>,
    ) -> Result<Self, TransportError> {
        let socket = bind_std_udp_reusable(bind_addr, false)?;
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        let _ = socket.set_multicast_ttl_v4(20);
        let _ = socket.set_multicast_loop_v4(true);
        if target_override.is_none() {
            let group = multicast_ipv4(DISCOVERY_UNIVERSE);
            let mut joined_any = false;
            if let Ok(ifaces) = if_addrs::get_if_addrs() {
                for iface in ifaces {
                    if let std::net::IpAddr::V4(v4) = iface.addr.ip()
                        && !v4.is_loopback()
                        && !v4.is_unspecified()
                        && socket.join_multicast_v4(&group, &v4).is_ok()
                    {
                        joined_any = true;
                    }
                }
            }
            if !joined_any {
                let _ = socket.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
            }
        }
        let local_addr = socket.local_addr()?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(SacnDiscoveryState {
            sources: BTreeMap::new(),
            active_universes: normalize_universes(active_universes),
            force_broadcast: true,
        }));

        let stop_clone = Arc::clone(&stop_flag);
        let state_clone = Arc::clone(&state);
        let thread = thread::Builder::new()
            .name("olc-sacn-discovery".to_string())
            .spawn(move || {
                run_discovery_loop(
                    socket,
                    cid,
                    source_name,
                    target_override,
                    stop_clone,
                    state_clone,
                );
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

    /// Trigger an immediate paginated E1.31 Universe Discovery broadcast.
    pub fn broadcast_now(&self) {
        self.state.lock().force_broadcast = true;
    }

    /// Update active universes and immediately broadcast if the sorted set changed.
    pub fn set_active_universes(&self, universes: Vec<u16>) {
        let next = normalize_universes(universes);
        let mut guard = self.state.lock();
        if guard.active_universes != next {
            guard.active_universes = next;
            guard.force_broadcast = true;
        }
    }

    /// Return a snapshot of active discovered sACN sources.
    pub fn sources_snapshot(&self) -> Vec<SacnSourceInfo> {
        let now = Instant::now();
        let mut guard = self.state.lock();
        guard
            .sources
            .retain(|_, s| now.duration_since(s.last_seen) <= SOURCE_DISCOVERY_TIMEOUT);
        guard
            .sources
            .values()
            .map(|s| SacnSourceInfo {
                cid: s.cid,
                source_name: s.source_name.clone(),
                ip: s.ip,
                universes: s.universes.clone(),
                last_seen_secs: now.duration_since(s.last_seen).as_secs(),
            })
            .collect()
    }
}

impl Drop for SacnDiscovery {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn normalize_universes(universes: Vec<u16>) -> Vec<u16> {
    let mut set = BTreeSet::new();
    for u in universes {
        if (1..=63999).contains(&u) {
            set.insert(u);
        }
    }
    set.into_iter().collect()
}

fn run_discovery_loop(
    socket: UdpSocket,
    cid: [u8; 16],
    source_name: String,
    target_override: Option<SocketAddr>,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<SacnDiscoveryState>>,
) {
    let mut buf = [0u8; 1500];
    let mut last_broadcast = Instant::now() - DISCOVERY_INTERVAL;

    while !stop_flag.load(Ordering::Relaxed) {
        let now = Instant::now();
        let to_send = {
            let mut guard = state.lock();
            if guard.force_broadcast || now.duration_since(last_broadcast) >= DISCOVERY_INTERVAL {
                guard.force_broadcast = false;
                Some(guard.active_universes.clone())
            } else {
                None
            }
        };

        if let Some(universes) = to_send {
            broadcast_paginated(&socket, cid, &source_name, &universes, target_override);
            last_broadcast = now;
        }

        match socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                if let Ok(pkt) = SacnDiscoveryPacket::decode(&buf[..len]) {
                    record_discovery_packet(&state, &pkt, src);
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                state.lock().sources.retain(|_, s| {
                    Instant::now().duration_since(s.last_seen) <= SOURCE_DISCOVERY_TIMEOUT
                });
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn broadcast_paginated(
    socket: &UdpSocket,
    cid: [u8; 16],
    source_name: &str,
    universes: &[u16],
    target_override: Option<SocketAddr>,
) {
    let chunks: Vec<&[u16]> = if universes.is_empty() {
        vec![&[]]
    } else {
        universes.chunks(512).collect()
    };
    let last_page = (chunks.len() - 1) as u8;
    let dst = target_override
        .unwrap_or_else(|| SocketAddr::from((multicast_ipv4(DISCOVERY_UNIVERSE), SACN_PORT)));

    for (idx, chunk) in chunks.into_iter().enumerate() {
        let pkt = SacnDiscoveryPacket {
            cid,
            source_name: source_name.to_string(),
            page: idx as u8,
            last_page,
            universes: chunk.to_vec(),
        };
        let _ = socket.send_to(&pkt.encode(), dst);
    }
}

fn record_discovery_packet(
    state: &Arc<Mutex<SacnDiscoveryState>>,
    pkt: &SacnDiscoveryPacket,
    src: SocketAddr,
) {
    let ip = match src {
        SocketAddr::V4(v4) => *v4.ip(),
        SocketAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
    };

    let mut guard = state.lock();
    let entry = guard.sources.entry(pkt.cid).or_insert_with(|| SourceEntry {
        cid: pkt.cid,
        source_name: pkt.source_name.clone(),
        ip,
        pages: BTreeMap::new(),
        universes: BTreeSet::new(),
        last_seen: Instant::now(),
    });
    entry.source_name.clone_from(&pkt.source_name);
    entry.ip = ip;
    entry.last_seen = Instant::now();
    entry.pages.insert(pkt.page, pkt.universes.clone());
    entry.pages.retain(|&p, _| p <= pkt.last_page);
    entry.universes = entry
        .pages
        .values()
        .flat_map(|u| u.iter().copied())
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sacn_discovery_paginates_over_512_universes_and_tracks_sources() {
        let loop_addr = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0);
        let peer_sock = bind_std_udp_reusable(loop_addr, false).expect("bind peer sock");
        peer_sock
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("set timeout");
        let peer_addr = peer_sock.local_addr().expect("peer addr");

        let cid = [7u8; 16];
        let univs: Vec<u16> = (1..=520).collect();
        let disc = SacnDiscovery::start(
            loop_addr,
            cid,
            "OLC Paginated".into(),
            univs,
            Some(peer_addr),
        )
        .expect("start sacn discovery");
        let disc_addr = disc.local_addr();

        let mut buf = [0u8; 1500];
        let (len0, _) = peer_sock.recv_from(&mut buf).expect("recv page 0");
        let pkt0 = SacnDiscoveryPacket::decode(&buf[..len0]).expect("decode page 0");
        let (len1, _) = peer_sock.recv_from(&mut buf).expect("recv page 1");
        let pkt1 = SacnDiscoveryPacket::decode(&buf[..len1]).expect("decode page 1");

        assert_eq!(pkt0.page, 0);
        assert_eq!(pkt0.last_page, 1);
        assert_eq!(pkt0.universes.len(), 512);
        assert_eq!(pkt1.page, 1);
        assert_eq!(pkt1.last_page, 1);
        assert_eq!(pkt1.universes.len(), 8);

        // Send external source discovery packet to disc
        let ext_pkt = SacnDiscoveryPacket {
            cid: [9u8; 16],
            source_name: "External Console".into(),
            page: 0,
            last_page: 0,
            universes: vec![1, 4, 10],
        };
        peer_sock
            .send_to(&ext_pkt.encode(), disc_addr)
            .expect("send ext discovery");

        std::thread::sleep(Duration::from_millis(100));
        let sources = disc.sources_snapshot();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].source_name, "External Console");
        assert_eq!(sources[0].universes, BTreeSet::from([1, 4, 10]));
    }
}
