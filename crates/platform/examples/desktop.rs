//! Try out how a window can lie on the desktop: under every program, and still there when Windows shows the desktop.
//! `cargo run -p smooth-platform --example desktop` checks by itself, in about ten seconds. It shows the desktop once and brings
//! the windows back. `-- watch` leaves two windows there for ten minutes and prints what happens to them, for what has to be done
//! by hand: clicks, a restart of Explorer, sleep, another scale, a live wallpaper. `-- events` prints what Windows tells meanwhile.
//!
//! Two ways are compared. The *free* window belongs to nobody. It is put right above the desktop whenever another window comes to
//! the front, as `smooth_platform::desktop` does it for Smooth.
//! The *owned* one has the desktop as its owner, so Windows keeps it above. But that ties the input of its thread to Explorer's,
//! and the window is gone when Explorer is.
use smooth_platform::desktop;
use smooth_platform::util::{hwnd, id};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::{IShellDispatch4, Shell};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("SmoothDesktopTrial");
const SIZE: (i32, i32) = (260, 180);

thread_local! {
    static FREE: Cell<isize> = const { Cell::new(0) };
}

fn class(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}
fn is_desktop(h: HWND) -> bool {
    desktop::is_desktop(id(h))
}
/// Which window of its own gets a click there.
fn at(x: i32, y: i32) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) }
}
fn say(h: HWND) -> String {
    match id(h) {
        0 => "nothing".into(),
        n if n == FREE.get() => "the free window".into(),
        _ => class(h),
    }
}

/// What Smooth does whenever another window comes to the front.
fn lay() {
    if FREE.get() != 0 {
        desktop::lay(&[FREE.get()]);
    }
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            println!("click on {h:?}");
            LRESULT(0)
        }
        WM_DESTROY => {
            println!("{h:?} was destroyed");
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(h, m, w, l) },
    }
}
fn pump(ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    let mut m = MSG::default();
    while Instant::now() < until {
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn note(x: i32, y: i32, owner: Option<HWND>) -> Result<HWND> {
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!("trial"), WS_POPUP, x, y, SIZE.0, SIZE.1, owner, None, Some(hi.into()), None)?;
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        if owner.is_some() {
            SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER)?;
        }
        Ok(h)
    }
}
fn check(what: &str, ok: bool, saw: String) -> bool {
    println!("{}  {what}{}", if ok { "pass" } else { "FAIL" }, if ok { String::new() } else { format!(" (saw {saw})") });
    ok
}

