//! A headless run hides the window on Windows, so its page never has focus and
//! WebView2 sends no focus or blur events. The page is told it has focus, as in
//! a window a person uses.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;
use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
use windows_core::w;

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("e2e-page-focus")
        .on_webview_ready(|webview| {
            if !tauri_wd::headless_enabled() {
                return;
            }
            let asked = webview.with_webview(|platform| {
                let done =
                    CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| {
                        if let Err(error) = result {
                            eprintln!("The page did not get focus: {error}");
                        }
                        Ok(())
                    }));
                let sent = unsafe {
                    platform.controller().CoreWebView2().and_then(|view| {
                        view.CallDevToolsProtocolMethod(
                            w!("Emulation.setFocusEmulationEnabled"),
                            w!("{\"enabled\":true}"),
                            &done,
                        )
                    })
                };
                if let Err(error) = sent {
                    eprintln!("The page did not get focus: {error}");
                }
            });
            if let Err(error) = asked {
                eprintln!("The page did not get focus: {error}");
            }
        })
        .build()
}
