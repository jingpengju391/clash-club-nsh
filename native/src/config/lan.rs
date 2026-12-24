//! Derive TUN exclusions from the active network. Only the compiled document
//! contains these routes, so a Wi-Fi change never edits a subscription or YAML override.
use super::array;
use anyhow::{Context, Result};
use ipnet::IpNet;
use serde_json::{Value, json};
use std::net::IpAddr;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub(crate) const AUTO: &str = "autoBypassLan";
pub(crate) const EXTEND: &str = "bypassLanPrivateRange";
pub(crate) const DNS: &str = "preserveLanDns";
const EXCLUDE: &str = "route-exclude-address";

#[derive(Default, Debug, PartialEq, Eq)]
struct Network {
    subnets: Vec<IpNet>,
    dns: Vec<IpAddr>,
}

impl Network {
    fn add(&mut self, net: IpNet) {
        // Never allow a broad interface mask to bypass public addresses.
        let private = |ip: IpAddr| match ip {
            IpAddr::V4(v) => v.is_private(),
            IpAddr::V6(v) => v.is_unique_local(),
        };
        if private(net.network())
            && private(net.broadcast())
            && net.prefix_len() < net.max_prefix_len()
        {
            self.subnets.push(net.trunc());
        }
    }

    fn read(protect: bool) -> Result<Self> {
        let mut net = Self::default();
        #[cfg(unix)]
        unix::read(&mut net, protect)?;
        #[cfg(windows)]
        windows::read(&mut net, protect)?;
        net.subnets = IpNet::aggregate(&net.subnets);
        net.dns.sort_unstable();
        net.dns.dedup();
        Ok(net)
    }

    fn apply(&self, cfg: &mut Value, extend: bool) {
        let mut protected: Vec<IpNet> = self.dns.iter().copied().map(IpNet::from).collect();
        if cfg["mesh"]["tailscale"]["enable"] == true {
            let rules = array(cfg, "rules").iter().chain(
                cfg["sub-rules"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                    .filter_map(Value::as_array)
                    .flatten(),
            );
            protected.extend(rules.filter_map(|rule| {
                let mut parts = rule.as_str()?.split(',').map(str::trim);
                if !matches!(parts.next()?, "IP-CIDR" | "IP-CIDR6") {
                    return None;
                }
                let cidr = parts.next()?;
                (parts.next()? == "TAILSCALE")
                    .then(|| cidr.parse::<IpNet>().ok())
                    .flatten()
            }));
        }
        let tun = &mut cfg["tun"];
        let mut exclude = self.subnets.clone();
        if extend {
            // Only extend the family actually present on a connected interface.
            // In particular, Wi-Fi on 192.168.x must not bypass a remote 10.x VPN.
            for range in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"] {
                let range: IpNet = range.parse().unwrap();
                if self.subnets.iter().any(|n| range.contains(n)) {
                    exclude.push(range);
                }
            }
        }
        // Concord unions the old family-specific fields with the new list.
        // Keep unrecognized values in place for the core's own validation.
        for key in [
            EXCLUDE,
            "inet4-route-exclude-address",
            "inet6-route-exclude-address",
        ] {
            let Some(items) = tun.get_mut(key).and_then(Value::as_array_mut) else {
                continue;
            };
            items.retain(|item| {
                let Some(s) = item.as_str().map(str::trim) else {
                    return true;
                };
                let Ok(net) = s
                    .parse::<IpNet>()
                    .or_else(|_| s.parse::<IpAddr>().map(IpNet::from))
                else {
                    return true;
                };
                if (key.starts_with("inet4") && net.addr().is_ipv6())
                    || (key.starts_with("inet6") && net.addr().is_ipv4())
                {
                    return true;
                }
                exclude.push(net);
                false
            });
        }
        let mut routes = Vec::new();
        let protected = IpNet::aggregate(&protected);
        for net in IpNet::aggregate(&exclude) {
            subtract(net, &protected, &mut routes);
        }
        if tun[EXCLUDE].is_null() {
            tun[EXCLUDE] = json!([]);
        }
        if let Some(items) = tun[EXCLUDE].as_array_mut() {
            items.extend(routes.into_iter().map(|n| Value::String(n.to_string())));
        }
    }
}

// Both lists are canonical CIDRs. Only split prefixes containing a protected
// destination. This works for IPv6 without enumerating addresses.
fn subtract(net: IpNet, keep: &[IpNet], out: &mut Vec<IpNet>) {
    let start = keep.partition_point(|n| n.broadcast() < net.network());
    let keep = &keep[start..];
    let Some(first) = keep.first().filter(|n| n.network() <= net.broadcast()) else {
        out.push(net);
        return;
    };
    if first.contains(&net) {
        return;
    }
    for child in net.subnets(net.prefix_len() + 1).expect("strict subnet") {
        subtract(child, keep, out);
    }
}

pub(crate) struct Watch {
    active: Network,
    protect: bool,
}

impl Watch {
    pub(crate) fn configure(cfg: &mut Value, app: &Value) -> Result<Option<Self>> {
        if app[AUTO] != true || cfg["tun"]["enable"] != true || cfg["tun"]["auto-route"] != true {
            return Ok(None);
        }
        let protect = app[DNS] != false
            && cfg["dns"]["enable"] == true
            && !array(&cfg["tun"], "dns-hijack").is_empty();
        let active = Network::read(protect).context("无法读取局域网配置")?;
        active.apply(cfg, app[EXTEND] == true);
        Ok(Some(Self { active, protect }))
    }

