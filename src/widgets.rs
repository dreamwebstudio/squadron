//! The desktop widgets, on Windows only. They are a small program of their own (the `widgets` folder), carried inside
//! this one. Turning them on in Settings puts that program next to Squadron and starts it.

#[cfg(windows)]
use serde_json::json;
use serde_json::Value;

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::time::Duration;

    /// Empty if this Squadron was built without them.
    const PROGRAM: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/widgets.exe"));

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
        fn SetEvent(event: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub fn have() -> bool {
        !PROGRAM.is_empty()
    }

    /// The widgets hold a named signal for as long as they run. Raising it ends them.
    fn signal(end: bool) -> bool {
        let name = format!("SquadronWidgets{}", std::env::var("SQUADRON_PORT").unwrap_or_default());
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // EVENT_MODIFY_STATE
        let event = unsafe { OpenEventW(2, 0, name.as_ptr()) };
        if event.is_null() {
            return false;
        }
        unsafe {
            if end {
                SetEvent(event);
            }
            CloseHandle(event);
        }
        true
    }

    pub fn on() -> bool {
        signal(false)
    }

    pub fn place() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|me| me.with_file_name("Squadron Widgets.exe"))
    }

    fn wait(on: bool) -> bool {
        (0..50).any(|_| {
            let there = self::on() == on;
            if !there {
                std::thread::sleep(Duration::from_millis(100));
            }
            there
        })
    }

    /// Windows holds on to the file of a program for a moment after it ended.
    fn again(mut what: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
        for _ in 0..30 {
            if what().is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        what()
    }

    pub fn start() -> std::io::Result<()> {
        let program = place().ok_or(std::io::ErrorKind::NotFound)?;
        if std::fs::read(&program).map_or(true, |old| old != PROGRAM) {
            again(|| std::fs::write(&program, PROGRAM))?;
        }
        std::process::Command::new(&program).current_dir(program.parent().unwrap_or(&program)).env_remove("SQUADRON_NO_WINDOW").spawn()?;
        if wait(true) { Ok(()) } else { Err(std::io::Error::other("they did not start")) }
    }

    pub fn stop() -> bool {
        signal(true);
        wait(false)
    }

    /// After an update, widgets that were put there before become the new ones too.
    pub fn refresh() {
        let Some(program) = place().filter(|_| have()) else { return };
        if std::fs::read(&program).map_or(true, |old| old == PROGRAM) {
            return;
        }
        let was = on();
        if stop() && again(|| std::fs::write(&program, PROGRAM)).is_ok() && was {
            let _ = start();
        }
    }

    #[cfg(feature = "share")]
    pub fn remove(program: &std::path::Path) {
        stop();
        if program.exists() {
            let _ = again(|| std::fs::remove_file(program));
        }
    }
}

#[cfg(windows)]
pub use system::refresh;
#[cfg(all(windows, feature = "share"))]
pub use system::remove;

/// Whether they are on the desktop now, or null where there are none.
#[cfg(windows)]
pub fn read() -> Value {
    if system::have() { json!(system::on()) } else { Value::Null }
}

#[cfg(windows)]
pub fn set(input: &Value) -> Result<Value, String> {
    let on = input["on"].as_bool().ok_or("Say on or off.")?;
    if !system::have() {
        return Err("This Squadron was built without the widgets.".into());
    }
    if on && !system::on() {
        system::start().map_err(|e| format!("Could not start the widgets: {e}"))?;
    } else if !on && !system::stop() {
        return Err("The widgets did not close. Right-click one and choose Quit the widgets.".into());
    }
    Ok(json!({ "on": system::on() }))
}

#[cfg(not(windows))]
pub fn read() -> Value {
    Value::Null
}

#[cfg(not(windows))]
pub fn set(_: &Value) -> Result<Value, String> {
    Err("The widgets are for Windows.".into())
}
