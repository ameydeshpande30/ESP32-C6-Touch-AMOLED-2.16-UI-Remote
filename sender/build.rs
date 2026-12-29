fn main() {
    #[cfg(all(windows, feature = "desktop"))]
    {
        println!("cargo:rerun-if-changed=C6Studio.ico");
        winresource::WindowsResource::new()
            .set_icon("C6Studio.ico")
            .compile()
            .expect("embed C6 Studio application icon");
    }
}
