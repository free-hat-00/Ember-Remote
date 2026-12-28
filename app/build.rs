fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Ember");
        res.set("FileDescription", "Ember - Fire TV remote");
        if let Err(e) = res.compile() {
            eprintln!("warning: could not embed icon: {e}");
        }
    }
}
