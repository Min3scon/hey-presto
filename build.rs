//! Gives the Windows program its icon and name.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() || !std::path::Path::new("assets/icon.ico").exists() { return }
    let out = format!("{}/app.o", std::env::var("OUT_DIR").unwrap());
    match std::process::Command::new("windres").args(["assets/app.rc", "-O", "coff", "-o", &out]).status() {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={out}"),
        _ => println!("cargo:warning=windres isn't here, so the program will have no icon"),
    }
}
