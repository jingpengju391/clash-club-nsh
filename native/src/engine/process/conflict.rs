//! The original app supervises Mihomo and relaunches it on unexpected exit.
//! Only quit it on explicit activation and when its live core owns every conflict.
use super::{Api, CoreFiles, Occupied, Port};
use crate::engine::events::CoreProgress;
use anyhow::{Context, Result, ensure};
use nsh_platform_macos::{
    objc2::{
        msg_send,
        rc::{Retained, autoreleasepool},
    },
    objc2_app_kit::NSRunningApplication,
    objc2_foundation::NSString,
};
use serde_json::Value;
use std::{path::Path, time::Duration};
use tokio::{
    net::UnixStream,
    process::Command,
    time::{Instant, sleep, timeout},
};

const QUIT_TIMEOUT: Duration = Duration::from_secs(10);
// macOS can reserve an exited privileged listener's port against a different
// uid for ~30 s (TIME_WAIT) or ~60 s (FIN_WAIT_2, possibly followed by TIME_WAIT).
const PORT_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(PartialEq, Eq)]
pub(crate) struct CoreConflict {
    app: Retained<NSRunningApplication>,
    app_pid: i32,
    core_pid: i32,
    ports: Vec<Port>,
}

fn matches_core(record: &str, parent: i32, user: u32, bundle: &Path) -> bool {
    let Some((pid, rest)) = record.trim().split_once(char::is_whitespace) else {
        return false;
    };
    let Some((uid, path)) = rest.trim_start().split_once(char::is_whitespace) else {
        return false;
    };
    let binary = Path::new(path.trim_start());
    let Some(dir) = binary.parent() else {
        return false;
    };
    let expected = bundle.join("Contents/Resources/sidecar");
    pid.parse() == Ok(parent)
        && uid.parse() == Ok(user)
        && matches!(
            binary.file_name().and_then(|n| n.to_str()),
            Some("mihomo" | "mihomo-smart" | "mihomo-alpha")
        )
        // ps can preserve /tmp while AppKit reports /private/tmp.
        && (dir == expected || dir.canonicalize().is_ok_and(|p| p == expected))
}

fn matches_ports(live: &Value, ports: &[Port]) -> bool {
    ports.iter().all(|p| {
        live["mixed-port"] == p.number
            || live["socks-port"] == p.number
            || (!p.udp && live["port"] == p.number)
    })
}

impl CoreConflict {
    pub(crate) async fn inspect(error: &anyhow::Error) -> Option<Self> {
        let ports = &error.downcast_ref::<Occupied>()?.0;
        timeout(Duration::from_secs(2), Self::identify(ports))
            .await
            .ok()?
    }

    async fn identify(ports: &[Port]) -> Option<Self> {
        let (app, pid, bundle) = autoreleasepool(|_| {
            let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(
                &NSString::from_str("party.mihomo.app"),
            );
            if apps.count() != 1 {
                return None;
            }
            let app = apps.firstObject()?;
            // SAFETY: processIdentifier returns pid_t. NSH builds objc2-app-kit
            // without the optional libc bindings for this property.
            let pid: libc::pid_t = unsafe { msg_send![&app, processIdentifier] };
            let bundle = app.bundleURL()?.to_file_path()?;
            (pid > 1 && pid as u32 != std::process::id() && !app.isTerminated())
                .then_some((app, pid, bundle))
        })?;
        // Match getMihomoIpcPath() in the original client. Stale sockets and
        // reused PIDs cannot be trusted. Verify the peer of this very request.
        // SAFETY: getuid has no preconditions.
        let uid = unsafe { libc::getuid() };
        let stream = UnixStream::connect(format!("/tmp/mihomo-party-{uid}-{pid}.sock"))
            .await
            .ok()?;
        let core_pid = stream.peer_cred().ok()?.pid()?;
        if core_pid <= 1 {
            return None;
        }
        let output = Command::new("/bin/ps")
            .args([
                "-ww",
                "-p",
                &core_pid.to_string(),
                "-o",
                "ppid=,ruid=,comm=",
            ])
            .kill_on_drop(true)
            .output()
            .await
            .ok()?;
        if !output.status.success()
            || !matches_core(std::str::from_utf8(&output.stdout).ok()?, pid, uid, &bundle)
        {
            return None;
        }
        let bytes = Api::request_on(stream, hyper::Method::GET, "/configs", None)
            .await
            .ok()?;
        let live = serde_json::from_slice(&bytes).ok()?;
        if !matches_ports(&live, ports) || app.isTerminated() {
            return None;
        }
        Some(Self {
            app,
            app_pid: pid,
            core_pid,
            ports: ports.to_vec(),
        })
    }

