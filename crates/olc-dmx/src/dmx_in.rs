//! Live Art-Net & sACN DMX-In receiver with priority/HTP/LTP merging and E1.31 sync buffering.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::artnet::{ArtDmx, ArtDmxMerger, OpCode, PacketTracker, peek_opcode};
use crate::config::{Protocol, UniverseMap};
use crate::mergers::MergeMode;
use crate::sacn::{SacnDataPacket, SacnMerger, SacnSyncPacket, multicast_ipv4};
use crate::transport_error::{TransportError, bind_std_udp_reusable};
use crate::universe::{DmxFrame, NUM_CHANNELS};

const SACN_SYNC_TIMEOUT: Duration = Duration::from_millis(100);

struct PendingSacnSync {
    sync_address: u16,
    created_at: Instant,
    frames: HashMap<u16, (u8, Vec<u8>)>,
}

struct RxState {
    merge_mode: MergeMode,
    artnet_mergers: HashMap<u16, ArtDmxMerger>,
    sacn_mergers: HashMap<u16, SacnMerger>,
    artnet_frames: HashMap<u16, DmxFrame>,
    sacn_frames: HashMap<u16, DmxFrame>,
    pending_sacn: HashMap<[u8; 16], PendingSacnSync>,
    last_rx_at: BTreeMap<u16, Instant>,
    tx: Sender<(u16, DmxFrame)>,
}

impl RxState {
    fn emit_merged(&mut self, universe: u16, now: Instant) {
        let art = self.artnet_frames.get(&universe);
        let sacn = self.sacn_frames.get(&universe);
        let mut merged = [0u8; NUM_CHANNELS];
        match (art, sacn) {
            (Some(a), Some(s)) => {
                for (dst, (&av, &sv)) in merged.iter_mut().zip(a.iter().zip(s.iter())) {
                    *dst = av.max(sv);
                }
            }
            (Some(a), None) => merged.copy_from_slice(a),
            (None, Some(s)) => merged.copy_from_slice(s),
            (None, None) => return,
        }
        self.last_rx_at.insert(universe, now);
        let _ = self.tx.send((universe, merged));
    }

    fn apply_artnet(&mut self, universe: u16, src_ip: IpAddr, data: &[u8], now: Instant) {
        let mode = self.merge_mode;
        let merger = self
            .artnet_mergers
            .entry(universe)
            .or_insert_with(|| ArtDmxMerger::new(mode));
        merger.update_at(src_ip, data, now);
        let frame = merger.merge(now);
        self.artnet_frames.insert(universe, frame);
        self.emit_merged(universe, now);
    }

    fn apply_sacn(
        &mut self,
        universe: u16,
        cid: [u8; 16],
        priority: u8,
        data: &[u8],
        terminated: bool,
        now: Instant,
    ) {
        let mode = self.merge_mode;
        let merger = self
            .sacn_mergers
            .entry(universe)
            .or_insert_with(|| SacnMerger::new(mode));
        merger.update_at(cid, priority, data, terminated, now);
        let frame = merger.merge(now);
        self.sacn_frames.insert(universe, frame);
        self.emit_merged(universe, now);
    }

    fn flush_expired_sync(&mut self, now: Instant) {
        let expired_cids: Vec<[u8; 16]> = self
            .pending_sacn
            .iter()
            .filter(|(_, p)| now.duration_since(p.created_at) >= SACN_SYNC_TIMEOUT)
            .map(|(&cid, _)| cid)
            .collect();
        for cid in expired_cids {
            if let Some(pending) = self.pending_sacn.remove(&cid) {
                for (u, (prio, data)) in pending.frames {
                    self.apply_sacn(u, cid, prio, &data, false, now);
                }
            }
        }
    }

    fn commit_sync(&mut self, cid: [u8; 16], sync_address: u16, now: Instant) {
        let matches = self
            .pending_sacn
            .get(&cid)
            .is_some_and(|p| p.sync_address == sync_address);
        if matches && let Some(pending) = self.pending_sacn.remove(&cid) {
            for (u, (prio, data)) in pending.frames {
                self.apply_sacn(u, cid, prio, &data, false, now);
            }
        }
    }
}

/// Multi-protocol DMX-In UDP receiver (`Art-Net` + `sACN` with HTP/LTP merge).
pub struct DmxInReceiver {
    artnet_local_addr: SocketAddr,
    sacn_local_addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<RxState>>,
    rx: Mutex<Receiver<(u16, DmxFrame)>>,
    artnet_thread: Option<JoinHandle<()>>,
    sacn_thread: Option<JoinHandle<()>>,
}

