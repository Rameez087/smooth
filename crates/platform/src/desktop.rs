//! The place right above the desktop: over its icons, and under every program.
//!
//! Windows has no such layer. What it does have is an order of windows, and the desktop is one of them: mostly the last, but "show
//! desktop" lifts it over the others. So what is to lie on it is put right above it again whenever another window comes to the front.
//! Nothing is made a child of the desktop or owned by it. Explorer would then share its input with us, wait for us and we for it, and
//! take our windows along when it ends.
use crate::util::{hwnd, id};
use crate::wins::class;
use std::cell::Cell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The window with the icons in it. That is `Progman`, or a `WorkerW` while the desktop is shown or behind a live wallpaper.
pub fn icons() -> Option<isize> {
    unsafe extern "system" fn look(h: HWND, to: LPARAM) -> BOOL {
        let found = is_desktop(id(h)) && unsafe { FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None) }.is_ok_and(|v| !v.is_invalid());
        if found {
            unsafe { *(to.0 as *mut isize) = id(h) };
        }
        (!found).into()
    }
    let mut found = 0isize;
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut found as *mut _ as isize)) };
    (found != 0).then_some(found)
}
pub fn is_desktop(h: isize) -> bool {
    matches!(class(hwnd(h)).as_str(), "Progman" | "WorkerW")
}

/// Put these windows right above the desktop, the last one on top. Without a desktop they go to the bottom.
pub fn lay(ours: &[isize]) {
    let put = |h: isize, after| unsafe {
        let _ = SetWindowPos(hwnd(h), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
    };
    let Some(desk) = icons() else { return ours.iter().rev().for_each(|h| put(*h, HWND_BOTTOM)) };
    let above = |h: HWND| unsafe { GetWindow(h, GW_HWNDPREV) }.ok().filter(|h| !h.is_invalid());
    let (mut next, mut seen) = (above(hwnd(desk)), vec![]);
    while let Some(h) = next {
        match ours.contains(&id(h)) {
            true => seen.push(id(h)),
            false if unsafe { IsWindowVisible(h) }.as_bool() => break,
            false => {}
        }
        next = above(h);
    }
    if seen == ours {
        return;
    }
    // Behind a window that stays on top ours would stay there too.
    let after = next.filter(|h| unsafe { GetWindowLongW(*h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 == 0).unwrap_or(HWND_TOP);
    ours.iter().for_each(|h| put(*h, after));
}

thread_local! {
    static HEARS: Cell<Option<fn()>> = const { Cell::new(None) };
}
/// Calls `f` whenever another window comes to the front, on this thread, which has to take messages.
pub fn watch_front(f: fn()) {
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        if let Some(f) = HEARS.get() {
            f();
        }
    }
    if HEARS.replace(Some(f)).is_none() {
        unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT) };
    }
}
