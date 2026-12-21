#[cfg(windows)]
use windows::Win32::Foundation::HWND;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ForegroundWindowSnapshot {
    hwnd: isize,
    pid: u32,
}

impl ForegroundWindowSnapshot {
    pub(crate) fn capture() -> Option<Self> {
        #[cfg(windows)]
        {
            windows_impl::capture()
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    #[cfg(windows)]
    pub(crate) fn hwnd(self) -> HWND {
        HWND(self.hwnd as *mut std::ffi::c_void)
    }

    #[cfg(windows)]
    pub(crate) fn pid(self) -> u32 {
        self.pid
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::ForegroundWindowSnapshot;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    pub(super) fn capture() -> Option<ForegroundWindowSnapshot> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            Some(ForegroundWindowSnapshot {
                hwnd: hwnd.0 as isize,
                pid,
            })
        }
    }
}