impl DmxInReceiver {
    /// Start listening for Art-Net (`artnet_bind`) and sACN (`sacn_bind`) DMX-In packets.
    pub fn start(
        artnet_bind: SocketAddr,
        sacn_bind: SocketAddr,
        map: &UniverseMap,
        merge_mode: MergeMode,
        ignore_sacn_cid: Option<[u8; 16]>,
    ) -> Result<Self, TransportError> {
        let mut wire_to_logical = HashMap::new();
        let mut sacn_universes = BTreeSet::new();
        let mut sync_universes = BTreeSet::new();

        for (&uid, cfg) in map.iter() {
            if cfg.protocols().contains(&Protocol::ArtNet) {
                wire_to_logical.insert(cfg.artnet.artnet_universe(uid), uid);
            }
            if uid >= 1 && cfg.protocols().contains(&Protocol::Sacn) {
                sacn_universes.insert(uid);
                if cfg.sacn.sync_address > 0 {
                    sync_universes.insert(cfg.sacn.sync_address);
                }
            }
        }

        let artnet_sock = bind_std_udp_reusable(artnet_bind, true)?;
        artnet_sock.set_read_timeout(Some(Duration::from_millis(100)))?;
        let artnet_local_addr = artnet_sock.local_addr()?;

        let sacn_sock = bind_std_udp_reusable(sacn_bind, false)?;
        sacn_sock.set_read_timeout(Some(Duration::from_millis(100)))?;
        let local_ips = local_non_loopback_ipv4();
        for &u in sacn_universes.iter().chain(sync_universes.iter()) {
            let group = multicast_ipv4(u);
            if local_ips.is_empty() {
                let _ = sacn_sock.join_multicast_v4(&group, &Ipv4Addr::UNSPECIFIED);
            } else {
                for &iface_ip in &local_ips {
                    let _ = sacn_sock.join_multicast_v4(&group, &iface_ip);
                }
            }
        }
        let sacn_local_addr = sacn_sock.local_addr()?;

        let ignore_local_ips: HashSet<IpAddr> = if artnet_bind.ip().is_unspecified() {
            local_ips.into_iter().map(IpAddr::V4).collect()
        } else {
            HashSet::new()
        };

        let (tx, rx) = mpsc::channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(RxState {
            merge_mode,
            artnet_mergers: HashMap::new(),
            sacn_mergers: HashMap::new(),
            artnet_frames: HashMap::new(),
            sacn_frames: HashMap::new(),
            pending_sacn: HashMap::new(),
            last_rx_at: BTreeMap::new(),
            tx,
        }));

        let art_stop = Arc::clone(&stop_flag);
        let art_state = Arc::clone(&state);
        let artnet_thread = thread::Builder::new()
            .name("olc-dmxin-artnet".to_string())
            .spawn(move || {
                run_artnet_rx(
                    artnet_sock,
                    wire_to_logical,
                    ignore_local_ips,
                    art_stop,
                    art_state,
                );
            })?;

        let sacn_stop = Arc::clone(&stop_flag);
        let sacn_state = Arc::clone(&state);
        let sacn_thread = thread::Builder::new()
            .name("olc-dmxin-sacn".to_string())
            .spawn(move || {
                run_sacn_rx(
                    sacn_sock,
                    sacn_universes,
                    ignore_sacn_cid,
                    sacn_stop,
                    sacn_state,
                );
            })?;

        Ok(Self {
            artnet_local_addr,
            sacn_local_addr,
            stop_flag,
            state,
            rx: Mutex::new(rx),
            artnet_thread: Some(artnet_thread),
            sacn_thread: Some(sacn_thread),
        })
    }

    /// Return the local bound Art-Net UDP address.
    pub fn artnet_local_addr(&self) -> SocketAddr {
        self.artnet_local_addr
    }

    /// Return the local bound sACN UDP address.
    pub fn sacn_local_addr(&self) -> SocketAddr {
        self.sacn_local_addr
    }

    /// Drain pending received frames, keeping only the latest frame per universe.
    pub fn drain_frames(&self) -> Vec<(u16, DmxFrame)> {
        let mut latest = BTreeMap::new();
        let rx = self.rx.lock();
        while let Ok((u, frame)) = rx.try_recv() {
            latest.insert(u, frame);
        }
        latest.into_iter().collect()
    }

    /// Return sorted universe IDs that received DMX-In packets within `within`.
    pub fn active_rx_universes(&self, within: Duration) -> Vec<u16> {
        let now = Instant::now();
        self.state
            .lock()
            .last_rx_at
            .iter()
            .filter(|(_, t)| now.duration_since(**t) <= within)
            .map(|(&u, _)| u)
            .collect()
    }
}

