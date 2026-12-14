//! Embeds the app icon and version info into the Windows executable.
//! Does nothing on other platforms.

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/perf-mon.ico");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icons/perf-mon.ico")
            .set("ProductName", "perf-mon")
            .set("FileDescription", "perf-mon process viewer and resource monitor");
        // A missing resource compiler should not break the build: the exe
        // simply has no embedded icon.
        if let Err(err) = res.compile() {
            println!("cargo:warning=could not embed the Windows icon: {err}");
        }
    }
}