    fn exited(&self) -> bool {
        // AppKit caches isTerminated until the next main run loop turn.
        let gone = |pid| {
            // SAFETY: both recorded PIDs are positive. Signal zero only tests
            // for existence. EPERM is possible for the privileged core.
            (unsafe { libc::kill(pid, 0) } == -1)
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        };
        (self.app.isTerminated() || gone(self.app_pid)) && gone(self.core_pid)
    }

    pub(crate) async fn release(
        &self,
        files: &CoreFiles,
        cfg: &Value,
        mut report: impl FnMut(CoreProgress),
    ) -> Result<()> {
        // Disk staging or validation may have taken time. Re-check the exact
        // app, child process and ports immediately before requesting quit.
        let Err(error) = files.preflight(cfg, None).await else {
            return Ok(());
        };
        if Self::inspect(&error).await.as_ref() != Some(self) {
            return Err(error);
        }
        ensure!(
            autoreleasepool(|_| self.app.terminate()),
            "无法释放代理端口，请检查占用端口的应用"
        );
        report(CoreProgress::Releasing);
        timeout(QUIT_TIMEOUT, async {
            while !self.exited() {
                sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .context("释放代理端口超时，请稍后重试")?;
        wait_for_ports(files, cfg, &self.ports, PORT_TIMEOUT, report).await
    }
}

async fn wait_for_ports(
    files: &CoreFiles,
    cfg: &Value,
    confirmed: &[Port],
    limit: Duration,
    mut report: impl FnMut(CoreProgress),
) -> Result<()> {
    let start = Instant::now();
    let mut previous = None;
    while let Err(error) = files.preflight(cfg, None).await {
        let elapsed = start.elapsed();
        let Some(Occupied(ports)) = error.downcast_ref::<Occupied>() else {
            return Err(error);
        };
        // Only the previously identified TCP endpoints can be draining. Do not
        // wait out new conflicts or attempt to terminate a second process.
        if ports.iter().any(|p| p.udp || !confirmed.contains(p)) {
            return Err(error);
        }
        let port = ports[0].number;
        if elapsed >= limit {
            return Err(error.context(format!("等待端口 {port} 释放超时，请稍后重试")));
        }
        let progress = CoreProgress::WaitingPort {
            port,
            seconds: elapsed.as_secs(),
        };
        if previous != Some(progress) {
            report(progress);
            previous = Some(progress);
        }
        sleep(Duration::from_millis(250).min(limit - elapsed)).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Process;
    use super::*;
    use serde_json::json;

    fn unprivileged() -> CoreFiles {
        CoreFiles {
            binary: "mihomo-smart".into(),
            dir: Default::default(),
        }
    }

    const TCP: Port = Port {
        number: 7890,
        udp: false,
    };
    const UDP: Port = Port {
        number: 7890,
        udp: true,
    };

    #[test]
    fn match_every_port_protocol_and_the_actual_bundle() {
        let bundle = Path::new("/Applications/Clash Party.app");
        let ps =
            "  1234   501 /Applications/Clash Party.app/Contents/Resources/sidecar/mihomo-smart\n";
        assert!(matches_core(ps, 1234, 501, bundle));
        assert!(!matches_core(ps, 1245, 501, bundle));
        assert!(!matches_core(ps, 1234, 502, bundle));
        assert!(!matches_core(ps, 1234, 501, Path::new("/Elsewhere.app")));
        assert!(!matches_core(
            &ps.replace("mihomo-smart", "other"),
            1234,
            501,
            bundle
        ));
        assert!(matches_ports(&json!({"mixed-port":7890}), &[TCP, UDP]));
        assert!(!matches_ports(&json!({"port":7890}), &[TCP, UDP]));
        assert!(!matches_ports(
            &json!({"socks-port":7890}),
            &[
                TCP,
                Port {
                    number: 7891,
                    udp: false
                }
            ]
        ));
    }

    #[tokio::test]
    async fn preflight_checks_tcp_and_udp() -> Result<()> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let udp = std::net::UdpSocket::bind(addr)?;
        let cfg = json!({"mixed-port":addr.port()});
        let error = Process::preflight(&cfg, None).unwrap_err();
        assert_eq!(error.downcast_ref::<Occupied>().unwrap().0.len(), 2);
        Process::preflight(&cfg, Some(&cfg))?;
        drop((listener, udp));
        Process::preflight(&cfg, None)?;
        Ok(())
    }

    #[tokio::test]
    async fn waits_for_confirmed_tcp_port_until_reusable() -> Result<()> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let number = listener.local_addr()?.port();
        let cfg = json!({"port":number});
        let ports = [Port { number, udp: false }];
        assert!(PORT_TIMEOUT > Duration::from_secs(60));
        let files = unprivileged();
        let mut listener = Some(listener);
        let mut progress = vec![];
        wait_for_ports(&files, &cfg, &ports, Duration::from_secs(5), |phase| {
            let CoreProgress::WaitingPort { port, seconds } = phase else {
                panic!("unexpected phase: {phase:?}")
            };
            assert_eq!(port, number);
            progress.push(seconds);
            if seconds > 0 {
                listener.take();
            }
        })
        .await?;
        assert!(
            matches!(progress.as_slice(), [0, n] if *n > 0),
            "{progress:?}"
        );
        wait_for_ports(&files, &cfg, &ports, Duration::ZERO, |_| {
            panic!("free port")
        })
        .await?;
        Ok(())
    }

    #[tokio::test]
    async fn does_not_wait_on_new_conflicts_or_past_the_deadline() -> Result<()> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let number = listener.local_addr()?.port();
        let cfg = json!({"port":number});
        let ports = [Port { number, udp: false }];
        for (confirmed, limit) in [(&[][..], PORT_TIMEOUT), (&ports[..], Duration::ZERO)] {
            let error = wait_for_ports(&unprivileged(), &cfg, confirmed, limit, |_| {
                panic!("unexpected wait")
            })
            .await
            .unwrap_err();
            assert!(error.is::<Occupied>());
            assert_eq!(
                error
                    .to_string()
                    .contains(&format!("端口 {number} 释放超时")),
                limit.is_zero()
            );
        }
        let _udp = std::net::UdpSocket::bind(listener.local_addr()?)?;
        let both = [ports[0], Port { number, udp: true }];
        let error = wait_for_ports(
            &unprivileged(),
            &json!({"mixed-port":number}),
            &both,
            PORT_TIMEOUT,
            |_| panic!("UDP conflict"),
        )
        .await
        .unwrap_err();
        assert!(error.is::<Occupied>());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "read-only probe with the original macOS Clash Party listening on 7890-7892"]
    async fn inspect_running_original_without_requesting_quit() -> Result<()> {
        let cfg = json!({"mixed-port":7890,"socks-port":7891,"port":7892});
        let error = Process::preflight(&cfg, None).unwrap_err();
        let a = CoreConflict::inspect(&error).await.expect("original app");
        let b = CoreConflict::inspect(&error).await.expect("same app");
        assert!(a == b);
        assert_eq!(a.ports, error.downcast_ref::<Occupied>().unwrap().0);
        Ok(())
    }
}
