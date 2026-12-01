use tauri::WebviewWindow;
#[cfg(windows)]
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use std::sync::Arc;
use crate::agent_runs::Cancellation;

pub(super) struct Banner(WebviewWindow);

impl Banner {
    #[cfg(not(windows))]
    pub fn show(_: &tauri::AppHandle, _:Arc<Cancellation>,_:&str)->Result<Self,String>{ Err("computer_unsupported".into()) }

    #[cfg(windows)]
    pub fn show(app: &tauri::AppHandle, stop:Arc<Cancellation>, phase: &str) -> Result<Self, String> {
        const LABEL: &str = "computer-use";
        if app.get_webview_window(LABEL).is_some() {
            return Err("Another turn is using the desktop. Wait until it releases control.".into());
        }
        let monitor = app.primary_monitor().map_err(|e| e.to_string())?.ok_or("No desktop monitor available")?;
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        let width = 412.0_f64.min(f64::from(area.size.width) / scale);
        let x = f64::from(area.position.x) / scale + (f64::from(area.size.width) / scale - width) / 2.0;
        let on_close=stop.clone();
        let (ready,loaded)=std::sync::mpsc::channel();
        let phase = serde_json::to_string(phase).map_err(|e| e.to_string())?;
        let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("computer-use.html".into()))
            .title("AuraChat").decorations(false).resizable(false).skip_taskbar(true)
            .always_on_top(true).focused(false).focusable(false).transparent(true).shadow(false)
            .inner_size(width, 68.0).position(x, f64::from(area.position.y) / scale + 8.0)
            .initialization_script(format!("window.computerPhase={phase}"))
            .on_page_load(move |_,page| {
                if page.url().path()=="/computer-use.html" && matches!(page.event(),tauri::webview::PageLoadEvent::Finished) {let _=ready.send(());}
            })
            .on_navigation(move |url| {
                if url.path() == "/stop-computer" { stop.cancel(); return false; }
                (url.path() == "/computer-use.html" && url.host_str()==Some("tauri.localhost")) || url.as_str() == "about:blank"
            })
            .build().map_err(|e| format!("Cannot show the desktop-use indicator: {e}"))?;
        window.on_window_event(move |event| {
            if matches!(event,tauri::WindowEvent::CloseRequested{..}) {on_close.cancel();}
        });
        let banner=Self(window);
        loaded.recv_timeout(std::time::Duration::from_secs(8)).map_err(|_|"Desktop-use indicator did not load. No desktop action was taken.")?;
        Ok(banner)
    }

    pub fn phase(&self, phase: &str) -> Result<(), String> {
        let phase = serde_json::to_string(phase).map_err(|e| e.to_string())?;
        self.0.eval(format!("window.computerPhase={phase};window.renderPhase?.()")).map_err(|e| e.to_string())
    }
}

impl Drop for Banner {
    fn drop(&mut self) {
        if let Err(e) = self.0.destroy() { eprintln!("Cannot close the desktop-use indicator: {e}"); }
    }

}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Briefly shows only the indicator in a dedicated WebView2 test app; no desktop input"]
    fn indicator_stops_its_turn_without_focusing_an_app() {
        let mut ctx=tauri::generate_context!();
        ctx.config_mut().app.windows.clear();
        ctx.config_mut().identifier="dev.aurachat.computer-indicator-fixture".into();
        let (tx,rx)=std::sync::mpsc::channel();
        let app=tauri::Builder::default().any_thread().setup(move |app| {
            let _host=tauri::window::WindowBuilder::new(app,"fixture").visible(false).build()?;
            let handle=app.handle().clone();
            std::thread::spawn(move || {
                let result=(||->Result<(),String> {
                    let stop=Arc::new(Cancellation::default());
                    let banner=Banner::show(&handle,stop.clone(),"read")?;
                    if !banner.0.is_visible().map_err(|e|e.to_string())? || banner.0.is_focused().map_err(|e|e.to_string())? {
                        return Err("Indicator hidden or stealing focus".into());
                    }
                    let gate=crate::computer::idle::Gate::new()?;
                    gate.poll(&banner,Some("act"))?;
                    banner.phase("pause-3")?;
                    banner.0.eval("if(document.querySelector('main[data-paused] p')?.textContent.includes('3 s'))document.querySelector('a').click()").map_err(|e|e.to_string())?;
                    let start=std::time::Instant::now();
                    while !stop.is_cancelled() {
                        if start.elapsed()>std::time::Duration::from_secs(3) {return Err("Stop did not cancel its turn".into());}
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    drop(banner);
                    Ok(())
                })();
                let _=tx.send(result);handle.exit(0);
            });
            Ok(())
        }).build(ctx).unwrap();
        app.run_return(|_,_|{});rx.recv().unwrap().unwrap();
    }
}
