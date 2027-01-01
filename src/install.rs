//! Opening the downloaded file is the whole installation: it puts itself in the person's own programs folder,
//! adds it to the menu of apps, and opens from there. No administrator rights are needed.
//! Opening a newer download replaces the older app and keeps the settings. A Mac does this by itself.

use crate::{connect, desktop, setup};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[cfg(windows)]
mod system {
    use crate::{desktop::folder_from, quiet};
    use std::ffi::c_void;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};

    /// Makes or removes what Windows shows. SQUADRON_LINKS puts the shortcuts in another folder, for tests.
    const LINKS: &str = r#"$ErrorActionPreference = 'Stop'
$places = if ($env:SQUADRON_LINKS) { $env:SQUADRON_LINKS } else { [Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop') }
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Squadron' + $(if ($env:SQUADRON_LINKS) { ' test' })
foreach ($place in $places | Where-Object { $_ }) {
  # Up to 1.4 the shortcut was called Squadron.
  foreach ($name in 'Squadron.lnk', 'Squadron Observe.lnk') {
    $link = Join-Path $place $name
    $s = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    if ($s.TargetPath -eq $env:APP) { Remove-Item -LiteralPath $link }
  }
  if (-not $env:REMOVE) { $s.TargetPath = $env:APP; $s.WorkingDirectory = Split-Path $env:APP; $s.Description = 'See your projects, your PC and your agents'; $s.Save() }
}
if ($env:REMOVE) {
  if (Test-Path $entry) { Remove-Item $entry }
  $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; $widgets = Join-Path (Split-Path $env:APP) 'Squadron Widgets.exe'
  if ((Get-ItemProperty $run).'Squadron Widgets' -eq "`"$widgets`"") { Remove-ItemProperty $run 'Squadron Widgets' }
}
else {
  New-Item $entry -Force | Out-Null
  $values = @{ DisplayName = 'Squadron Observe'; DisplayVersion = $env:VERSION; Publisher = 'Squadron'; DisplayIcon = $env:APP; InstallLocation = (Split-Path $env:APP); UninstallString = "`"$env:APP`" --uninstall"; QuietUninstallString = "`"$env:APP`" --uninstall --quiet" }
  foreach ($name in $values.Keys) { Set-ItemProperty $entry $name $values[$name] }
  foreach ($name in 'NoModify', 'NoRepair') { Set-ItemProperty $entry $name 1 -Type DWord }
}"#;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(window: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }

    /// A question gives true for Yes.
    pub fn message(text: &str, question: bool) -> bool {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // MB_YESNO | MB_ICONQUESTION, or MB_ICONINFORMATION, always in front.
        let kind = if question { 0x4 | 0x20 } else { 0x40 } | 0x1_0000;
        unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide("Squadron Observe").as_ptr(), kind) == 6 }
    }

    pub fn links(app: &Path, remove: bool) {
        let mut command = quiet(crate::desktop::windows(crate::desktop::POWERSHELL));
        command.args(["-NoProfile", "-NonInteractive", "-Command", LINKS]).env("APP", app).env("VERSION", env!("CARGO_PKG_VERSION")).env_remove("REMOVE");
        if remove {
            command.env("REMOVE", "1");
        }
        let _ = command.output();
    }

    pub fn place() -> Option<PathBuf> {
        folder_from("LOCALAPPDATA").map(|p| p.join(r"Programs\Squadron\Squadron.exe"))
    }

    pub fn write(app: &Path, new: &[u8]) -> std::io::Result<()> {
        std::fs::write(app, new)
    }

    /// A running program cannot delete itself, so Windows does it a moment later.
    pub fn delete(app: &Path) {
        let folder = app.parent().unwrap_or(app);
        let _ = quiet(crate::desktop::windows(r"System32\cmd.exe")).raw_arg(r#"/D /C %SystemRoot%\System32\ping.exe -n 3 127.0.0.1 >nul & del /q "%APP%" & rmdir "%HOLDS%""#).env("APP", app).env("HOLDS", folder).current_dir(std::env::temp_dir()).spawn();
    }
}

#[cfg(target_os = "linux")]
mod system {
    use crate::desktop::{folder_from, home};
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    fn shared() -> Option<PathBuf> {
        folder_from("XDG_DATA_HOME").or_else(|| home().map(|h| h.join(".local/share")))
    }

