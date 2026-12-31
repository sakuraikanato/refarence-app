fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/platform/desktop.m");
        cc::Build::new()
            .file("src/platform/desktop.m")
            .flag("-fobjc-arc")
            .compile("desktop");
        for name in ["AppKit", "ApplicationServices", "ImageIO", "CoreGraphics"] {
            println!("cargo:rustc-link-lib=framework={name}");
        }
    }
}
