use std::{ffi::c_void, io, ptr};
use tokio::sync::Notify;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW,
    NotifyUnicastIpAddressChange,
};

// One desktop service per process. No pointer into the service crosses the FFI.
static CHANGED: Notify = Notify::const_new();

unsafe extern "system" fn notify(
    _: *const c_void,
    _: *const MIB_UNICASTIPADDRESS_ROW,
    _: MIB_NOTIFICATION_TYPE,
) {
    CHANGED.notify_one();
}

pub(super) struct Source(usize);

impl Source {
    pub(super) fn open() -> io::Result<Self> {
        let mut handle = ptr::null_mut();
        // SAFETY: the callback is static and the out parameter lives through registration.
        let rc = unsafe {
            NotifyUnicastIpAddressChange(0, Some(notify), ptr::null(), false, &mut handle)
        };
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        Ok(Self(handle as usize))
    }

    pub(super) async fn wait(&mut self) -> io::Result<()> {
        CHANGED.notified().await;
        Ok(())
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner of the successful registration.
        unsafe {
            CancelMibChangeNotify2(self.0 as *mut c_void);
        }
    }
}
