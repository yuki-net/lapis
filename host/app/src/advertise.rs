//! 招待に載せる接続先アドレスの候補。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::Error;

/// 招待に載せられる接続先を推奨順で返す。先頭を既定として使う。
///
/// `--advertise` を優先し、無ければ待受アドレスを使う。`0.0.0.0` / `::` を
/// そのまま案内するとブラウザーから到達できないため、NIC の非 loopback を並べる。
pub(super) fn resolve_advertise(
    listening: SocketAddr,
    advertise: Option<SocketAddr>,
) -> Result<Vec<SocketAddr>, Error> {
    resolve_advertise_with(listening, advertise, non_loopback_ipv4())
}

pub(super) fn resolve_advertise_with(
    listening: SocketAddr,
    advertise: Option<SocketAddr>,
    interfaces: Vec<(String, Ipv4Addr)>,
) -> Result<Vec<SocketAddr>, Error> {
    if let Some(advertise) = advertise {
        return Ok(vec![advertise]);
    }
    if !listening.ip().is_unspecified() {
        return Ok(vec![listening]);
    }
    // Tailscale を優先し、次に名前順で安定させる。同じ IP は 1 つに畳む。
    let mut interfaces = interfaces;
    interfaces.sort_by_key(|(name, ip)| {
        (
            !name.to_ascii_lowercase().contains("tailscale"),
            name.to_ascii_lowercase(),
            *ip,
        )
    });
    interfaces.dedup_by_key(|(_, ip)| *ip);
    if interfaces.is_empty() {
        return Err("wildcard 待受の接続先を選べません。--advertise を指定してください".into());
    }
    Ok(interfaces
        .into_iter()
        .map(|(_, ip)| SocketAddr::new(IpAddr::V4(ip), listening.port()))
        .collect())
}

/// 同じ PC の LAN / Tailscale アドレスを列挙する。
fn non_loopback_ipv4() -> Vec<(String, Ipv4Addr)> {
    let networks = sysinfo::Networks::new_with_refreshed_list();
    networks
        .list()
        .iter()
        .flat_map(|(name, network)| {
            network
                .ip_networks()
                .iter()
                .map(move |address| (name.clone(), address.addr))
        })
        .filter_map(|(name, address)| {
            let IpAddr::V4(ip) = address else {
                return None;
            };
            (!ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()).then_some((name, ip))
        })
        .collect()
}
