//! 案内する接続先アドレスの決定。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use crate::Error;

/// 案内する接続先を決める。
///
/// `--advertise` を優先し、無ければ待受アドレスを使う。`0.0.0.0` / `::` を
/// そのまま案内するとブラウザーから到達できないため、NIC の非 loopback を選ぶ。
pub(super) fn resolve_advertise(
    listening: SocketAddr,
    advertise: Option<SocketAddr>,
) -> Result<SocketAddr, Error> {
    resolve_advertise_with(listening, advertise, non_loopback_ipv4())
}

pub(super) fn resolve_advertise_with(
    listening: SocketAddr,
    advertise: Option<SocketAddr>,
    candidate: Option<Ipv4Addr>,
) -> Result<SocketAddr, Error> {
    if let Some(advertise) = advertise {
        return Ok(advertise);
    }
    if !listening.ip().is_unspecified() {
        return Ok(listening);
    }
    let ip =
        candidate.ok_or("wildcard 待受の接続先を選べません。--advertise を指定してください")?;
    Ok(SocketAddr::new(IpAddr::V4(ip), listening.port()))
}

/// 同じ PC の LAN / Tailscale アドレスから、案内に使える IPv4 を 1 つ選ぶ。
fn non_loopback_ipv4() -> Option<Ipv4Addr> {
    let networks = sysinfo::Networks::new_with_refreshed_list();
    let mut candidates = networks
        .list()
        .iter()
        .flat_map(|(name, network)| {
            network
                .ip_networks()
                .iter()
                .map(move |address| (name.as_str(), address.addr))
        })
        .filter_map(|(name, address)| {
            let IpAddr::V4(ip) = address else {
                return None;
            };
            (!ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()).then_some((name, ip))
        })
        .collect::<Vec<_>>();
    // Tailscale を優先し、次に名前順で安定させる。
    candidates.sort_by_key(|(name, ip)| {
        (
            !name.to_ascii_lowercase().contains("tailscale"),
            name.to_ascii_lowercase(),
            *ip,
        )
    });
    candidates.first().map(|(_, ip)| *ip)
}
