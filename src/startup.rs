//! Opening by itself after the person signs in, on Windows only. Windows keeps the list, so its own Settings and
//! Task Manager show the app there too, and can turn it off.

#[cfg(windows)]
mod system {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ};

    const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// What the person turned off in Task Manager stays in the list, and gets a mark here.
    const MARKS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    /// A test copy, with a port of its own, has an entry of its own.
    fn name() -> HSTRING {
        HSTRING::from(match std::env::var("SQUADRON_PORT") {
            Ok(port) => format!("Squadron Observe {port}"),
            Err(_) => "Squadron Observe".into(),
        })
    }

    /// Opens its window behind what the person is doing.
    fn line() -> Option<String> {
        Some(format!("\"{}\" --along", std::env::current_exe().ok()?.display()))
    }

    fn noted() -> Option<String> {
        let mut text = [0u16; 1200];
        let mut size = std::mem::size_of_val(&text) as u32;
        let got = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(LIST), &name(), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size)) };
        got.is_ok().then(|| String::from_utf16_lossy(&text).trim_end_matches('\0').to_string())
    }

    fn turned_off() -> bool {
        let mut mark = [0u8; 64];
        let mut size = mark.len() as u32;
        let got = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(MARKS), &name(), RRF_RT_REG_BINARY, None, Some(mark.as_mut_ptr().cast()), Some(&mut size)) };
        // An odd number is off.
        got.is_ok() && mark[0] & 1 == 1
    }

    pub fn on() -> bool {
        noted().is_some() && !turned_off()
    }

    fn write() -> bool {
        let Some(line) = line() else { return false };
        let wide: Vec<u16> = line.encode_utf16().chain([0]).collect();
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(LIST), &name(), REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) }.is_ok()
    }

    pub fn set(on: bool) -> bool {
        let clear = |list: &str| unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(list), PCWSTR(name().as_ptr())) };
        let _ = clear(MARKS);
        if on {
            return write();
        }
        let _ = clear(LIST);
        noted().is_none()
    }

    /// The app may stand somewhere else since the last time.
    pub fn refresh() {
        if noted().is_some_and(|old| Some(old) != line()) {
            write();
        }
    }
}

#[cfg(windows)]
pub use system::refresh;
#[cfg(all(windows, feature = "share"))]
pub use system::set;

/// Nothing where this app can't do it.
pub fn on() -> Option<bool> {
    #[cfg(windows)]
    return Some(system::on());
    #[cfg(not(windows))]
    None
}

pub fn change(on: bool) -> Result<serde_json::Value, String> {
    #[cfg(windows)]
    if system::set(on) {
        return Ok(serde_json::json!({ "on": system::on() }));
    }
    Err(if on { "Windows did not add it." } else { "Windows did not take it off the list." }.into())
}
