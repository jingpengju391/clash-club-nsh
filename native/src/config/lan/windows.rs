use super::Network;
use anyhow::{Result, ensure};
use ipnet::IpNet;
use std::{io, net::IpAddr, ptr};
use windows_sys::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, NO_ERROR},
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS},
};

pub(super) fn read(net: &mut Network, protect: bool) -> Result<()> {
    let mut size = 15 * 1024u32;
    let mut storage = Vec::<u64>::new();
    loop {
        ensure!(size <= 16 * 1024 * 1024, "网卡信息过大");
        storage.resize((size as usize).div_ceil(8), 0);
        let head = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: the aligned buffer is valid for size bytes. All addresses and
        // list nodes are read only after success, before the buffer is dropped.
        unsafe {
            let result = GetAdaptersAddresses(
                0,
                GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                ptr::null(),
                head,
                &mut size,
            );
            match result {
                ERROR_BUFFER_OVERFLOW => continue,
                ERROR_NO_DATA => return Ok(()),
                NO_ERROR => (),
                code => return Err(io::Error::from_raw_os_error(code as i32).into()),
            }
            let address = |s: SOCKET_ADDRESS| -> Option<IpAddr> {
                match s.lpSockaddr.as_ref()?.sa_family {
                    AF_INET if s.iSockaddrLength as usize >= size_of::<SOCKADDR_IN>() => {
                        Some(IpAddr::from(
                            (*s.lpSockaddr.cast::<SOCKADDR_IN>())
                                .sin_addr
                                .S_un
                                .S_addr
                                .to_ne_bytes(),
                        ))
                    }
                    AF_INET6 if s.iSockaddrLength as usize >= size_of::<SOCKADDR_IN6>() => Some(
                        IpAddr::from((*s.lpSockaddr.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte),
                    ),
                    _ => None,
                }
            };
            let mut current = head;
            while let Some(adapter) = current.as_ref() {
                current = adapter.Next;
                if adapter.OperStatus != IfOperStatusUp
                    || !matches!(adapter.IfType, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
                {
                    continue;
                }
                let mut ip = adapter.FirstUnicastAddress;
                while let Some(item) = ip.as_ref() {
                    ip = item.Next;
                    if let Some(addr) = address(item.Address)
                        && let Ok(prefix) = IpNet::new(addr, item.OnLinkPrefixLength)
                    {
                        net.add(prefix);
                    }
                }
                if protect {
                    let mut dns = adapter.FirstDnsServerAddress;
                    while let Some(item) = dns.as_ref() {
                        dns = item.Next;
                        if let Some(server) = address(item.Address) {
                            net.dns.push(server);
                        }
                    }
                }
            }
        }
        return Ok(());
    }
}
