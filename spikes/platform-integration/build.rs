fn main() {
    // Give the Windows exe an icon, as Rejive's would have, so the media flyout has one to find.
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "Rejive Spike (exe)");
        res.set("ProductName", "Rejive Spike (exe)");
        res.compile().expect("embed Windows resources");
    }
}
