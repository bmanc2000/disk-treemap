//! On Windows, embeds the app icon and version information in disk-treemap.exe, for Explorer,
//! the taskbar and the installer.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("../../assets/icon.ico")
                .set("ProductName", "Disk Treemap")
                .set("FileDescription", "Disk Treemap")
                .set("CompanyName", "Disk Treemap")
                .set("LegalCopyright", "MIT License");
            res.compile().expect("embedding the icon and version info");
        }
    }
}
