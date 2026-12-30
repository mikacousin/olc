//! Pure-Rust mDNS / DNS-SD service announcement builder & advertiser (RFC 6762).

use std::net::{Ipv4Addr, UdpSocket};

const MDNS_MULTICAST: &str = "224.0.0.251:5353";
const TYPE_A: u16 = 1;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_SRV: u16 = 33;
const CLASS_IN: u16 = 1;

/// Encode a DNS domain name into length-prefixed labels ending with a `0` root byte.
fn encode_dns_name(name: &str, out: &mut Vec<u8>) {
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() {
            continue;
        }
        let bytes = label.as_bytes();
        let len = bytes.len().min(63);
        out.push(len as u8);
        out.extend_from_slice(&bytes[..len]);
    }
    out.push(0);
}

fn push_rr_header(name: &str, rtype: u16, ttl: u32, rdlen: u16, out: &mut Vec<u8>) {
    encode_dns_name(name, out);
    out.extend_from_slice(&rtype.to_be_bytes());
    out.extend_from_slice(&CLASS_IN.to_be_bytes());
    out.extend_from_slice(&ttl.to_be_bytes());
    out.extend_from_slice(&rdlen.to_be_bytes());
}

/// Build an unsolicited mDNS DNS-SD announcement packet (PTR + SRV + TXT + A records).
pub fn build_service_announcement(
    service_type: &str,
    instance_name: &str,
    host_name: &str,
    ip: Ipv4Addr,
    port: u16,
    txt: &[&str],
) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(256);
    // Header: ID=0, Flags=0x8400 (Response + Authoritative), QD=0, AN=4, NS=0, AR=0
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&4u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());

    let full_instance = format!(
        "{}.{}",
        instance_name.trim_end_matches('.'),
        service_type.trim_end_matches('.')
    );
    let clean_host = host_name.trim_end_matches('.');

    // 1. PTR: service_type -> full_instance
    let mut ptr_rdata = Vec::new();
    encode_dns_name(&full_instance, &mut ptr_rdata);
    push_rr_header(
        service_type,
        TYPE_PTR,
        120,
        ptr_rdata.len() as u16,
        &mut pkt,
    );
    pkt.extend_from_slice(&ptr_rdata);

    // 2. SRV: full_instance -> priority=0, weight=0, port, host_name
    let mut srv_rdata = Vec::new();
    srv_rdata.extend_from_slice(&0u16.to_be_bytes());
    srv_rdata.extend_from_slice(&0u16.to_be_bytes());
    srv_rdata.extend_from_slice(&port.to_be_bytes());
    encode_dns_name(clean_host, &mut srv_rdata);
    push_rr_header(
        &full_instance,
        TYPE_SRV,
        120,
        srv_rdata.len() as u16,
        &mut pkt,
    );
    pkt.extend_from_slice(&srv_rdata);

    // 3. TXT: full_instance -> key=value strings
    let mut txt_rdata = Vec::new();
    if txt.is_empty() {
        txt_rdata.push(0);
    } else {
        for entry in txt {
            let b = entry.as_bytes();
            let len = b.len().min(255);
            txt_rdata.push(len as u8);
            txt_rdata.extend_from_slice(&b[..len]);
        }
    }
    push_rr_header(
        &full_instance,
        TYPE_TXT,
        120,
        txt_rdata.len() as u16,
        &mut pkt,
    );
    pkt.extend_from_slice(&txt_rdata);

    // 4. A: host_name -> IPv4
    push_rr_header(clean_host, TYPE_A, 120, 4, &mut pkt);
    pkt.extend_from_slice(&ip.octets());

    pkt
}

/// Best-effort mDNS / Zeroconf announcer for `_osc._udp.local.` and `_oscjson._tcp.local.`.
#[derive(Debug, Default, Clone, Copy)]
pub struct MdnsAdvertiser;

impl MdnsAdvertiser {
    /// Send mDNS multicast announcements for both OSC UDP and OSCQuery HTTP services.
    pub fn advertise_olc(
        service_name: &str,
        ip: Ipv4Addr,
        osc_port: u16,
        oscquery_port: u16,
    ) -> std::io::Result<()> {
        let sock = UdpSocket::bind("0.0.0.0:0")?;
        let host_name = format!(
            "{}.local",
            service_name.to_ascii_lowercase().replace(' ', "-")
        );

        let osc_pkt = build_service_announcement(
            "_osc._udp.local",
            service_name,
            &host_name,
            ip,
            osc_port,
            &["app=olc"],
        );
        sock.send_to(&osc_pkt, MDNS_MULTICAST)?;

        let oq_pkt = build_service_announcement(
            "_oscjson._tcp.local",
            service_name,
            &host_name,
            ip,
            oscquery_port,
            &["txtvers=1"],
        );
        sock.send_to(&oq_pkt, MDNS_MULTICAST)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_mdns_dnssd_announcement_packet() {
        let pkt = build_service_announcement(
            "_osc._udp.local",
            "OLC Console",
            "olc.local",
            Ipv4Addr::new(192, 168, 1, 50),
            8000,
            &["app=olc"],
        );
        // Header: flags = 0x8400, answers = 4
        assert_eq!(&pkt[2..4], &[0x84, 0x00]);
        assert_eq!(u16::from_be_bytes([pkt[6], pkt[7]]), 4);
        // Contains service labels and IPv4 octets
        assert!(pkt.windows(4).any(|w| w == b"_osc"));
        assert!(pkt.windows(4).any(|w| w == [192, 168, 1, 50]));
    }
}
