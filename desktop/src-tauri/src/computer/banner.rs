use tauri::WebviewWindow;
#[cfg(windows)]
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use std::sync::Arc;
#[cfg(windows)]
use std::{sync::{Mutex, MutexGuard, TryLockError}, time::{Duration, Instant}};
use crate::agent_runs::Cancellation;

pub(super) struct Banner(WebviewWindow);

#[cfg(windows)]
fn wait_for_desktop<'a>(opening: &'a Mutex<()>, stop: &Cancellation, timeout: Duration, mut is_open: impl FnMut() -> bool) -> Result<MutexGuard<'a, ()>, String> {
    let since = Instant::now();
    loop {
        if stop.is_cancelled() {return Err("agent_cancelled".into());}
        let remaining = timeout.saturating_sub(since.elapsed());
        if remaining.is_zero() {
            return Err("Another chat is using the desktop (its indicator is at the top of the screen). Try again when it has finished.".into());
        }
        let guard = match opening.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(guard) = guard {
            if !is_open() {return Ok(guard);}
        }
        std::thread::sleep(Duration::from_millis(50).min(remaining));
    }
}

impl Banner {
    #[cfg(not(windows))]
    pub fn show(_: &tauri::AppHandle, _:Arc<Cancellation>,_:&str)->Result<Self,String>{ Err("computer_unsupported".into()) }

    #[cfg(windows)]
    pub fn show(app: &tauri::AppHandle, stop:Arc<Cancellation>, phase: &str) -> Result<Self, String> {
        const LABEL: &str = "computer-use";
        static OPENING: Mutex<()> = Mutex::new(());
        // The previous indicator closes asynchronously and another chat may hold the desktop: wait instead of failing.
        let _opening = wait_for_desktop(&OPENING, &stop, Duration::from_secs(30), || app.get_webview_window(LABEL).is_some())?;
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
    fn desktop_wait_cancels_and_times_out_two_queued_turns() {
        let opening = Mutex::new(());
        let owner = opening.lock().unwrap();
        let cancelled = Cancellation::default();
        let expiring = Cancellation::default();
        let start = std::sync::Barrier::new(3);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            for (id, stop) in [(0, &cancelled), (1, &expiring)] {
                let (opening, start, tx) = (&opening, &start, tx.clone());
                scope.spawn(move || {
                    start.wait();
                    let result = wait_for_desktop(opening, stop, Duration::from_millis(300), || false).map(drop);
                    tx.send((id, result)).unwrap();
                });
            }
            start.wait();
            std::thread::sleep(Duration::from_millis(50));
            cancelled.cancel();
            let first = rx.recv_timeout(Duration::from_millis(200));
            let second = rx.recv_timeout(Duration::from_secs(1));
            // Release before asserting so even a blocking-lock regression can finish its workers.
            drop(owner);
            assert_eq!(first.unwrap(), (0, Err("agent_cancelled".into())));
            let (id, result) = second.unwrap();
            assert_eq!(id, 1);
            assert!(result.unwrap_err().starts_with("Another chat is using the desktop"));
        });
        assert!(opening.try_lock().is_ok());
    }

    #[test]
    fn desktop_wait_shares_one_deadline_for_lock_and_window() {
        let opening = Mutex::new(());
        let owner = opening.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let stop = Cancellation::default();
                let since = Instant::now();
                tx.send(()).unwrap();
                let result = wait_for_desktop(&opening, &stop, Duration::from_millis(600), || true).map(drop);
                (result, since.elapsed())
            });
            rx.recv_timeout(Duration::from_secs(1)).unwrap();
            std::thread::sleep(Duration::from_millis(400));
            drop(owner);
            let (result, elapsed) = worker.join().unwrap();
            assert!(result.unwrap_err().starts_with("Another chat is using the desktop"));
            assert!(elapsed >= Duration::from_millis(600), "{elapsed:?}");
            assert!(elapsed < Duration::from_millis(850), "The lock wait reset the deadline: {elapsed:?}");
        });
        let stop = Cancellation::default();
        let guard = wait_for_desktop(&opening, &stop, Duration::from_secs(1), || false).unwrap();
        assert!(matches!(opening.try_lock(), Err(std::sync::TryLockError::WouldBlock)));
        drop(guard);
        assert!(opening.try_lock().is_ok());
    }

    #[test]
    fn desktop_wait_rejects_cancellation_even_when_available() {
        let opening = Mutex::new(());
        let stop = Cancellation::default();
        stop.cancel();
        assert_eq!(wait_for_desktop(&opening, &stop, Duration::from_secs(1), || false).unwrap_err(), "agent_cancelled");
        assert!(opening.try_lock().is_ok());
    }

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
                    // The next computer tool of the same turn reopens it while the old one is still closing.
                    drop(Banner::show(&handle,Arc::new(Cancellation::default()),"read")?);
                    Ok(())
                })();
                let _=tx.send(result);handle.exit(0);
            });
            Ok(())
        }).build(ctx).unwrap();
        app.run_return(|_,_|{});rx.recv().unwrap().unwrap();
    }
}
