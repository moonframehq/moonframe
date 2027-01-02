fn main() {
    println!("cargo:rerun-if-changed=native");
    cc::Build::new()
        .cpp(true)
        .file("native/reference.cpp")
        .opt_level(3)
        .compile("photograph");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("native/apple.m")
            .file("native/pickers.m")
            .flag("-fblocks")
            .flag("-fobjc-arc")
            .compile("photo_apple");
        for framework in [
            "CoreImage",
            "CoreGraphics",
            "Metal",
            "Foundation",
            "ImageIO",
            "AppKit",
            "Quartz",
            "ImageCaptureCore",
            "PhotosUI",
        ] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
