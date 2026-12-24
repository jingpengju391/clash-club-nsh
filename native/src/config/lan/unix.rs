use super::Network;
use anyhow::{Context, Result};
use ipnet::IpNet;
use std::{ffi::CStr, fs, io, net::IpAddr, ptr};

fn nameservers(contents: &str) -> impl Iterator<Item = IpAddr> + '_ {
    contents.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        if words.next()? != "nameserver" {
            return None;
        }
        words.next()?.split('%').next()?.parse().ok()
    })
}

fn interface(name: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        // Skip container bridges, tunnel interfaces and virtual Ethernet pairs.
        std::path::Path::new("/sys/class/net")
            .join(name)
            .join("device")
            .exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        name.starts_with("en") || name.starts_with("bridge")
    }
}

pub(super) fn read(net: &mut Network, protect: bool) -> Result<()> {
    if protect {
        let contents = fs::read_to_string("/etc/resolv.conf").context("无法读取系统 DNS")?;
        net.dns.extend(nameservers(&contents));
        #[cfg(target_os = "linux")]
        if net.dns.iter().any(IpAddr::is_loopback)
            && let Ok(upstream) = fs::read_to_string("/run/systemd/resolve/resolv.conf")
        {
            net.dns.extend(nameservers(&upstream));
        }
        net.dns
            .retain(|ip| !ip.is_loopback() && !ip.is_unspecified());
    }
    let mut list = ptr::null_mut();
    // SAFETY: getifaddrs owns all links, C strings and sockaddr storage until
    // freeifaddrs. Copy the address bytes before releasing the list. BSD masks
    // may omit trailing zero bytes, so read only the advertised length.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return Err(io::Error::last_os_error().into());
        }
        let mut current = list;
        while let Some(item) = current.as_ref() {
            current = item.ifa_next;
            let flags = item.ifa_flags as i32;
            if flags & libc::IFF_UP == 0
                || flags & libc::IFF_RUNNING == 0
                || flags & (libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) != 0
                || item.ifa_addr.is_null()
                || item.ifa_netmask.is_null()
                || item.ifa_name.is_null()
            {
                continue;
            }
            let family = (*item.ifa_addr).sa_family as i32;
            if !matches!(family, libc::AF_INET | libc::AF_INET6)
                || !interface(&CStr::from_ptr(item.ifa_name).to_string_lossy())
            {
                continue;
            }
            let addr = |sa: *const libc::sockaddr| -> IpAddr {
                let (offset, len) = if family == libc::AF_INET {
                    (std::mem::offset_of!(libc::sockaddr_in, sin_addr), 4)
                } else {
                    (std::mem::offset_of!(libc::sockaddr_in6, sin6_addr), 16)
                };
                #[cfg(target_os = "macos")]
                let len = len.min(((*sa).sa_len as usize).saturating_sub(offset));
                let mut bytes = [0u8; 16];
                if len > 0 {
                    ptr::copy_nonoverlapping(sa.cast::<u8>().add(offset), bytes.as_mut_ptr(), len);
                }
                if family == libc::AF_INET {
                    IpAddr::from([bytes[0], bytes[1], bytes[2], bytes[3]])
                } else {
                    IpAddr::from(bytes)
                }
            };
            if let Ok(prefix) = IpNet::with_netmask(addr(item.ifa_addr), addr(item.ifa_netmask)) {
                net.add(prefix);
            }
        }
        libc::freeifaddrs(list);
    }
    Ok(())
}

#[test]
fn parse_dns_with_scope_and_comments() {
    let dns: Vec<_> = nameservers("# nameserver 10.0.0.9\nsearch lan\n nameserver 192.168.0.1 # router\nnameserver fd00::1%en0\nnameserver bad\n").map(|ip|ip.to_string()).collect();
    assert_eq!(dns, ["192.168.0.1", "fd00::1"]);
}
