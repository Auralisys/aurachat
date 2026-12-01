use std::{
    cell::Cell,
    sync::Mutex,
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_secs(5);
pub(super) const POLL: Duration = Duration::from_millis(75);
pub(super) const INTERRUPTED: &str = "computer_user_active";

#[derive(Clone, Copy, Default)]
struct Activity {
    last: Option<Instant>,
    generation: u64,
}

impl Activity {
    fn input(&mut self, now: Instant) {
        self.last = Some(now);
        self.generation += 1;
    }

    fn remaining(self, now: Instant) -> u64 {
        let remaining = self.last.map_or(Duration::ZERO, |last| {
            QUIET.saturating_sub(now.saturating_duration_since(last))
        });
        remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0)
    }
}

pub(super) struct Gate {
    #[cfg(windows)]
    monitor: windows_activity::Monitor,
    display: Mutex<(&'static str, String)>,
}

impl Gate {
    #[cfg(windows)]
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            monitor: windows_activity::Monitor::start()?,
            display: Mutex::new(("read", String::new())),
        })
    }
    #[cfg(not(windows))]
    pub fn new() -> Result<Self, String> { Err("computer_unsupported".into()) }

    fn activity(&self) -> Result<Activity, String> {
        #[cfg(windows)]
        return self.monitor.activity();
        #[cfg(not(windows))]
        return Err("computer_unsupported".into());
    }

    pub fn poll(&self, banner: &super::banner::Banner, phase: Option<&'static str>) -> Result<(bool, u64), String> {
        let mut display = self.display.lock().unwrap();
        if let Some(phase) = phase { display.0 = phase; }
        let activity = self.activity()?;
        let seconds = activity.remaining(Instant::now());
        let label = if seconds == 0 { display.0.to_owned() } else { format!("pause-{seconds}") };
        if label != display.1 {
            banner.phase(&label)?;
            display.1 = label;
        }
        Ok((seconds == 0, activity.generation))
    }

    pub fn check(&self, generation: u64) -> Result<(), String> {
        let activity = self.activity()?;
        if activity.generation != generation || activity.remaining(Instant::now()) != 0 {
            return Err(INTERRUPTED.into());
        }
        Ok(())
    }
}

pub(super) fn wait(
    mut check: impl FnMut() -> Result<(bool, u64), String>,
    mut sleep: impl FnMut(Duration),
) -> Result<u64, String> {
    loop {
        let (ready, generation) = check()?;
        if ready { return Ok(generation); }
        sleep(POLL);
    }
}

// Count deliveries on this synchronous tool worker, not cursor positioning or focus.
thread_local! { static EFFECTS: Cell<u64> = const { Cell::new(0) }; }
pub(super) fn effects() -> u64 { EFFECTS.get() }
pub(super) fn effect() { EFFECTS.set(effects() + 1); }

#[cfg(windows)]
pub(super) use windows_activity::input_tag;

#[cfg(windows)]
mod windows_activity {
    use super::*;
    use std::{cell::OnceCell, sync::{mpsc, Arc}, thread::{self, JoinHandle}};
    use windows::Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::*,
    };

    thread_local! { static CLOCK: OnceCell<Arc<Mutex<Activity>>> = const { OnceCell::new() }; }
    pub(super) struct Monitor {
        clock: Arc<Mutex<Activity>>,
        thread_id: u32,
        thread: Option<JoinHandle<()>>,
    }

    pub(crate) fn input_tag() -> usize { 0x4155_5241 ^ std::process::id() as usize }

    fn external(injected: bool, tag: usize) -> bool { !injected || tag != input_tag() }

    // Both callbacks read only the source flag and tag. Never collect key codes,
    // pointer positions or text; always let Windows deliver the original event.
    unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let event = l.0 as *const KBDLLHOOKSTRUCT;
            mark(external((*event).flags.contains(LLKHF_INJECTED), (*event).dwExtraInfo));
        }
        CallNextHookEx(None, code, w, l)
    }
    unsafe extern "system" fn mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let event = l.0 as *const MSLLHOOKSTRUCT;
            mark(external((*event).flags & LLMHF_INJECTED != 0, (*event).dwExtraInfo));
        }
        CallNextHookEx(None, code, w, l)
    }
    fn mark(external: bool) {
        if external {
            CLOCK.with(|slot| {
                if let Some(clock) = slot.get() {
                    if let Ok(mut activity) = clock.lock() { activity.input(Instant::now()); }
                }
            });
        }
    }

    struct Hook(HHOOK);
    impl Drop for Hook {
        fn drop(&mut self) { unsafe { let _ = UnhookWindowsHookEx(self.0); } }
    }

    impl Monitor {
        pub fn start() -> Result<Self, String> {
            let clock = Arc::new(Mutex::new(Activity::default()));
            let events = clock.clone();
            let (ready, started) = mpsc::channel();
            let thread = thread::Builder::new().name("computer-input".into()).spawn(move || {
                let setup = (|| unsafe {
                    let module = GetModuleHandleW(None).map_err(|e| e.to_string())?;
                    let _ = CLOCK.with(|slot| slot.set(events.clone()));
                    let keys = Hook(SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), Some(module.into()), 0).map_err(|e| e.to_string())?);
                    let pointer = Hook(SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), Some(module.into()), 0).map_err(|e| e.to_string())?);
                    let mut msg = MSG::default();
                    let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                    let tick = super::super::native::last_input()?;
                    let age = Duration::from_millis(super::super::native::tick().wrapping_sub(tick).into());
                    if age < QUIET {
                        let mut a = events.lock().unwrap();
                        if a.last.is_none() { a.last = Instant::now().checked_sub(age); }
                    }
                    Ok::<_, String>((keys, pointer))
                })();
                let _hooks = match setup {
                    Ok(hooks) => hooks,
                    Err(e) => { let _ = ready.send(Err(e)); return; }
                };
                if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() { return; }
                unsafe {
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 { DispatchMessageW(&msg); }
                }
            }).map_err(|e| e.to_string())?;
            let thread_id = started.recv().map_err(|e| e.to_string())??;
            Ok(Self { clock, thread_id, thread: Some(thread) })
        }

        pub fn activity(&self) -> Result<Activity, String> {
            if self.thread.as_ref().is_none_or(|t| t.is_finished()) { return Err("Desktop input monitor stopped".into()); }
            Ok(*self.clock.lock().unwrap())
        }
    }

    impl Drop for Monitor {
        fn drop(&mut self) {
            if let Some(t) = self.thread.take() {
                if unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                    let _ = t.join();
                }
            }
        }
    }

    #[test]
    fn only_our_tagged_synthetic_input_is_ignored() {
        assert!(!external(true, input_tag()));
        assert!(external(false, input_tag()));
        assert!(external(true, 0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_input_at_the_deadline_restarts_the_wait() {
        let start = Instant::now();
        let t = |ms| start + Duration::from_millis(ms);
        let mut a = Activity::default();
        assert_eq!(a.remaining(start), 0);
        a.input(start);
        assert_eq!(a.remaining(t(4999)), 1);
        a.input(t(4999));
        assert_eq!(a.remaining(t(4999)), 5);
        assert_eq!(a.remaining(t(9998)), 1);
        assert_eq!(a.remaining(t(9999)), 0);
        assert_eq!(a.generation, 2);
    }
    #[test]
    fn cancelled_wait_does_not_resume_or_dispatch() {
        let cancelled = Cell::new(false);
        let result = wait(|| if cancelled.get() { Err("agent_cancelled".into()) } else { Ok((false, 0)) },
            |_| cancelled.set(true));
        assert_eq!(result, Err("agent_cancelled".into()));
    }
}