impl Drop for DmxInReceiver {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.artnet_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.sacn_thread.take() {
            let _ = h.join();
        }
    }
}

fn local_non_loopback_ipv4() -> Vec<Ipv4Addr> {
    let mut out = Vec::new();
    if let Ok(ifaces) = if_addrs::get_if_addrs() {
        for iface in ifaces {
            if let IpAddr::V4(v4) = iface.addr.ip()
                && !v4.is_loopback()
                && !v4.is_unspecified()
                && !out.contains(&v4)
            {
                out.push(v4);
            }
        }
    }
    out
}

fn run_artnet_rx(
    socket: UdpSocket,
    wire_to_logical: HashMap<u16, u16>,
    ignore_local_ips: HashSet<IpAddr>,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<RxState>>,
) {
    let mut buf = [0u8; 1500];
    let mut trackers: HashMap<(IpAddr, u16), PacketTracker> = HashMap::new();
    while !stop_flag.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((len, src)) => {
                if ignore_local_ips.contains(&src.ip()) {
                    continue;
                }
                let data = &buf[..len];
                if peek_opcode(data) == Ok(OpCode::OpDmx)
                    && let Ok(pkt) = ArtDmx::decode(data)
                {
                    let logical_uid = if wire_to_logical.is_empty() {
                        pkt.universe
                    } else if let Some(&uid) = wire_to_logical.get(&pkt.universe) {
                        uid
                    } else {
                        continue;
                    };
                    let now = Instant::now();
                    let tracker = trackers
                        .entry((src.ip(), logical_uid))
                        .or_insert_with(|| PacketTracker::new(Duration::from_secs(2)));
                    if !tracker.accept_at(pkt.sequence, now) {
                        continue;
                    }
                    state
                        .lock()
                        .apply_artnet(logical_uid, src.ip(), &pkt.data, now);
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn run_sacn_rx(
    socket: UdpSocket,
    sacn_universes: BTreeSet<u16>,
    ignore_cid: Option<[u8; 16]>,
    stop_flag: Arc<AtomicBool>,
    state: Arc<Mutex<RxState>>,
) {
    let mut buf = [0u8; 1500];
    while !stop_flag.load(Ordering::Relaxed) {
        let now = Instant::now();
        state.lock().flush_expired_sync(now);

        match socket.recv_from(&mut buf) {
            Ok((len, _src)) => {
                let data = &buf[..len];
                let now = Instant::now();
                if let Ok(pkt) = SacnDataPacket::decode(data) {
                    if ignore_cid == Some(pkt.cid) {
                        continue;
                    }
                    if !sacn_universes.is_empty() && !sacn_universes.contains(&pkt.universe) {
                        continue;
                    }
                    if pkt.sync_address > 0 && !pkt.stream_terminated {
                        let mut guard = state.lock();
                        let entry =
                            guard
                                .pending_sacn
                                .entry(pkt.cid)
                                .or_insert_with(|| PendingSacnSync {
                                    sync_address: pkt.sync_address,
                                    created_at: now,
                                    frames: HashMap::new(),
                                });
                        entry.sync_address = pkt.sync_address;
                        entry.frames.insert(pkt.universe, (pkt.priority, pkt.data));
                    } else {
                        state.lock().apply_sacn(
                            pkt.universe,
                            pkt.cid,
                            pkt.priority,
                            &pkt.data,
                            pkt.stream_terminated,
                            now,
                        );
                    }
                } else if let Ok(sync) = SacnSyncPacket::decode(data) {
                    if ignore_cid == Some(sync.cid) {
                        continue;
                    }
                    state.lock().commit_sync(sync.cid, sync.sync_address, now);
                }
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => {
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UniverseConfig;

    #[test]
    fn dmx_in_receiver_merges_sacn_priorities_sync_ignores_local_cid_and_merges_artnet() {
        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::ArtNet).expect("enable artnet");
        u1.enable(Protocol::Sacn).expect("enable sacn");
        u1.sacn.sync_address = 20;
        map.insert(u1);

        let local_cid = [0xAA; 16];
        let loop_addr = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0);
        let rx = DmxInReceiver::start(loop_addr, loop_addr, &map, MergeMode::Htp, Some(local_cid))
            .expect("start dmx in");

        let sender = bind_std_udp_reusable(loop_addr, true).expect("bind sender");

        // 1. Local CID packet must be ignored
        let ignored = SacnDataPacket {
            cid: local_cid,
            universe: 1,
            priority: 200,
            data: vec![255; 512],
            ..Default::default()
        };
        sender
            .send_to(&ignored.encode(), rx.sacn_local_addr())
            .expect("send ignored");

        // 2. Two external sACN sources with different priorities (150 wins on ch 0)
        let mut d_low = vec![0; 512];
        d_low[0] = 200;
        let low_pkt = SacnDataPacket {
            cid: [0x11; 16],
            universe: 1,
            priority: 100,
            data: d_low,
            ..Default::default()
        };
        let mut d_high = vec![0; 512];
        d_high[0] = 120;
        let high_pkt = SacnDataPacket {
            cid: [0x22; 16],
            universe: 1,
            priority: 150,
            data: d_high,
            ..Default::default()
        };
        sender
            .send_to(&low_pkt.encode(), rx.sacn_local_addr())
            .expect("send low prio");
        sender
            .send_to(&high_pkt.encode(), rx.sacn_local_addr())
            .expect("send high prio");

        // 3. Synchronized sACN packet on ch 1 committed by SacnSyncPacket
        let mut d_sync = vec![0; 512];
        d_sync[0] = 120;
        d_sync[1] = 180;
        let sync_data = SacnDataPacket {
            cid: [0x22; 16],
            universe: 1,
            priority: 150,
            sync_address: 20,
            data: d_sync,
            ..Default::default()
        };
        sender
            .send_to(&sync_data.encode(), rx.sacn_local_addr())
            .expect("send synced data");
        let sync_pkt = SacnSyncPacket {
            cid: [0x22; 16],
            sequence: 1,
            sync_address: 20,
        };
        sender
            .send_to(&sync_pkt.encode(), rx.sacn_local_addr())
            .expect("send sync");

        // 4. ArtDmx packet on ch 2 (HTP inter-protocol merge)
        let mut d_art = vec![0; 512];
        d_art[2] = 210;
        let art_pkt = ArtDmx {
            sequence: 1,
            physical: 0,
            universe: 1,
            data: d_art,
        };
        sender
            .send_to(&art_pkt.encode(), rx.artnet_local_addr())
            .expect("send artdmx");

        let mut final_frame = None;
        for _ in 0..25 {
            for (u, f) in rx.drain_frames() {
                if u == 1 {
                    final_frame = Some(f);
                }
            }
            if let Some(f) = final_frame
                && f[0] == 120
                && f[1] == 180
                && f[2] == 210
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let frame = final_frame.expect("received merged u1 frame");
        assert_eq!(frame[0], 120);
        assert_eq!(frame[1], 180);
        assert_eq!(frame[2], 210);
        assert!(rx.active_rx_universes(Duration::from_secs(2)).contains(&1));
    }

    #[test]
    fn dmx_in_artnet_packet_tracker_rejects_out_of_order_sequences() {
        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::ArtNet).expect("enable artnet");
        map.insert(u1);

        let loop_addr = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 0);
        let rx = DmxInReceiver::start(loop_addr, loop_addr, &map, MergeMode::Htp, None)
            .expect("start dmx in");
        let sender = UdpSocket::bind(loop_addr).expect("bind sender");

        let mut d10 = [0u8; 512];
        d10[0] = 100;
        let mut d12 = [0u8; 512];
        d12[0] = 200;
        let mut d11 = [0u8; 512];
        d11[0] = 55;

        for (seq, data) in [(10u8, d10), (12u8, d12), (11u8, d11)] {
            let pkt = ArtDmx {
                sequence: seq,
                physical: 0,
                universe: 1,
                data: data.to_vec(),
            };
            sender
                .send_to(&pkt.encode(), rx.artnet_local_addr())
                .expect("send artdmx");
            thread::sleep(Duration::from_millis(20));
        }

        let mut last = None;
        for _ in 0..10 {
            for (u, f) in rx.drain_frames() {
                if u == 1 {
                    last = Some(f);
                }
            }
            if last.is_some_and(|f| f[0] == 200) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            last.map(|f| f[0]),
            Some(200),
            "out-of-order seq 11 must be rejected after seq 12"
        );
    }
}
