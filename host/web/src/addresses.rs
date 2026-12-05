//! 起動時に案内する接続候補の組み立て。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

/// 起動時に案内する接続候補を表示する。
pub(super) fn print(address: SocketAddr) {
    for (label, url) in candidates(
        address,
        sysinfo::System::host_name().as_deref(),
        &interface_addresses(),
    ) {
        eprintln!("{label} {url}");
    }
}

/// 接続に使える候補 URL を、表示用ラベルと一緒に組み立てる。
///
/// 到達できるのは実際に待ち受けているアドレスだけなので、loopback と特定アドレスの
/// 待受ではそのアドレスの URL を返す。`0.0.0.0` / `::` 指定時だけ OS のホスト名と
/// 到達可能な NIC のアドレスを足し、bind アドレス自体は出さない。
/// 認証や到達制限は上位レイヤーの責務。
fn candidates(
    address: SocketAddr,
    host_name: Option<&str>,
    interfaces: &[(&'static str, IpAddr)],
) -> Vec<(&'static str, String)> {
    // IPv6 の loopback は `[::1]` のまま案内し、実際の待受へ繋げる。
    if address.ip().is_loopback() {
        return vec![("open", format!("http://{address}/"))];
    }
    let port = address.port();
    if !address.ip().is_unspecified() {
        return vec![("open", format!("http://{address}/"))];
    }
    let mut candidates = vec![("open", format!("http://127.0.0.1:{port}/"))];
    if let Some(name) = host_name.filter(|name| !name.trim().is_empty()) {
        candidates.push(("hostname", format!("http://{name}:{port}/")));
    }
    for (label, ip) in interfaces {
        candidates.push((label, format!("http://{ip}:{port}/")));
    }
    candidates
}

/// ループバック以外の IPv4 アドレスを、表示用ラベルと一緒に返す。
fn interface_addresses() -> Vec<(&'static str, IpAddr)> {
    let networks = sysinfo::Networks::new_with_refreshed_list();
    let mut hosts: Vec<(&'static str, IpAddr)> = Vec::new();
    for (name, network) in networks.list() {
        for network in network.ip_networks() {
            let IpAddr::V4(ip) = network.addr else {
                continue;
            };
            if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                continue;
            }
            let label = if is_tailscale(name, ip) {
                "tailscale"
            } else {
                "network"
            };
            if !hosts.iter().any(|(_, existing)| *existing == network.addr) {
                hosts.push((label, network.addr));
            }
        }
    }
    // LAN を先に、Tailscale を後に並べる。
    hosts.sort_by_key(|(label, ip)| (u8::from(*label == "tailscale"), *ip));
    hosts
}

/// Tailscale の CGNAT 範囲（100.64.0.0/10）か、名前が Tailscale の NIC か。
fn is_tailscale(interface: &str, ip: Ipv4Addr) -> bool {
    interface.to_ascii_lowercase().contains("tailscale")
        || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_listen_only_announces_the_local_url() {
        let candidates = candidates(
            "127.0.0.1:4747".parse().unwrap(),
            Some("workstation"),
            &[("network", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)))],
        );
        assert_eq!(
            candidates,
            vec![("open", "http://127.0.0.1:4747/".to_owned())]
        );
    }

    #[test]
    fn ipv6_loopback_listen_announces_the_listen_address() {
        let candidates = candidates("[::1]:4747".parse().unwrap(), Some("workstation"), &[]);
        assert_eq!(candidates, vec![("open", "http://[::1]:4747/".to_owned())]);
    }

    #[test]
    fn specific_address_listen_only_announces_that_address() {
        let candidates = candidates(
            "192.168.1.20:4747".parse().unwrap(),
            Some("workstation"),
            &[
                ("network", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))),
                ("network", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21))),
            ],
        );
        assert_eq!(
            candidates,
            vec![("open", "http://192.168.1.20:4747/".to_owned())]
        );
    }

    #[test]
    fn all_interface_listen_announces_host_name_and_interfaces() {
        let candidates = candidates(
            "0.0.0.0:4747".parse().unwrap(),
            Some("workstation"),
            &[
                ("network", IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))),
                ("tailscale", IpAddr::V4(Ipv4Addr::new(100, 64, 1, 23))),
            ],
        );
        assert_eq!(
            candidates,
            vec![
                ("open", "http://127.0.0.1:4747/".to_owned()),
                ("hostname", "http://workstation:4747/".to_owned()),
                ("network", "http://192.168.1.20:4747/".to_owned()),
                ("tailscale", "http://100.64.1.23:4747/".to_owned()),
            ]
        );
    }

    #[test]
    fn tailscale_addresses_are_labeled_separately() {
        assert!(is_tailscale("Ethernet", Ipv4Addr::new(100, 64, 1, 2)));
        assert!(is_tailscale("Tailscale", Ipv4Addr::new(192, 168, 1, 2)));
        assert!(!is_tailscale("Ethernet", Ipv4Addr::new(192, 168, 1, 2)));
        // 100.128.0.0/10 は CGNAT の範囲外。
        assert!(!is_tailscale("Ethernet", Ipv4Addr::new(100, 128, 1, 2)));
    }
}
