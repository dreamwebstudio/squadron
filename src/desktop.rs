//! What differs between Windows, Linux and Mac: where folders are, and how to open a window, a folder or a terminal.

use crate::quiet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The page chooses its words by this.
pub const SYSTEM: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "mac"
} else {
    "linux"
};

pub fn folder_from(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn home() -> Option<PathBuf> {
    folder_from(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// The person's own settings folder for Squadron.
pub fn settings() -> Option<PathBuf> {
    settings_of("Squadron")
}
pub fn settings_of(app: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        folder_from("APPDATA").map(|p| p.join(app))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support").join(app))
    } else {
        folder_from("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config"))).map(|p| p.join(app.to_lowercase()))
    }
}

/// One of Windows' own programs by its full path, so a file with the same name elsewhere is never started instead.
pub fn windows(program: &str) -> PathBuf {
    folder_from("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()).join(program)
}
pub const POWERSHELL: &str = r"System32\WindowsPowerShell\v1.0\powershell.exe";

/// Places in PATH like "." would find programs inside the project that happens to be open, so they are left out.
/// An app that is opened by a click gets a short PATH on Linux and Mac, without Docker or VS Code in it.
pub fn tidy_path() {
    let mut all: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|f| f.is_absolute()).collect()).unwrap_or_default();
    let more = ["/usr/local/bin", "/opt/homebrew/bin", "/snap/bin", "/Applications/Docker.app/Contents/Resources/bin", "/Applications/Visual Studio Code.app/Contents/Resources/app/bin"];
    for place in home().map(|h| h.join(".local/bin")).into_iter().chain(more.iter().map(PathBuf::from)).filter(|_| cfg!(unix)) {
        if !all.contains(&place) {
            all.push(place);
        }
    }
    if let Ok(path) = std::env::join_paths(all) {
        std::env::set_var("PATH", path);
    }
}

/// Starts a program without waiting for it. On Linux and Mac somebody has to notice when it ends.
fn start(command: &mut Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    if cfg!(unix) {
        std::thread::spawn(move || child.wait());
    }
    Ok(())
}

/// The full path of a program in one of the folders of PATH.
fn find(names: &[&str]) -> Option<PathBuf> {
    let all = std::env::var_os("PATH")?;
    let folders: Vec<PathBuf> = std::env::split_paths(&all).collect();
    names.iter().find_map(|name| folders.iter().map(|f| f.join(name)).find(|p| p.is_file()))
}

/// Browsers that can show a page as a window of its own.
fn browser() -> Option<PathBuf> {
    if cfg!(windows) {
        ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"].iter().filter_map(|place| folder_from(place)).map(|p| p.join(r"Microsoft\Edge\Application\msedge.exe")).find(|p| p.is_file())
    } else if cfg!(target_os = "macos") {
        let folders = [Some(PathBuf::from("/Applications")), home().map(|h| h.join("Applications"))];
        ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"].iter().find_map(|name| folders.iter().flatten().map(|f| f.join(format!("{name}.app/Contents/MacOS/{name}"))).find(|p| p.is_file()))
    } else {
        find(&["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "microsoft-edge-stable", "brave-browser", "brave"])
    }
}

/// Opens a page or a folder with whatever the person uses for it.
pub fn hand_over(what: &std::ffi::OsStr) -> std::io::Result<()> {
    start(quiet(if cfg!(windows) { windows("explorer.exe") } else if cfg!(target_os = "macos") { "/usr/bin/open".into() } else { "xdg-open".into() }).arg(what))
}

pub fn show(url: &str) {
    #[cfg(windows)]
    if crate::window::show(url) {
        return;
    }
    browse(url);
}

/// A browser window without tabs, or else the usual browser.
pub fn browse(url: &str) {
    let window = browser().is_some_and(|b| start(quiet_output(&mut Command::new(b)).args([&format!("--app={url}"), "--window-size=1600,960"])).is_ok());
    if !window && hand_over(url.as_ref()).is_err() {
        // The terminal may be closed by now, which is fine.
        let _ = writeln!(std::io::stderr(), "Squadron Observe is running. Open {url} in your browser.");
    }
}

/// Browsers write a lot of notes to the terminal they were started from.
fn quiet_output(command: &mut Command) -> &mut Command {
    if cfg!(unix) {
        command.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    }
    command
}

pub fn open(path: &Path, with: &str) -> Result<(), String> {
    let done = match with {
        // By name, because a Mac starts a folder that is called something.app.
        "folder" if cfg!(target_os = "macos") => start(Command::new("/usr/bin/open").args(["-a", "Finder"]).arg(path)),
        "folder" => hand_over(path.as_os_str()),
        "code" => {
            let Some(code) = find(if cfg!(windows) { &["code.cmd", "code.exe"] } else { &["code", "codium"] }) else {
                return Err("This button opens VS Code, which was not found on this PC.".into());
            };
            // Not started from inside the project, which could hold a "code" of its own.
            start(quiet(&code).arg(path).current_dir(code.parent().unwrap_or(&code)))
        }
        "terminal" if cfg!(windows) => start(Command::new(windows(r"System32\cmd.exe")).args(["/D", "/C", "start", ""]).arg(windows(POWERSHELL)).arg("-NoExit").current_dir(path)),
        "terminal" if cfg!(target_os = "macos") => start(Command::new("/usr/bin/open").args(["-a", "Terminal"]).arg(path)),
        "terminal" => {
            let Some(terminal) = find(&["x-terminal-emulator", "gnome-terminal", "kgx", "konsole", "xfce4-terminal", "kitty", "alacritty", "xterm"]) else {
                return Err("No terminal app was found on this PC.".into());
            };
            start(Command::new(terminal).current_dir(path))
        }
        _ => return Err("Unknown app".into()),
    };
    done.map_err(|e| format!("Could not open it: {e}"))
}

/// A new file that only its owner can open, whatever the folder allows.
#[cfg(unix)]
pub fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

#[cfg(windows)]
pub fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    use std::ffi::c_void;
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    #[repr(C)]
    struct Attributes {
        size: u32,
        rules: *mut c_void,
        inherit: i32,
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, rules: *mut *mut c_void, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateFileW(name: *const u16, access: u32, share: u32, attributes: *const Attributes, how: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }
    // P: nothing from the folder. FA: everything. OW: the owner of the file.
    let text: Vec<u16> = "D:P(A;;FA;;;OW)\0".encode_utf16().collect();
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut rules = std::ptr::null_mut();
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, &mut rules, std::ptr::null_mut()) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let attributes = Attributes { size: std::mem::size_of::<Attributes>() as u32, rules, inherit: 0 };
        // GENERIC_WRITE, shared with nobody, CREATE_NEW, FILE_ATTRIBUTE_NORMAL
        let file = CreateFileW(name.as_ptr(), 0x4000_0000, 0, &attributes, 1, 0x80, std::ptr::null_mut());
        let error = std::io::Error::last_os_error();
        LocalFree(rules);
        if file as isize == -1 { Err(error) } else { Ok(std::fs::File::from_raw_handle(file)) }
    }
}
