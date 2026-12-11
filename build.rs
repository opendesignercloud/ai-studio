fn main() {
    // Embed the app icon in the Windows executable.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/icon.ico");
            res.set("ProductName", "AI Studio");
            res.set("FileDescription", "AI Studio");
            res.compile().expect("could not embed the Windows icon");
        }
    }
}
