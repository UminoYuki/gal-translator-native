#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        if let Err(err) = gal_translator_native::win::run() {
            gal_translator_native::logger::error(&err.message);
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("GalTranslator Native 仅支持 Windows（x86_64-pc-windows-msvc）。");
        eprintln!("请在 Windows 11 上执行：cargo build --release");
        std::process::exit(1);
    }
}
