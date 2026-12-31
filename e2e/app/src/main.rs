#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod page_focus;

fn main() {
    donutbrowser_lib::run_with_builder(|builder| {
        #[cfg(windows)]
        let builder = builder.plugin(page_focus::init());
        builder.plugin(tauri_wd::init())
    });
}