    pub(crate) fn changed(&self) -> Result<bool> {
        // A successful reload replaces the watch. Failed reloads remain retryable.
        Ok(Network::read(self.protect).context("无法刷新局域网配置")? != self.active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(subnet: &str, servers: &[&str]) -> Network {
        let mut net = Network::default();
        net.add(subnet.parse().unwrap());
        net.dns = servers.iter().map(|s| s.parse().unwrap()).collect();
        net
    }

    fn excluded(cfg: &Value, addr: &str) -> bool {
        let ip: IpAddr = addr.parse().unwrap();
        array(&cfg["tun"], EXCLUDE)
            .iter()
            .filter_map(|v| v.as_str()?.parse::<IpNet>().ok())
            .any(|n| n.contains(&ip))
    }

    #[test]
    fn direct_lan_and_dns_survive_broad_and_legacy_exclusions() {
        let net = network("192.168.1.212/24", &["192.168.1.1", "192.168.1.254"]);
        let mut cfg = json!({"tun":{
            "route-exclude-address":["192.168.0.0/16","192.168.1.1/32","203.0.113.1/32"],
            "inet4-route-exclude-address":["192.168.1.0/24"]
        }});
        net.apply(&mut cfg, false);
        for n in 0..=255 {
            assert_eq!(
                excluded(&cfg, &format!("192.168.1.{n}")),
                !matches!(n, 1 | 254)
            );
        }
        assert!(excluded(&cfg, "192.168.10.1"));
        assert!(excluded(&cfg, "203.0.113.1"));
        assert!(!excluded(&cfg, "8.8.8.8"));
        assert_eq!(cfg["tun"]["inet4-route-exclude-address"], json!([]));
    }

    #[test]
    fn only_private_connected_ranges_and_no_tailscale_interception() {
        let mut net = network("10.1.2.5/24", &["fd00::1"]);
        for address in [
            "fd00::1234/64",
            "2001:db8::1/64",
            "192.168.0.1/8",
            "198.18.0.1/30",
            "127.0.0.1/8",
        ] {
            net.add(address.parse().unwrap());
        }
        assert_eq!(net.subnets.len(), 2);
        let mut cfg = json!({"tun":{},"mesh":{"tailscale":{"enable":true}},
            "rules":["IP-CIDR,10.1.2.64/26,TAILSCALE,no-resolve"],
            "sub-rules":{"test":["IP-CIDR6,fd00::8/125,TAILSCALE"]}});
        net.apply(&mut cfg, false);
        assert!(excluded(&cfg, "10.1.2.63"));
        assert!(!excluded(&cfg, "10.1.2.64"));
        assert!(excluded(&cfg, "10.1.2.128"));
        assert!(!excluded(&cfg, "10.1.3.1"));
        assert!(!excluded(&cfg, "fd00::1"));
        assert!(excluded(&cfg, "fd00::2"));
        assert!(!excluded(&cfg, "fd00::a"));
        assert!(excluded(&cfg, "fd00::10"));
    }

    #[test]
    fn optional_private_range_reaches_routed_peers_and_keeps_dns_and_mesh() {
        let home = network("192.168.1.212/24", &["192.168.1.1"]);
        let mut cfg = json!({"tun":{}, "mesh":{"tailscale":{"enable":true}},
            "rules":["IP-CIDR,192.168.9.0/24,TAILSCALE,no-resolve"]});
        home.apply(&mut cfg, false);
        assert!(excluded(&cfg, "192.168.1.133"));
        assert!(!excluded(&cfg, "192.168.2.133"));
        home.apply(&mut cfg, true);
        assert!(excluded(&cfg, "192.168.2.133"));
        assert!(!excluded(&cfg, "192.168.1.1"));
        assert!(!excluded(&cfg, "192.168.9.3"));
        assert!(!excluded(&cfg, "10.5.0.3"));
        assert!(!excluded(&cfg, "172.18.1.1"));
    }

    #[test]
    fn changing_only_the_host_ip_keeps_routes_but_new_dns_requires_refresh() {
        let home = network("192.168.1.212/24", &["192.168.1.1"]);
        assert_eq!(home, network("192.168.1.52/24", &["192.168.1.1"]));
        assert_ne!(home, network("192.168.1.212/24", &["192.168.1.254"]));
        assert_ne!(home, network("10.1.2.5/24", &["10.1.2.254"]));
    }

    #[test]
    fn switches_preserve_manual_configuration_when_inactive() -> Result<()> {
        let mut cfg = json!({"tun":{"enable":true,"auto-route":true,"dns-hijack":["any:53"],
            "route-exclude-address":["10.0.0.0/8"]},"dns":{"enable":true}});
        let old = cfg.clone();
        assert!(Watch::configure(&mut cfg, &json!({}))?.is_none());
        assert_eq!(cfg, old);
        let app = json!({(AUTO):true,(DNS):false});
        for key in ["enable", "auto-route"] {
            cfg["tun"][key] = json!(false);
            assert!(Watch::configure(&mut cfg, &app)?.is_none());
            cfg["tun"][key] = json!(true);
        }
        assert!(!Watch::configure(&mut cfg, &app)?.unwrap().protect);
        cfg["tun"]["dns-hijack"] = json!([]);
        assert!(
            !Watch::configure(&mut cfg, &json!({(AUTO):true}))?
                .unwrap()
                .protect
        );
        Ok(())
    }
}
