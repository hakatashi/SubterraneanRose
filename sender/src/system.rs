//! The parts that need Windows. On other systems, they only exist so that the rest can be built and tested.

#[cfg(windows)]
mod windows {
    use std::ptr::{null, null_mut};
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// A process that may have ended already. The handle stays open as long as this program runs.
    pub struct Process(HANDLE);

    impl Process {
        pub fn open(id: u32) -> Self {
            // SAFETY: Takes no pointers. A failure returns null.
            Self(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, id) })
        }

        /// Waits for the given time at most, and returns whether the process has ended.
        pub fn ended(&self, wait: Duration) -> bool {
            let wait = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX - 1);
            // SAFETY: The handle is valid, because it is never closed.
            self.0.is_null() || unsafe { WaitForSingleObject(self.0, wait) } != WAIT_TIMEOUT
        }
    }

    pub fn open_in_browser(url: &str) {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (verb, url) = (wide("open"), wide(url));
        // SAFETY: Both strings end with a zero and live until the call returns.
        unsafe {
            ShellExecuteW(
                null_mut(),
                verb.as_ptr(),
                url.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
    }

    pub fn locale() -> &'static str {
        // SAFETY: Takes nothing and cannot fail. The lower 10 bits are the language without its region.
        match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
            0x11 => "ja",
            0x04 => "zh-Hans",
            _ => "en",
        }
    }
}

#[cfg(not(windows))]
mod other {
    use std::time::Duration;

    pub struct Process;

    impl Process {
        pub fn open(_id: u32) -> Self {
            Self
        }

        pub fn ended(&self, _wait: Duration) -> bool {
            true
        }
    }

    pub fn open_in_browser(_url: &str) {}

    pub fn locale() -> &'static str {
        "en"
    }
}

#[cfg(not(windows))]
pub use other::*;
#[cfg(windows)]
pub use windows::*;
