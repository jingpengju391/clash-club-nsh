use anyhow::{Result, anyhow};
use nsh_core::element::desktop::set_launch_at_login;

pub(crate) struct Launch {
    pub show_window: bool,
    pub start_core: bool,
    pub system_proxy: bool,
    pub tun: Option<bool>,
}

impl Launch {
    pub fn plan(app: &serde_json::Value, login: bool) -> Self {
        let system_proxy = if login {
            app["loginSystemProxy"] == true
        } else {
            app["sysProxy"]["enable"] == true
        };
        let tun = login.then_some(app["loginTun"] == true);
        Self {
            show_window: !login || app["silentStart"] != true,
            start_core: app["autoStartCore"] == true
                || (login && (system_proxy || tun == Some(true))),
            system_proxy,
            tun,
        }
    }
}

#[cfg(not(target_os = "macos"))]
const LOGIN_ARG: &str = "--launch-at-login";

#[cfg(not(target_os = "macos"))]
pub(crate) fn launched_at_login() -> bool {
    std::env::args_os().skip(1).any(|arg| arg == LOGIN_ARG)
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn ClubObserveLogin();
    fn ClubLaunchedAtLogin() -> bool;
}

#[cfg(target_os = "macos")]
pub fn observe_login() {
    unsafe { ClubObserveLogin() }
}

#[cfg(target_os = "macos")]
pub(crate) fn launched_at_login() -> bool {
    unsafe { ClubLaunchedAtLogin() }
}

pub(crate) async fn set_enabled(enabled: bool) -> Result<()> {
    set_launch_at_login(enabled)
        .await
        .map_err(|error| anyhow!("{error}"))?;
    #[cfg(not(target_os = "macos"))]
    if enabled && let Err(error) = mark_login_command() {
        let _ = set_launch_at_login(false).await;
        return Err(error);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn mark_login_command() -> Result<()> {
    let path = gio::glib::user_config_dir().join("autostart/clash.club.desktop");
    let entry = crate::storage::read_text(&path)?;
    let marked = mark_desktop_entry(&entry)?;
    crate::storage::atomic_write(&path, marked.as_bytes())
}

#[cfg(target_os = "linux")]
fn mark_desktop_entry(entry: &str) -> Result<String> {
    let (_, tail) = entry
        .split_once("\nExec=")
        .ok_or_else(|| anyhow!("登录项缺少启动命令"))?;
    let command = tail
        .lines()
        .next()
        .filter(|line| !line.is_empty())
        .ok_or_else(|| anyhow!("登录项启动命令为空"))?;
    if command.ends_with(&format!(" {LOGIN_ARG}")) {
        return Ok(entry.to_owned());
    }
    let mut marked = entry.to_owned();
    let end = entry.len() - tail.len() + command.len();
    marked.insert_str(end, &format!(" {LOGIN_ARG}"));
    Ok(marked)
}

#[cfg(target_os = "windows")]
fn mark_login_command() -> Result<()> {
    let key = windows_registry::CURRENT_USER
        .options()
        .read()
        .write()
        .open(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
    let id = "org.clash.club";
    let exe = nsh_core::restart::program_path()?;
    let command = format!("\"{}\"", exe.display());
    anyhow::ensure!(key.get_string(id)? == command, "登录项已改变");
    let marked = format!("{command} {LOGIN_ARG}");
    anyhow::ensure!(marked.encode_utf16().count() <= 260, "登录项路径过长");
    key.set_string(id, marked)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn login_switches_are_independent_of_manual_start() {
        for proxy in [true, false] {
            for tun in [true, false] {
                let app = json!({
                    "autoStartCore":false, "silentStart":true,
                    "loginSystemProxy":proxy, "loginTun":tun,
                    "sysProxy":{"enable":!proxy}
                });
                let login = Launch::plan(&app, true);
                assert!(!login.show_window);
                assert_eq!(login.start_core, proxy || tun);
                assert_eq!(login.system_proxy, proxy);
                assert_eq!(login.tun, Some(tun));
                let manual = Launch::plan(&app, false);
                assert!(manual.show_window);
                assert!(!manual.start_core);
                assert_eq!(manual.system_proxy, !proxy);
                assert_eq!(manual.tun, None);
            }
        }
    }

    #[test]
    fn login_defaults_show_the_window_without_network_takeover() {
        let launch = Launch::plan(
            &json!({"autoStartCore":true,"sysProxy":{"enable":true}}),
            true,
        );
        assert!(launch.show_window && launch.start_core);
        assert!(!launch.system_proxy);
        assert_eq!(launch.tun, Some(false));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn login_marker_preserves_quoted_desktop_command() -> Result<()> {
        let entry = "[Desktop Entry]\nExec=\"/opt/Clash Club/app\"\nTryExec=/opt/Clash Club/app\n";
        let marked = mark_desktop_entry(entry)?;
        assert_eq!(
            marked,
            "[Desktop Entry]\nExec=\"/opt/Clash Club/app\" --launch-at-login\nTryExec=/opt/Clash Club/app\n"
        );
        assert_eq!(mark_desktop_entry(&marked)?, marked);
        assert!(mark_desktop_entry("[Desktop Entry]\nTryExec=app").is_err());
        Ok(())
    }
}
