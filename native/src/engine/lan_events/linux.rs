use std::{
    ffi::CStr,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};
use tokio::io::unix::AsyncFd;

type Listener = AsyncFd<OwnedFd>;

pub(super) struct Source {
    link: Listener,
    resolver: Listener,
}

impl Source {
    pub(super) fn open() -> io::Result<Self> {
        // SAFETY: create and bind a receive-only routing notification socket.
        // OwnedFd closes it on every error path and when TUN stops.
        let link = unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                libc::NETLINK_ROUTE,
            );
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            let socket = OwnedFd::from_raw_fd(fd);
            let mut addr: libc::sockaddr_nl = std::mem::zeroed();
            addr.nl_family = libc::AF_NETLINK as _;
            addr.nl_groups =
                (libc::RTMGRP_LINK | libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV6_IFADDR) as _;
            if libc::bind(fd, (&raw const addr).cast(), size_of_val(&addr) as _) != 0 {
                return Err(io::Error::last_os_error());
            }
            AsyncFd::register_with_interest(socket, tokio::io::Interest::READABLE)?
        };
        Ok(Self {
            link,
            resolver: resolver(c"/etc/resolv.conf")?,
        })
    }

    pub(super) async fn wait(&mut self) -> io::Result<()> {
        tokio::select! {
            result = receive(&self.link) => result,
            result = receive(&self.resolver) => {
                result?;
                // NetworkManager may replace the inode rather than write in place.
                self.resolver = resolver(c"/etc/resolv.conf")?;
                Ok(())
            }
        }
    }
}

fn resolver(path: &CStr) -> io::Result<Listener> {
    // SAFETY: CStr paths are terminated. All watches belong to this descriptor.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let file = OwnedFd::from_raw_fd(fd);
        let mask =
            libc::IN_CLOSE_WRITE | libc::IN_ATTRIB | libc::IN_MOVE_SELF | libc::IN_DELETE_SELF;
        if libc::inotify_add_watch(fd, path.as_ptr(), mask) < 0 {
            return Err(io::Error::last_os_error());
        }
        // Optional when the host does not run systemd-resolved.
        libc::inotify_add_watch(fd, c"/run/systemd/resolve/resolv.conf".as_ptr(), mask);
        Ok(AsyncFd::register_with_interest(
            file,
            tokio::io::Interest::READABLE,
        )?)
    }
}

async fn receive(listener: &Listener) -> io::Result<()> {
    loop {
        let mut ready = listener.readable().await?;
        let result = ready.try_io(|fd| {
            // Only a wake-up is needed. Read the authoritative state after DHCP settles.
            let mut buf = [0u8; 4096];
            // SAFETY: the descriptor remains owned by the listener for this read.
            let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
        if let Ok(result) = result {
            return result;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::CString, fs, time::Duration};
    use tokio::time::timeout;

    #[tokio::test]
    async fn wake_on_dns_write_and_atomic_replacement() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("resolv.conf");
        let cpath = CString::new(path.as_os_str().as_encoded_bytes())?;
        fs::write(&path, "nameserver 192.168.1.1")?;
        let fd = resolver(&cpath)?;
        let next = dir.path().join("next");
        fs::write(&next, "nameserver 10.0.0.1")?;
        fs::rename(&next, &path)?;
        timeout(Duration::from_secs(2), receive(&fd)).await??;
        let replacement = resolver(&cpath)?;
        fs::write(&path, "nameserver 10.0.0.254")?;
        timeout(Duration::from_secs(2), receive(&replacement)).await??;
        Ok(())
    }

    #[tokio::test]
    async fn one_refresh_per_burst_and_none_when_idle() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("change");
        fs::write(&path, "")?;
        let cpath = CString::new(path.as_os_str().as_encoded_bytes())?;
        let mut events = super::super::Events {
            source: Some(Source {
                link: resolver(&cpath)?,
                resolver: resolver(&cpath)?,
            }),
            deadline: None,
        };
        fs::write(&path, "first")?;
        // Simulate cancellation by another service message mid-debounce.
        assert!(
            timeout(Duration::from_millis(80), events.next())
                .await
                .is_err()
        );
        assert!(events.deadline.is_some());
        fs::write(&path, "second")?;
        timeout(Duration::from_secs(2), events.next()).await?;
        assert!(events.deadline.is_none());
        assert!(
            timeout(Duration::from_millis(80), events.next())
                .await
                .is_err()
        );
        Ok(())
    }
}
