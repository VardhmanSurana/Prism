//! mDNS / DNS-SD advertisement and browsing for `_prism._tcp.local.`.
//!
//! This complements the existing UDP beacon on port 8272, which stays as a
//! fallback on networks that block multicast DNS or have client isolation.
//! Registration is best-effort: when the host has no multicast-capable
//! interface, discovery simply continues through the beacon.

use chrono::Utc;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

use super::lan_beacon::DiscoveredPeer;

/// The DNS-SD service type registered by desktop servers and browsed by
/// mobile clients (Bonjour on iOS, NSD on Android).
pub const SERVICE_TYPE: &str = "_prism._tcp.local.";
/// API base path advertised in the TXT record.
pub const TXT_PATH: &str = "/api/v1";
/// How long a resolved mDNS service stays in the browse cache.
const PEER_TTL: Duration = Duration::from_secs(15);

/// Short, DNS-safe instance label derived from a peer id.
pub fn short_id(peer_id: &str) -> String {
    let cleaned: String = peer_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "device".to_string()
    } else {
        trimmed.chars().take(12).collect()
    }
}

/// TXT records published for this Prism instance.
pub fn txt_properties(peer_id: &str, version: &str, tls: bool) -> Vec<(String, String)> {
    vec![
        ("peer_id".to_string(), peer_id.to_string()),
        ("version".to_string(), version.to_string()),
        ("path".to_string(), TXT_PATH.to_string()),
        ("tls".to_string(), if tls { "1" } else { "0" }.to_string()),
    ]
}

/// Builds the DNS-SD service info registered on the LAN.
pub fn service_info(
    peer_id: &str,
    version: &str,
    port: u16,
    tls: bool,
    ip: &str,
) -> Result<ServiceInfo, String> {
    let id = short_id(peer_id);
    let instance = format!("prism-{id}");
    let host = format!("prism-{id}.local.");
    let props = txt_properties(peer_id, version, tls);
    ServiceInfo::new(SERVICE_TYPE, &instance, &host, ip, port, &props[..])
        .map_err(|e| format!("Could not build mDNS service info: {e}"))
}

/// A peer resolved through mDNS browsing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MdnsPeer {
    pub peer_id: String,
    pub hostname: String,
    pub ip: String,
    pub port: u16,
    pub version: Option<String>,
    pub tls: bool,
}

#[derive(Default)]
struct BrowseCache {
    peers: HashMap<String, (MdnsPeer, Instant)>,
}

/// Owns one mDNS daemon that both advertises this server and browses for
/// other `_prism._tcp.local.` instances. Drop via `stop()` on shutdown so the
/// goodbye packet is sent and the multicast socket is released.
pub struct MdnsService {
    daemon: ServiceDaemon,
    cache: Arc<Mutex<BrowseCache>>,
}

impl MdnsService {
    pub fn start(
        peer_id: &str,
        version: &str,
        port: u16,
        tls: bool,
        ip: &str,
    ) -> Result<Arc<Self>, String> {
        let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS daemon: {e}"))?;
        let info = service_info(peer_id, version, port, tls, ip)?;
        daemon
            .register(info)
            .map_err(|e| format!("mDNS register: {e}"))?;
        let receiver = daemon
            .browse(SERVICE_TYPE)
            .map_err(|e| format!("mDNS browse: {e}"))?;

        let cache = Arc::new(Mutex::new(BrowseCache::default()));
        let browsed = Arc::clone(&cache);
        let local_peer_id = peer_id.to_string();
        std::thread::spawn(move || {
            while let Ok(event) = receiver.recv() {
                if let ServiceEvent::ServiceResolved(resolved) = event {
                    match peer_from_resolved(&resolved) {
                        Some(peer) if peer.peer_id != local_peer_id => {
                            if let Ok(mut guard) = browsed.lock() {
                                guard.peers.insert(peer.peer_id.clone(), (peer, Instant::now()));
                            }
                        }
                        Some(_) => {}
                        None => debug!("Ignoring incomplete mDNS service: {}", resolved.get_fullname()),
                    }
                }
            }
        });

        info!(
            "Advertising {} on port {port} as prism-{}",
            SERVICE_TYPE,
            short_id(peer_id)
        );
        Ok(Arc::new(Self { daemon, cache }))
    }

    /// Resolved peers seen recently, converted to the same shape as UDP
    /// beacon peers so `/lan/nearby` can merge both sources.
    pub fn nearby_peers(&self) -> Vec<DiscoveredPeer> {
        let now = Instant::now();
        let mut guard = match self.cache.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.peers.retain(|_, (_, seen)| now.duration_since(*seen) <= PEER_TTL);
        let timestamp = Utc::now();
        guard
            .peers
            .values()
            .map(|(peer, _)| DiscoveredPeer {
                peer_id: peer.peer_id.clone(),
                hostname: peer.hostname.clone(),
                device_type: "desktop".to_string(),
                ip: peer.ip.clone(),
                port: peer.port,
                last_seen: timestamp,
            })
            .collect()
    }

