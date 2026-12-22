use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
    time::Duration,
};

use runfob_core::System;

/// Track only the active default route. Summing interfaces would also count
/// bridges and the worker side of every job's veth link.
#[derive(PartialEq, Eq)]
pub(crate) struct Link {
    interface: String,
    index: Option<u32>,
    address: Option<IpAddr>,
    gateway: IpAddr,
}

pub(crate) struct Traffic {
    link: Link,
    rx: u64,
    tx: u64,
}

#[cfg(unix)]
pub(crate) fn addresses() -> Vec<(String, IpAddr)> {
    nix::ifaddrs::getifaddrs()
        .into_iter()
        .flatten()
        .filter_map(|iface| Some((iface.interface_name, ip_address(iface.address)?)))
        .collect()
}

#[cfg(unix)]
fn ip_address(address: Option<nix::sys::socket::SockaddrStorage>) -> Option<IpAddr> {
    let addr = address?;
    addr.as_sockaddr_in()
        .map(|v| IpAddr::V4(v.ip()))
        .or_else(|| addr.as_sockaddr_in6().map(|v| IpAddr::V6(v.ip())))
}

#[cfg(all(test, unix))]
#[test]
fn interface_addresses_can_be_absent_v4_or_v6() {
    use std::net::SocketAddr;
    assert_eq!(ip_address(None), None);
    for endpoint in ["192.0.2.1:0", "[2001:db8::1]:0"] {
        let address: SocketAddr = endpoint.parse().unwrap();
        assert_eq!(ip_address(Some(address.into())), Some(address.ip()));
    }
}

#[cfg(not(unix))]
pub(crate) fn addresses() -> Vec<(String, IpAddr)> {
    Vec::new()
}

struct Route<'a> {
    interface: &'a str,
    gateway: IpAddr,
    metric: u32,
}

fn route(line: &str, ipv6: bool) -> Option<Route<'_>> {
    let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
    let (interface, gateway, flags, metric) = if ipv6 {
        let [dst, "00", _, "00", next, metric, _, _, flags, iface, ..] = fields.as_slice() else {
            return None;
        };
        if u128::from_str_radix(dst, 16).ok()? != 0 {
            return None;
        }
        let gateway = Ipv6Addr::from(u128::from_str_radix(next, 16).ok()?);
        (
            *iface,
            IpAddr::V6(gateway),
            *flags,
            u32::from_str_radix(metric, 16).ok()?,
        )
    } else {
        let [iface, "00000000", next, flags, _, _, metric, "00000000", ..] = fields.as_slice()
        else {
            return None;
        };
        // /proc/net/route prints IPv4 network bytes as a host-endian integer.
        let gateway = Ipv4Addr::from(u32::from_str_radix(next, 16).ok()?.to_ne_bytes());
        (*iface, IpAddr::V4(gateway), *flags, metric.parse().ok()?)
    };
    let flags = u32::from_str_radix(flags, 16).ok()?;
    // RTF_UP is required and RTF_REJECT must be clear. Keep sysfs paths local.
    if flags & 0x201 != 1
        || matches!(interface, "lo" | "." | "..")
        || interface.len() > 15
        || !interface.bytes().all(|c| c.is_ascii_graphic() && c != b'/')
    {
        return None;
    }
    Some(Route {
        interface,
        gateway,
        metric,
    })
}

fn uplink(root: &Path, addresses: &[(String, IpAddr)]) -> Option<Link> {
    let v4 = fs::read_to_string(root.join("proc/net/route")).unwrap_or_default();
    let v6 = fs::read_to_string(root.join("proc/net/ipv6_route")).unwrap_or_default();
    let (route, address) = v4
        .lines()
        .filter_map(|line| route(line, false))
        .chain(v6.lines().filter_map(|line| route(line, true)))
        .map(|route| {
            let address = addresses
                .iter()
                .find(|(name, ip)| {
                    name == route.interface
                        && ip.is_ipv4() == route.gateway.is_ipv4()
                        && !ip.is_unspecified()
                        && !ip.is_loopback()
                        && !matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local())
                })
                .map(|(_, ip)| *ip);
            (route, address)
        })
        .min_by_key(|(r, addr)| (addr.is_none(), r.gateway.is_ipv6(), r.metric))?;
    let index = fs::read_to_string(
        root.join("sys/class/net")
            .join(route.interface)
            .join("ifindex"),
    )
    .ok()
    .and_then(|s| s.trim().parse().ok());
    Some(Link {
        interface: route.interface.to_string(),
        index,
        address,
        gateway: route.gateway,
    })
}

fn bytes_per_second(now: u64, previous: u64, elapsed: Duration) -> Option<u64> {
    let bytes = u128::from(now.checked_sub(previous)?);
    let rate = (bytes * 1_000_000_000).checked_div(elapsed.as_nanos())?;
    u64::try_from(rate).ok()
}

pub(crate) fn observe(
    root: &Path,
    addresses: &[(String, IpAddr)],
    system: &mut System,
    previous: Option<&Traffic>,
    elapsed: Duration,
) -> Option<Traffic> {
    let link = uplink(root, addresses)?;
    system.interface.clone_from(&link.interface);
    if let Some(ip) = link.address {
        system.address = ip.to_string();
    }
    if !link.gateway.is_unspecified() {
        system.gateway = link.gateway.to_string();
    }
    let devices = fs::read_to_string(root.join("proc/net/dev")).ok()?;
    let (rx, tx) = devices.lines().find_map(|line| {
        let (name, data) = line.rsplit_once(':')?;
        if name.trim() != link.interface {
            return None;
        }
        let mut counters = data.split_ascii_whitespace();
        Some((
            counters.next()?.parse().ok()?,
            counters.nth(7)?.parse().ok()?,
        ))
    })?;
    if let Some(last) = previous.filter(|old| old.link == link) {
        system.rx_bps = bytes_per_second(rx, last.rx, elapsed);
        system.tx_bps = bytes_per_second(tx, last.tx, elapsed);
    }
    Some(Traffic { link, rx, tx })
}
