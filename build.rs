// Puts the logo into the app file, so Windows shows it on the app and its shortcut.
// art\logo.res holds the same pictures as art\logo.ico, already in the form the Windows linker takes.
fn main() {
    println!("cargo:rerun-if-changed=art/logo.res");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins={folder}\\art\\logo.res");
    }
}