    pub fn stop(&self) {
        if let Err(e) = self.daemon.shutdown() {
            warn!("mDNS shutdown: {e}");
        }
    }
}

/// Merges mDNS peers into a UDP beacon list without duplicates, keyed by
/// peer id or `ip:port`. Live beacon entries win because they have fresh
/// `last_seen` timestamps.
pub fn merge_with_beacon(
    mut beacon: Vec<DiscoveredPeer>,
    mdns: Vec<DiscoveredPeer>,
) -> Vec<DiscoveredPeer> {
    let mut ids: std::collections::HashSet<String> =
        beacon.iter().map(|p| p.peer_id.clone()).collect();
    let mut addrs: std::collections::HashSet<String> = beacon
        .iter()
        .map(|p| format!("{}:{}", p.ip, p.port))
        .collect();
    for peer in mdns {
        let addr = format!("{}:{}", peer.ip, peer.port);
        if ids.contains(&peer.peer_id) || addrs.contains(&addr) {
            continue;
        }
        ids.insert(peer.peer_id.clone());
        addrs.insert(addr);
        beacon.push(peer);
    }
    beacon
}

fn peer_from_resolved(resolved: &mdns_sd::ResolvedService) -> Option<MdnsPeer> {
    let peer_id = resolved.get_property_val_str("peer_id")?.to_string();
    let ip = *resolved.get_addresses_v4().iter().next()?;
    let port = resolved.get_port();
    if port == 0 {
        return None;
    }
    let hostname = resolved
        .get_hostname()
        .trim_end_matches('.')
        .to_string();
    Some(MdnsPeer {
        peer_id,
        hostname,
        ip: ip.to_string(),
        port,
        version: resolved.get_property_val_str("version").map(str::to_string),
        tls: resolved.get_property_val_str("tls") == Some("1"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_records_carry_peer_version_path_and_tls() {
        let props = txt_properties("peer-123", "0.1.0", true);
        assert_eq!(props.len(), 4);
        assert!(props.contains(&("peer_id".to_string(), "peer-123".to_string())));
        assert!(props.contains(&("version".to_string(), "0.1.0".to_string())));
        assert!(props.contains(&("path".to_string(), "/api/v1".to_string())));
        assert!(props.contains(&("tls".to_string(), "1".to_string())));
        assert!(txt_properties("peer-123", "0.1.0", false)
            .contains(&("tls".to_string(), "0".to_string())));
    }

    #[test]
    fn service_info_uses_dns_safe_instance_and_hostname() {
        let info = service_info("Peer/ABC:123456", "0.1.0", 8269, false, "192.168.1.20")
            .expect("valid service info");
        assert_eq!(info.get_type(), SERVICE_TYPE);
        assert_eq!(info.get_hostname(), "prism-peer-abc-123.local.");
        assert_eq!(info.get_port(), 8269);
        assert_eq!(info.get_property_val_str("peer_id"), Some("Peer/ABC:123456"));
        assert_eq!(info.get_property_val_str("path"), Some(TXT_PATH));
        assert!(info
            .get_addresses_v4()
            .contains(&"192.168.1.20".parse::<std::net::Ipv4Addr>().unwrap()));
    }

    #[test]
    fn short_id_handles_empty_or_punctuation_only_ids() {
        assert_eq!(short_id("---"), "device");
        assert_eq!(short_id(""), "device");
        assert_eq!(short_id("ABCD-efgh-ijkl"), "abcd-efgh-ij");
    }

    #[test]
    fn merge_dedupes_beacon_and_mdns_peers() {
        let now = Utc::now();
        let beacon = vec![DiscoveredPeer {
            peer_id: "a".into(),
            hostname: "beacon-a".into(),
            device_type: "desktop".into(),
            ip: "192.168.1.10".into(),
            port: 8269,
            last_seen: now,
        }];
        let mdns = vec![
            // same peer id
            DiscoveredPeer {
                peer_id: "a".into(),
                hostname: "prism-a.local".into(),
                device_type: "desktop".into(),
                ip: "192.168.1.10".into(),
                port: 8269,
                last_seen: now,
            },
            // different peer id, same address
            DiscoveredPeer {
                peer_id: "b".into(),
                hostname: "prism-b.local".into(),
                device_type: "desktop".into(),
                ip: "192.168.1.10".into(),
                port: 8269,
                last_seen: now,
            },
            // mDNS-only peer
            DiscoveredPeer {
                peer_id: "c".into(),
                hostname: "prism-c.local".into(),
                device_type: "desktop".into(),
                ip: "192.168.1.11".into(),
                port: 8269,
                last_seen: now,
            },
        ];
        let merged = merge_with_beacon(beacon, mdns);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].hostname, "beacon-a");
        assert_eq!(merged[1].peer_id, "c");
    }
}
