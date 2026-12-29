//! Puts the icon, the name and the version into the exe of Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The library is in the game folder. Only the run that asks Steam loads it, see src/uplink.rs.
    println!("cargo:rustc-link-arg=/DELAYLOAD:steam_api64.dll");
    println!("cargo:rustc-link-lib=delayimp");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/app.ico");
    for (name, value) in [("ProductName", "ModRack Launcher"), ("FileDescription", "ModRack Launcher"), ("CompanyName", "MajinBarx"), ("OriginalFilename", "ModRack-Launcher.exe")] {
        r.set(name, value);
    }
    r.compile().expect("the resources of the exe");
}
