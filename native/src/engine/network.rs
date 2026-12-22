//! Keep Apple framework calls off the UI and asynchronous reactor threads.
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::{
    ffi::{CStr, c_char, c_int},
    sync::atomic::{AtomicBool, Ordering},
};

unsafe extern "C" {
    fn ClubNetworkPathChanged() -> bool;
    #[cfg(not(test))]
    fn ClubNetworkLinkChanged() -> bool;
    #[cfg(not(test))]
    fn ClubPrimaryInterface() -> *mut c_char;
    fn ClubNetworkStatus(install: bool, interactive: bool) -> c_int;
    fn ClubProxyRead() -> *mut c_char;
    #[cfg(not(test))]
    fn ClubNetworkRequest(json: *const c_char, fd: *mut c_int) -> *mut c_char;
    #[cfg(not(test))]
    fn ClubNetworkSetDisconnectHandler(handler: extern "C" fn());
    #[cfg(not(test))]
    fn ClubKeepBackgroundActive(active: bool);
}

static LOST: AtomicBool = AtomicBool::new(false);

pub(super) fn path_changed() -> bool {
    // SAFETY: the process-wide monitor returns an atomic flag by value.
    unsafe { ClubNetworkPathChanged() }
}

pub(super) fn link_changed() -> bool {
    #[cfg(not(test))]
    // SAFETY: the process-wide monitor returns an atomic flag by value.
    unsafe {
        ClubNetworkLinkChanged()
    }
    #[cfg(test)]
    false
}

#[cfg(not(test))]
pub(super) fn primary_interface() -> Option<String> {
    // SAFETY: returns NULL or a caller-owned strdup allocation.
    unsafe {
        let ptr = ClubPrimaryInterface();
        if ptr.is_null() {
            return None;
        }
        let value = CStr::from_ptr(ptr).to_str().ok().map(str::to_owned);
        libc::free(ptr.cast());
        value.filter(|s| !s.is_empty())
    }
}

pub(super) fn disconnected() -> bool {
    LOST.swap(false, Ordering::AcqRel)
}

pub(super) fn set_background_active(active: bool) {
    #[cfg(not(test))]
    // SAFETY: manages a process-wide NSProcessInfo activity token on a serial queue.
    unsafe {
        ClubKeepBackgroundActive(active);
    }
    #[cfg(test)]
    let _ = active;
}

pub(super) fn authorized() -> bool {
    // SAFETY: status-only calls never register a daemon or open a panel.
    unsafe { ClubNetworkStatus(false, false) == 0 }
}

pub(super) async fn ensure_service(interactive: bool) -> Result<()> {
    let status = tokio::task::spawn_blocking(move || {
        // SAFETY: both flags are passed by value. Tests cannot change registration.
        unsafe { ClubNetworkStatus(!cfg!(test), interactive && !cfg!(test)) }
    })
    .await?;
    match status {
        0 => Ok(()),
        1 => bail!("请在系统设置 → 通用 → 登录项与扩展中允许 Clash Club 在后台运行，再重试"),
        2 => bail!("未找到签名的网络服务，请使用 Clash Club 安装包重新安装"),
        4 => bail!("当前安装包无法注册 macOS 网络服务，请使用已签名并公证的 Clash Club 安装包"),
        _ => bail!("无法注册 Clash Club 网络服务，请检查应用签名和后台项目权限"),
    }
}

fn decode(ptr: *mut c_char) -> Result<Value> {
    ensure!(!ptr.is_null(), "无法读取系统网络状态");
    // SAFETY: the Objective-C bridge returns a caller-owned strdup allocation.
    unsafe {
        let result = serde_json::from_slice(CStr::from_ptr(ptr).to_bytes());
        libc::free(ptr.cast());
        Ok(result?)
    }
}

pub(super) async fn current() -> Result<Value> {
    tokio::task::spawn_blocking(|| {
        // SAFETY: read-only, returns a fresh allocation.
        decode(unsafe { ClubProxyRead() })
    })
    .await?
}

#[cfg(not(test))]
pub(super) async fn apply(request: Value) -> Result<()> {
    extern "C" fn lost() {
        LOST.store(true, Ordering::Release);
    }
    tokio::task::spawn_blocking(move || {
        let json = std::ffi::CString::new(serde_json::to_vec(&request)?)?;
        LOST.store(false, Ordering::Release);
        // SAFETY: the callback lives for the lifetime of the app and never unwinds.
        // The request is synchronous and proxy operations cannot receive a device.
        let reply = unsafe {
            ClubNetworkSetDisconnectHandler(lost);
            decode(ClubNetworkRequest(json.as_ptr(), std::ptr::null_mut()))?
        };
        ensure!(
            reply["ok"] == true,
            "{}",
            reply["error"].as_str().unwrap_or("网络服务返回了无效响应")
        );
        Ok(())
    })
    .await?
}