    /// Yes or no, in the terminal where it was asked.
    pub fn message(text: &str, question: bool) -> bool {
        if !question {
            println!("{text}");
            return true;
        }
        print!("{text}\n\nType yes to go on: ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        let _ = std::io::stdin().read_line(&mut answer);
        ["y", "yes"].contains(&answer.trim().to_ascii_lowercase().as_str())
    }

    /// The entry in the menu of apps, and its picture.
    pub fn links(app: &Path, remove: bool) {
        let Some(shared) = shared() else { return };
        // Inside the quotes of a desktop entry, these four have a meaning of their own, and a % always does.
        let run: String = app.to_string_lossy().chars().flat_map(|c| if "\"`$\\".contains(c) { vec!['\\', '\\', c] } else if c == '%' { vec!['%', '%'] } else { vec![c] }).collect();
        let entry = format!("[Desktop Entry]\nType=Application\nName=Squadron Observe\nComment=See your projects, your PC and your agents\nExec=\"{run}\"\nIcon=squadron\nTerminal=false\nCategories=Development;\n");
        for (file, text) in [("applications/squadron.desktop", entry.as_str()), ("icons/hicolor/scalable/apps/squadron.svg", include_str!("../art/logo.svg"))] {
            let file = shared.join(file);
            let _ = if remove { std::fs::remove_file(&file) } else { std::fs::create_dir_all(file.parent().unwrap_or(&shared)).and_then(|_| std::fs::write(&file, text)) };
        }
    }

    pub fn place() -> Option<PathBuf> {
        home().map(|h| h.join(".local/bin/squadron"))
    }

    /// Next to it first: Linux does not allow writing in a program that runs.
    pub fn write(app: &Path, new: &[u8]) -> std::io::Result<()> {
        let part = app.with_extension("new");
        std::fs::write(&part, new)?;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&part, app)
    }

    pub fn delete(app: &Path) {
        let _ = std::fs::remove_file(app);
    }
}

/// True when this copy has done its part: it installed the app and opened that, or removed it.
pub fn run() -> bool {
    let Some(app) = system::place() else { return false };
    let Ok(me) = std::env::current_exe() else { return false };
    let asked = |word: &str| std::env::args().any(|a| a == word);
    // Settings next to the file mean that someone keeps it in that folder on purpose.
    let kept = setup::kept_beside() && !same(&me, &app);
    if asked("--uninstall") {
        if kept {
            forget(&me, asked("--quiet"));
        } else {
            remove(&app, asked("--quiet"));
        }
        return true;
    }
    // Such a copy can be an app like any other too, from where it is. So can one that was built here.
    if asked("--install") && (kept || same(&me, &app)) {
        system::links(&me, false);
    }
    if same(&me, &app) || kept || std::env::var_os("SQUADRON_DIR").is_some() {
        return false;
    }
    // If anything goes wrong, Squadron still opens from where it is.
    put(&me, &app).is_ok() && Command::new(&app).current_dir(app.parent().unwrap_or(&app)).spawn().is_ok()
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn put(me: &Path, app: &Path) -> std::io::Result<()> {
    let new = std::fs::read(me)?;
    // Opened from the download once more: nothing to replace.
    if std::fs::read(app).is_ok_and(|old| old == new) {
        return Ok(());
    }
    std::fs::create_dir_all(app.parent().unwrap_or(app))?;
    stop(app);
    let mut tries = 0;
    while let Err(e) = system::write(app, &new) {
        tries += 1;
        if tries > 20 {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    system::links(app, false);
    Ok(())
}

/// Stops the installed app, and no other program.
fn stop(app: &Path) {
    let mut all = sysinfo::System::new();
    all.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always));
    for (id, process) in all.processes() {
        // Linux lists the threads of a program too, this one's own among them.
        if id.as_u32() != std::process::id() && process.thread_kind().is_none() && process.exe().is_some_and(|exe| same(exe, app)) {
            process.kill();
        }
    }
}

/// Takes a copy that someone keeps in a folder of their own off the lists. That folder is theirs, so it stays as it is.
fn forget(me: &Path, quietly: bool) {
    let folder = me.parent().unwrap_or(me).display().to_string();
    if !quietly && !system::message(&format!("Remove Squadron Observe from this PC?\n\nIt leaves the menu of apps and no longer starts by itself. The checklist note it gave your agents goes too. Its folder with your settings stays: {folder}"), true) {
        return;
    }
    #[cfg(windows)]
    {
        crate::startup::set(false);
        crate::widgets::remove(&me.with_file_name("Squadron Widgets.exe"));
    }
    stop(me);
    system::links(me, true);
    connect::Homes::new().forget();
}

fn remove(app: &Path, quietly: bool) {
    let question = "Remove Squadron Observe from this PC?\n\nThis also removes its settings and the checklist note it gave your agents. Your projects are not touched.";
    if !quietly && !system::message(question, true) {
        return;
    }
    #[cfg(windows)]
    {
        crate::startup::set(false);
        crate::widgets::remove(&app.with_file_name("Squadron Widgets.exe"));
    }
    stop(app);
    #[cfg(windows)]
    if let Some(cache) = crate::window::folder() {
        // The web view lets go of its files a moment after the window has closed.
        for _ in 0..20 {
            if !cache.exists() || std::fs::remove_dir_all(&cache).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = cache.parent().map(std::fs::remove_dir);
    }
    system::links(app, true);
    connect::Homes::new().forget();
    if let Some(folder) = desktop::settings() {
        for file in ["groups.json", "groups.previous.json", "choices.json", "settings.json", "widgets.json", "window.json", "tokens.json", "tokens.seen", "tokens.new", crate::room::FILE, crate::RUNNING] {
            let _ = std::fs::remove_file(folder.join(file));
        }
        // Stays if the person put something else in it.
        let _ = std::fs::remove_dir(folder);
    }
    if !quietly {
        system::message("Squadron Observe is removed.", false);
    }
    system::delete(app);
}
