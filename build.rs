// Puts the logo into the app file, so Windows shows it on the app and its shortcut.
// art\logo.res holds the same pictures as art\logo.ico, already in the form the Windows linker takes.
// The Windows app also carries the desktop widgets, built here with the C# compiler that comes with Windows.
fn main() {
    println!("cargo:rerun-if-changed=art/logo.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins={folder}\\art\\logo.res");
    }
    println!("cargo:rerun-if-changed=widgets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let made = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("widgets.exe");
        let _ = std::fs::remove_file(&made);
        let powershell = std::env::var("SystemRoot").unwrap_or_default() + r"\System32\WindowsPowerShell\v1.0\powershell.exe";
        let run = std::process::Command::new(powershell).args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", r"widgets\build.ps1", "-Out"]).arg(&made).output();
        match run {
            Ok(done) if done.status.success() && made.exists() => {}
            // Squadron itself works without them. Its Settings then leave them out.
            other => {
                let why = other.map_or_else(|e| e.to_string(), |o| String::from_utf8_lossy(&o.stdout).trim().replace('\n', " "));
                println!("cargo:warning=Built without the desktop widgets: {why}");
                std::fs::write(&made, []).unwrap();
            }
        }
    }
}