/// What Windows tells others while it shows the desktop, once with a program in front and once with the desktop in front already.
fn events(desk: HWND, shell: &IShellDispatch4, x: i32, y: i32) -> Result<()> {
    unsafe extern "system" fn hear(_: HWINEVENTHOOK, e: u32, h: HWND, object: i32, child: i32, _: u32, ms: u32) {
        if matches!(object, 0 | -4) && child == 0 {
            println!("  {ms} {e:#06x} {h:?} {} object {object}", class(h));
        }
    }
    let order = || unsafe {
        let (mut h, mut all) = (GetTopWindow(None).ok(), vec![]);
        while let Some(w) = h {
            if IsWindowVisible(w).as_bool() {
                let top = if GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 { "^" } else { "" };
                all.push(format!("{top}{}{}", say(w), if IsIconic(w).as_bool() { " (small)" } else { "" }));
            }
            h = GetWindow(w, GW_HWNDNEXT).ok();
        }
        println!("  order: {}; front: {}", all.join(" > "), say(GetForegroundWindow()));
    };
    unsafe {
        let hi = GetModuleHandleW(None)?;
        let app = CreateWindowExW(WS_EX_APPWINDOW, CLASS, w!("Smooth trial"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x - 40, y - 30, 330, 470, None, None, Some(hi.into()), None)?;
        let hook = SetWinEventHook(1, 0x80ff, None, Some(hear), 0, 0, WINEVENT_OUTOFCONTEXT);
        for (what, front) in [("a program is in front", app), ("the desktop is in front", desk)] {
            println!("{what}");
            smooth_platform::util::foreground(front);
            pump(600);
            order();
            println!("show the desktop");
            shell.ToggleDesktop()?;
            pump(1500);
            order();
            println!("and back");
            shell.ToggleDesktop()?;
            pump(1500);
            order();
        }
        let _ = UnhookWinEvent(hook);
        DestroyWindow(app)
    }
}

fn main() -> Result<()> {
    unsafe {
        use windows::Win32::System::Com::*;
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let hi = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi.into(), lpszClassName: CLASS, hbrBackground: CreateSolidBrush(COLORREF(0x9fe3fb)), ..Default::default() });

        let shell: IShellDispatch4 = CoCreateInstance(&Shell, None, CLSCTX_ALL)?;
        let Some(desk) = desktop::icons().map(hwnd) else {
            println!("no desktop with icons was found, so there is nothing to lie on");
            return Ok(());
        };
        let behind = FindWindowExW(Some(desk), None, w!("WorkerW"), None).is_ok_and(|h| !h.is_invalid());
        println!("icons are in {}; behind them: {}", class(desk), if behind { "a WorkerW in the same window (24H2 and later)" } else { "no WorkerW of its own" });

        let mut r = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), Default::default())?;
        let (x, y) = (r.right - SIZE.0 - 40, r.top + 40);
        let free = note(x, y, None)?;
        FREE.set(id(free));
        lay();
        let owned = note(x, y + SIZE.1 + 40, Some(desk))?;
        desktop::watch_front(lay);

        if std::env::args().nth(1).as_deref() == Some("watch") {
            println!("watching for ten minutes; Ctrl+C ends it");
            let mut was = String::new();
            for _ in 0..3000 {
                pump(200);
                let look = |h: HWND, y: i32| format!("there={} gets clicks={}", IsWindow(Some(h)).as_bool(), at(x + 20, y + 20) == h);
                let now = format!("front: {}; free: {}; owned: {}", say(GetForegroundWindow()), look(free, y), look(owned, y + SIZE.1 + 40));
                if now != was {
                    println!("{now}");
                    was = now;
                }
            }
            return Ok(());
        }

        if std::env::args().nth(1).as_deref() == Some("events") {
            return events(desk, &shell, x, y);
        }

        let mut ok = true;
        let spots = [("free", free, y), ("owned", owned, y + SIZE.1 + 40)];
        // An ordinary program over both.
        let app = CreateWindowExW(WS_EX_APPWINDOW, CLASS, w!("Smooth trial"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, x - 40, y - 30, SIZE.0 + 70, 2 * SIZE.1 + 110, None, None, Some(hi.into()), None)?;
        let _ = SetForegroundWindow(app);
        pump(600);
        for (name, _, y) in spots {
            let seen = at(x + 20, y + 20);
            ok &= check(&format!("{name}: a program covers it"), seen == app, say(seen));
        }
        // A click on the desktop brings it to the front, but not over the program.
        smooth_platform::util::foreground(desk);
        pump(600);
        for (name, _, y) in spots {
            let seen = at(x + 20, y + 20);
            ok &= check(&format!("{name}: the program still covers it after a click on the desktop"), seen == app, say(seen));
        }
        // What Win+D does.
        for (front, when) in [(desk, "from the desktop"), (app, "from a program")] {
            smooth_platform::util::foreground(front);
            pump(600);
            shell.ToggleDesktop()?;
            pump(1500);
            for (name, h, y) in spots {
                let seen = at(x + 20, y + 20);
                ok &= check(&format!("{name}: it is there when the desktop is shown {when}"), seen == h, say(seen));
                let top = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
                ok &= check(&format!("{name}: but does not stay on top"), !top, "that it does".into());
                let seen = at(x - 15, y + 20);
                ok &= check(&format!("{name}: beside it the desktop gets the clicks"), is_desktop(seen), say(seen));
            }
            shell.ToggleDesktop()?;
            pump(1500);
            ok &= check("the program is back", !IsIconic(app).as_bool() && IsWindowVisible(app).as_bool(), "it minimised".into());
            for (name, h, y) in spots {
                let seen = at(x + 20, y + 20);
                ok &= check(&format!("{name}: and covers it again"), seen == app, say(seen));
                ok &= check(&format!("{name}: it is still there"), IsWindow(Some(h)).as_bool(), "it was destroyed".into());
            }
        }
        FREE.set(0);
        for h in [app, free, owned] {
            let _ = DestroyWindow(h);
        }
        println!("{}", if ok { "all passed" } else { "something failed" });
        Ok(())
    }
}
