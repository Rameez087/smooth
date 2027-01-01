//! Notes on the desktop, on trial: `smooth --notes`. They run without the bar and know nothing of it.
//!
//! Every note is a small window of its own, which lies right above the desktop (see `smooth_platform::desktop`). What a note is and
//! where it belongs is decided in `smooth_core::desk`.
use crate::ui::g;
use crate::win::{self, Button, Call, Ev, Ime, Touch};
use smooth_compose::parts::Caret;
use smooth_compose::reading::starts_rtl;
use smooth_compose::{Align, Gfx, Layer, Page, Painter, TextStyle};
use smooth_core::color::{rgb, Color};
use smooth_core::desk::{self, Desk, Note, Part, Screen, LEAST, MARGIN, MOST, STRIP};
use smooth_core::edit::{History, Move, TextBox};
use smooth_core::store::{self, Writer};
use smooth_core::{rect, Rect};
use smooth_platform::clipboard::{self, Clip};
use smooth_platform::util::{self, hwnd};
use smooth_platform::{desktop, taskbar};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::System::DispatcherQueueController;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const FILE: &str = "desk.json";
/// After the last letter, and after the disk would not take it.
const SAVE: Duration = Duration::from_millis(800);
const AGAIN: Duration = Duration::from_secs(30);
/// Explorer first tells that the desktop is in front and then puts it there.
const SETTLE: Duration = Duration::from_millis(150);
const SIZE: f32 = 15.0;
const WEIGHT: u16 = 400;
const INK: Color = rgb(0x3b2c20);
const WARN: Color = rgb(0xa8452f);
/// Honey, cream, sage, clay and stone.
const PAPER: [Color; desk::COLOURS as usize] = [rgb(0xf1cf8a), rgb(0xf8eed7), rgb(0xc9d0ae), rgb(0xe8b7a0), rgb(0xcfc6b4)];

/// The file could not be written. Said by the thread that writes, and taken back once it was heard.
static FAILED: AtomicBool = AtomicBool::new(false);

/// A screen that is there, and where its free part begins in pixels of the desktop.
struct Place {
    monitor: isize,
    left: i32,
    top: i32,
    scale: f32,
    screen: Screen,
}
fn places() -> Vec<Place> {
    let names = util::monitor_names();
    let all = util::monitors().into_iter().filter_map(|m| {
        let (l, t, r, b) = taskbar::work_area(m.id)?;
        let name = names.get(&m.name).map_or(m.name.clone(), |n| n.path.clone());
        let screen = Screen { name, w: (r - l) as f32 / m.scale, h: (b - t) as f32 / m.scale, primary: m.primary };
        Some(Place { monitor: m.id, left: l, top: t, scale: m.scale, screen })
    });
    all.collect()
}

/// A note as it is on the screen.
struct Sheet {
    id: u64,
    h: isize,
    _target: DesktopWindowTarget,
    page: Layer,
    tools: Layer,
    caret: Caret,
    /// In pixels of the desktop.
    at: (i32, i32),
    size: (i32, i32),
    scale: f32,
    scroll: f32,
    /// Keep the caret in sight, until somebody turns the wheel.
    follow: bool,
    over: bool,
    /// The colours and the rest are in the strip.
    open: bool,
    /// The next click on the bin means it.
    sure: bool,
}
impl Sheet {
    fn new(gfx: &Rc<Gfx>, id: u64, at: (i32, i32), size: (i32, i32), scale: f32) -> Result<Sheet> {
        let h = win::on_desk(at.0, at.1, size.0, size.1)?;
        let make = || -> Result<Sheet> {
            let c = &gfx.compositor;
            let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd(h), false)? };
            let root = c.CreateContainerVisual()?;
            let (page, tools, caret) = (gfx.layer()?, gfx.layer()?, Caret::new(gfx, INK)?);
            root.Children()?.InsertAtTop(&page.visual)?;
            root.Children()?.InsertAtTop(&caret.visual)?;
            root.Children()?.InsertAtTop(&tools.visual)?;
            caret.visual.SetIsVisible(false)?;
            target.SetRoot(&root)?;
            Ok(Sheet { id, h, _target: target, page, tools, caret, at, size, scale, scroll: 0.0, follow: true, over: false, open: false, sure: false })
        };
        make().inspect_err(|_| win::off_desk(h))
    }
    fn go(&mut self, at: (i32, i32), size: (i32, i32)) {
        if (self.at, self.size) != (at, size) {
            (self.at, self.size) = (at, size);
            win::place(self.h, at.0, at.1, size.0, size.1);
        }
    }
    /// Pixels of the desktop as units of the note.
    fn point(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.at.0) as f32 / self.scale, (y - self.at.1) as f32 / self.scale)
    }
    fn paint(&mut self, gfx: &Gfx, n: &Note, edit: Option<&TextBox>, unsaved: bool) -> Result<()> {
        let (w, h) = n.size();
        let paper = PAPER[n.colour as usize % PAPER.len()];
        let area = desk::text_area((w, h));
        let text = edit.map_or_else(|| n.text.clone(), TextBox::display_text);
        let page = Page { text: &text, size: SIZE, weight: WEIGHT, width: area.w };
        let caret = edit.filter(|_| !n.rolled).map(|t| gfx.shared.page_caret(&page, t.display_caret()));
        let total = gfx.shared.page_height(&page);
        let seen = caret.filter(|_| self.follow).map_or((self.scroll, self.scroll), |c| (c.y, c.bottom()));
        self.scroll = desk::scrolled(self.scroll, seen, area.h, total);
        let y = area.y - self.scroll;
        let marks = |r: (usize, usize)| gfx.shared.page_pieces(&page, r).into_iter().map(move |p| p.offset(area.x, y));
        self.page.paint(w, h, self.scale, |p| {
            p.fill(p.area(), 0.0, paper);
            if n.rolled {
                let title = n.title().unwrap_or_default();
                let align = if starts_rtl(&title) { Align::Right } else { Align::Left };
                return p.text(&title, rect(MARGIN, 0.0, w - 2.0 * MARGIN, h), TextStyle { size: SIZE, weight: WEIGHT, align, color: INK, wrap: false });
            }
            p.clip(rect(0.0, area.y, w, area.h));
            if let Some(t) = edit {
                let chosen = if t.composing() { (0, 0) } else { t.selection() };
                // A chosen line that is empty shows too.
                marks(chosen).for_each(|m| p.fill(rect(m.x, m.y, m.w.max(4.0), m.h), 2.0, INK.alpha(0.2)));
                t.preedit_range().into_iter().flat_map(marks).for_each(|m| p.fill(rect(m.x, m.bottom() - 2.0, m.w, 1.5), 0.0, INK));
            }
            p.page(&page, area.x, y, INK);
            p.unclip();
        })?;
        let shown = caret.map(|c| c.offset(area.x, y)).filter(|c| edit.is_some_and(|t| t.caret == t.anchor || t.composing()) && c.bottom() > area.y && c.y < area.bottom());
        self.caret.visual.SetIsVisible(shown.is_some())?;
        if let Some(c) = shown {
            let k = self.scale;
            self.caret.place(rect(c.x * k, c.y * k, 1.5 * k, c.h * k))?;
            win::caret(self.h, (c.x * k) as i32, (c.y * k) as i32, (c.h * k) as i32);
        }
        let (over, open, sure) = (self.over || edit.is_some() || self.open, self.open, self.sure);
        self.tools.paint(w, h, self.scale, |p| tools(p, n, paper, over, open, sure, unsaved))
    }
}
/// What lies over the page while the pointer is there.
fn tools(p: &mut Painter, n: &Note, paper: Color, over: bool, open: bool, sure: bool, unsaved: bool) {
    let (w, h) = n.size();
    if unsaved {
        // It stays until the file is written.
        p.circle(MARGIN / 2.0 + 2.0, STRIP / 2.0, 4.0, WARN);
    }
    if !over {
        return;
    }
    let ink = INK.alpha(0.8);
    for (part, r) in desk::buttons(w, open) {
        // A long title does not show through.
        p.fill(r, 0.0, paper);
        let icon = |sign: char, c: Color| p.icon(sign, r, 13.0, c);
        match part {
            Part::Add => icon(g::ADD, ink),
            Part::More => icon(if open { g::CLOSE } else { g::MORE }, ink),
            Part::Lock => icon(if n.locked { g::UNPIN } else { g::PIN }, ink),
            Part::Remove => icon(g::DELETE, if sure { WARN } else { ink }),
            Part::Colour(i) => {
                let (x, y) = r.center_point();
                let size = (r.w / 2.0 - 2.0).min(8.0);
                p.circle(x, y, size + 1.0, INK.alpha(if i == n.colour { 1.0 } else { 0.4 }));
                p.circle(x, y, if i == n.colour { size - 1.0 } else { size }, PAPER[i as usize % PAPER.len()]);
            }
            Part::Move | Part::Text | Part::Size => {}
        }
    }
    if !n.locked && !n.rolled {
        for (x, y) in [(6.0, 6.0), (11.0, 6.0), (6.0, 11.0)] {
            p.circle(w - x, h - y, 1.2, INK.alpha(0.5));
        }
    }
}

enum Grab {
    Move(u64, (i32, i32)),
    /// Where the pointer was, and how large the note.
    Size(u64, (i32, i32), (f32, f32)),
    Text(u64),
    /// Pressed on a button. It counts when it is let go there.
    Button(u64, Part),
}

struct Notes {
    gfx: Rc<Gfx>,
    host: isize,
    desk: Desk,
    places: Vec<Place>,
    sheets: Vec<Sheet>,
    edit: Option<(u64, TextBox, History)>,
    grab: Option<Grab>,
    /// The last press, to know a second one that follows it.
    press: Option<(Instant, i32, i32)>,
    /// Where the caret wants to be on its way up or down.
    column: Option<f32>,
    writer: Writer,
    save: Option<Instant>,
    /// The last try to write the file went wrong, as far as is known.
    unsaved: bool,
    /// When a try that went right would have been heard of.
    sure: Option<Instant>,
    lay: Option<Instant>,
    /// The screens have changed.
    place: Option<Instant>,
    quit: bool,
}

/// Started again, it ends the one that runs.
pub fn start() -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let options = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
    let _queue: DispatcherQueueController = unsafe { CreateDispatcherQueueController(options)? };
    win::register()?;
    let Some(host) = win::desk_host()? else { return Ok(()) };
    let writer = Writer::new(move |_| {
        FAILED.store(true, Relaxed);
        win::nudge(host);
    });
    let desk = store::load(&util::data_dir().join(FILE));
    let mut n = Notes {
        gfx: Gfx::new()?,
        host,
        desk,
        places: places(),
        sheets: vec![],
        edit: None,
        grab: None,
        press: None,
        column: None,
        writer,
        save: None,
        unsaved: false,
        sure: None,
        lay: None,
        place: None,
        quit: false,
    };
    if n.desk.notes.iter().all(|n| n.archived) {
        n.add(None);
    }
    n.arrange();
    desktop::watch_front(|| win::push(Ev::Shell(HSHELL_WINDOWACTIVATED, 0)));
    n.run();
    Ok(())
}

impl Notes {
    fn run(&mut self) {
        while !self.quit {
            let next = [self.save, self.sure, self.lay, self.place].into_iter().flatten().min();
            unsafe {
                let mut m = MSG::default();
                // See `App::main_loop`: only this way of waiting sends what was changed to the compositor.
                match next {
                    Some(t) => drop(SetTimer(Some(hwnd(self.host)), 1, t.saturating_duration_since(Instant::now()).as_millis() as u32 + 1, None)),
                    None => drop(KillTimer(Some(hwnd(self.host)), 1)),
                }
                if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                    break;
                }
                loop {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                    if !PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                    self.quit |= m.message == WM_QUIT;
                }
            }
            while let Some(e) = win::next() {
                self.event(e);
            }
            if FAILED.swap(false, Relaxed) {
                (self.unsaved, self.sure) = (true, None);
                self.save = Some(Instant::now() + AGAIN);
                self.paint_all();
            }
            let now = Instant::now();
            let due = |t: &mut Option<Instant>| t.take_if(|t| *t <= now).is_some();
            if due(&mut self.save) {
                self.write();
            }
            if due(&mut self.sure) {
                self.unsaved = false;
                self.paint_all();
            }
            if due(&mut self.place) {
                if self.grab.is_some() {
                    self.place = Some(now + SETTLE);
                } else {
                    self.gfx.recover();
                    self.places = places();
                    self.arrange();
                }
            }
            if due(&mut self.lay) {
                win::lay();
            }
        }
        self.leave();
        if self.save.is_some() {
            self.write();
        }
        store::finish_writing();
        self.sheets.drain(..).for_each(|s| win::off_desk(s.h));
    }
    fn write(&mut self) {
        if let Some((id, t, _)) = &self.edit {
            if let Some(n) = self.desk.get_mut(*id) {
                n.text.clone_from(&t.text);
            }
        }
        if self.unsaved {
            self.sure = Some(Instant::now() + 2 * SAVE);
        }
        if self.writer.save(util::data_dir().join(FILE), &self.desk).is_err() {
            FAILED.store(true, Relaxed);
        }
    }
    fn changed(&mut self) {
        // Somebody who never stops typing is not to lose it all.
        self.save.get_or_insert_with(|| Instant::now() + SAVE);
    }

    /// Bring the windows in line with the notes and the screens.
    fn arrange(&mut self) {
        let screens: Vec<Screen> = self.places.iter().map(|p| p.screen.clone()).collect();
        let shown = self.desk.shown(&screens);
        // All screens can be gone for a moment while they change.
        if shown.is_empty() && self.places.is_empty() {
            return;
        }
        let (keep, gone): (Vec<_>, Vec<_>) = self.sheets.drain(..).partition(|s| shown.iter().any(|p| p.id == s.id));
        self.sheets = keep;
        gone.into_iter().for_each(|s| win::off_desk(s.h));
        for p in &shown {
            let Some(on) = self.places.iter().find(|o| o.screen.name == p.screen) else { continue };
            let px = |v: f32| (v * on.scale).round() as i32;
            let (at, size) = ((on.left + px(p.rect.x), on.top + px(p.rect.y)), (px(p.rect.w), px(p.rect.h)));
            match self.sheets.iter_mut().find(|s| s.id == p.id) {
                Some(s) => {
                    s.scale = on.scale;
                    s.go(at, size);
                }
                // One that cannot be shown is still in the file.
                None => self.sheets.extend(Sheet::new(&self.gfx, p.id, at, size, on.scale)),
            }
        }
        self.paint_all();
        win::lay();
        self.sheets.iter().for_each(|s| win::visible(s.h, true));
    }
    fn paint_all(&mut self) {
        (0..self.sheets.len()).for_each(|i| self.paint(i));
    }
    fn paint(&mut self, i: usize) {
        let s = &mut self.sheets[i];
        let Some(n) = self.desk.get(s.id) else { return };
        let edit = self.edit.as_ref().filter(|e| e.0 == s.id).map(|e| &e.1);
        if s.paint(&self.gfx, n, edit, self.unsaved).is_err() && self.gfx.recover() {
            let _ = self.sheets[i].paint(&self.gfx, n, edit, self.unsaved);
        }
    }
    fn repaint(&mut self, id: u64) {
        if let Some(i) = self.sheets.iter().position(|s| s.id == id) {
            self.sheets[i].follow = true;
            self.paint(i);
        }
    }

    fn event(&mut self, e: Ev) {
        match e {
            Ev::Move(h, x, y) => self.moved(h, x, y),
            Ev::Leave(h) => {
                if let Some(i) = self.index(h) {
                    self.sheets[i].over = false;
                    self.sheets[i].sure = false;
                    self.paint(i);
                }
            }
            Ev::Press(h, b, x, y) => self.press(h, b, x, y),
            Ev::Release(_, Button::Left, x, y) => self.release(x, y),
            // A finger does what the mouse does.
            Ev::Touch(h, Touch::Down, x, y) => {
                win::focus(h);
                self.press(h, Button::Left, x, y);
            }
            Ev::Touch(h, Touch::Move, x, y) => self.moved(h, x, y),
            Ev::Touch(_, Touch::Up, x, y) => self.release(x, y),
            Ev::Touch(_, Touch::Lost, ..) => self.grab = None,
            Ev::Lost if !win::captured() => self.grab = None,
            Ev::Wheel(h, turn, ..) => {
                if let Some(i) = self.index(h) {
                    let s = &mut self.sheets[i];
                    let view = s.size.1 as f32 / s.scale - STRIP;
                    let Some(n) = self.desk.get(s.id).filter(|n| !n.rolled) else { return };
                    let area = desk::text_area(n.size());
                    let total = self.gfx.shared.page_height(&Page { text: &n.text, size: SIZE, weight: WEIGHT, width: area.w });
                    s.follow = false;
                    s.scroll = (s.scroll + turn.distance(win::wheel_lines(), view)).clamp(0.0, (total - area.h).max(0.0));
                    self.paint(i);
                }
            }
            Ev::Key(k) => self.key(VIRTUAL_KEY(k)),
            Ev::Char(c) => match c {
                '\r' => self.change(|t| t.insert("\n")),
                // The others come with Ctrl.
                c if c == '\t' || !c.is_control() => self.change(|t| t.insert(c.encode_utf8(&mut [0; 4]))),
                _ => {}
            },
            Ev::Ime(Ime::Commit(s)) => self.change(|t| t.commit_preedit(&s)),
            Ev::Ime(Ime::Preedit(s, at)) => self.change(|t| t.set_preedit(&s, at)),
            Ev::Ime(Ime::End) => self.change(TextBox::end_preedit),
            Ev::Active(h, false) if self.index(h).is_some_and(|i| self.writes(self.sheets[i].id)) => self.leave(),
            Ev::Shell(HSHELL_WINDOWACTIVATED, _) => {
                win::lay();
                if desktop::is_desktop(smooth_platform::wins::foreground()) {
                    self.lay = Some(Instant::now() + SETTLE);
                }
            }
            Ev::Display | Ev::Explorer | Ev::Resumed => self.place = Some(Instant::now() + SETTLE * 2),
            // The work area among others.
            Ev::Settings(what) if what == SPI_SETWORKAREA.0 => self.place = Some(Instant::now() + SETTLE),
            Ev::Ending => {
                self.leave();
                self.write();
                self.save = None;
                store::finish_writing();
            }
            Ev::Call(Call::Quit) => self.quit = true,
            _ => {}
        }
    }
    fn index(&self, h: isize) -> Option<usize> {
        self.sheets.iter().position(|s| s.h == h)
    }
    fn writes(&self, id: u64) -> bool {
        self.edit.as_ref().is_some_and(|e| e.0 == id)
    }

    fn moved(&mut self, h: isize, x: i32, y: i32) {
        match self.grab {
            None => {
                let Some(i) = self.index(h) else { return };
                let s = &mut self.sheets[i];
                let Some(n) = self.desk.get(s.id) else { return };
                let (x, y) = s.point(x, y);
                win::text_cursor(!n.locked && desk::part_at(n, s.open, (x, y)) == Part::Text);
                if !std::mem::replace(&mut s.over, true) {
                    self.paint(i);
                }
            }
            Some(Grab::Move(id, grip)) => {
                let Some(i) = self.sheets.iter().position(|s| s.id == id) else { return };
                let at = (x - grip.0, y - grip.1);
                let at = if win::held(VK_MENU) { at } else { self.snapped(i, at) };
                let size = self.sheets[i].size;
                self.sheets[i].go(at, size);
            }
            Some(Grab::Size(id, from, was)) => {
                let Some(i) = self.sheets.iter().position(|s| s.id == id) else { return };
                let k = self.sheets[i].scale;
                let size = ((was.0 + (x - from.0) as f32 / k).clamp(LEAST.0, MOST.0), (was.1 + (y - from.1) as f32 / k).clamp(LEAST.1, MOST.1));
                let Some(n) = self.desk.get_mut(id) else { return };
                (n.w, n.h) = size;
                let at = self.sheets[i].at;
                self.sheets[i].go(at, ((size.0 * k).round() as i32, (size.1 * k).round() as i32));
                self.paint(i);
            }
            Some(Grab::Text(id)) => {
                let to = self.character(id, x, y);
                self.choose(|t| t.place(to, true));
            }
            Some(Grab::Button(..)) => {}
        }
    }
    /// Cling to the edges of the screen and of the other notes there.
    fn snapped(&self, i: usize, at: (i32, i32)) -> (i32, i32) {
        let s = &self.sheets[i];
        let on = util::monitor_at(at.0 + s.size.0 / 2, at.1 + s.size.1 / 2);
        let Some(p) = self.places.iter().find(|p| p.monitor == on) else { return at };
        let units = |at: (i32, i32), size: (i32, i32)| rect((at.0 - p.left) as f32 / p.scale, (at.1 - p.top) as f32 / p.scale, size.0 as f32 / p.scale, size.1 as f32 / p.scale);
        let all = rect(0.0, 0.0, p.screen.w, p.screen.h);
        let others: Vec<Rect> = self.sheets.iter().filter(|o| o.id != s.id).map(|o| units(o.at, o.size)).filter(|r| all.contains(r.cx(), r.cy())).collect();
        let (x, y) = desk::snap(units(at, s.size), (p.screen.w, p.screen.h), &others, 8.0);
        (p.left + (x * p.scale).round() as i32, p.top + (y * p.scale).round() as i32)
    }
    fn press(&mut self, h: isize, b: Button, x: i32, y: i32) {
        let Some(i) = self.index(h) else { return };
        let id = self.sheets[i].id;
        if b == Button::Right {
            self.sheets[i].open ^= true;
            return self.paint(i);
        }
        if b != Button::Left {
            return;
        }
        let now = Instant::now();
        let near = |p: (Instant, i32, i32)| (now - p.0).as_millis() <= unsafe { GetDoubleClickTime() } as u128 && (x - p.1).abs() <= 4 && (y - p.2).abs() <= 4;
        let twice = self.press.take().is_some_and(near);
        // A third one begins anew.
        self.press = (!twice).then_some((now, x, y));
        win::on_top_of_desk(h);
        let s = &self.sheets[i];
        let Some(n) = self.desk.get(id) else { return };
        let (part, locked, size, at) = (desk::part_at(n, s.open, s.point(x, y)), n.locked, (n.w, n.h), s.at);
        if part != Part::Remove {
            self.sheets[i].sure = false;
        }
        win::capture(Some(h));
        match part {
            Part::Move if twice => self.roll(id),
            Part::Move if !locked => self.grab = Some(Grab::Move(id, (x - at.0, y - at.1))),
            Part::Size => self.grab = Some(Grab::Size(id, (x, y), size)),
            Part::Text if !locked => {
                self.write_in(id);
                let to = self.character(id, x, y);
                if twice {
                    self.choose(|t| {
                        t.place(to, false);
                        t.go(Move::WordRight, false);
                        t.go(Move::WordLeft, true);
                    });
                } else {
                    self.choose(|t| t.place(to, win::held(VK_SHIFT)));
                    self.grab = Some(Grab::Text(id));
                }
            }
            Part::Move | Part::Text => {}
            button => self.grab = Some(Grab::Button(id, button)),
        }
    }
    fn release(&mut self, x: i32, y: i32) {
        let grab = self.grab.take();
        win::capture(None);
        match grab {
            Some(Grab::Move(id, _)) => {
                let Some(s) = self.sheets.iter().find(|s| s.id == id) else { return };
                let on = util::monitor_at(s.at.0 + s.size.0 / 2, s.at.1 + s.size.1 / 2);
                let Some(p) = self.places.iter().find(|p| p.monitor == on) else { return };
                let (x, y) = ((s.at.0 - p.left) as f32 / p.scale, (s.at.1 - p.top) as f32 / p.scale);
                self.desk.put(id, &p.screen.name, x, y);
                self.changed();
                // It may be on a screen with another scale now.
                self.arrange();
            }
            Some(Grab::Size(..)) => self.changed(),
            Some(Grab::Button(id, part)) => {
                let Some(s) = self.sheets.iter().find(|s| s.id == id) else { return };
                if self.desk.get(id).is_some_and(|n| desk::part_at(n, s.open, s.point(x, y)) == part) {
                    self.act(id, part);
                }
            }
            Some(Grab::Text(_)) | None => {}
        }
    }
    fn act(&mut self, id: u64, part: Part) {
        let writes = self.writes(id);
        let (Some(i), Some(n)) = (self.sheets.iter().position(|s| s.id == id), self.desk.get_mut(id)) else { return };
        match part {
            Part::Add => return self.add(Some(id)),
            Part::More => {
                self.sheets[i].open ^= true;
                return self.paint(i);
            }
            Part::Colour(c) => n.colour = c,
            Part::Lock => {
                n.locked ^= true;
                if n.locked && writes {
                    self.leave();
                }
            }
            // Without a word in it there is nothing to ask about.
            Part::Remove if !self.sheets[i].sure && !(n.text.trim().is_empty() && !writes) => {
                self.sheets[i].sure = true;
                return self.paint(i);
            }
            Part::Remove => {
                // It stays in the file.
                n.archived = true;
                if writes {
                    self.leave();
                }
                self.arrange();
            }
            Part::Move | Part::Text | Part::Size => return,
        }
        self.repaint(id);
        self.changed();
    }
    fn roll(&mut self, id: u64) {
        if self.writes(id) {
            self.leave();
        }
        if let Some(n) = self.desk.get_mut(id) {
            n.rolled ^= true;
        }
        self.arrange();
        self.changed();
    }
    /// A new one, on the screen of another if there is one, ready to be written in.
    fn add(&mut self, beside: Option<u64>) {
        self.leave();
        let screens: Vec<Screen> = self.places.iter().map(|p| p.screen.clone()).collect();
        let on = beside.and_then(|id| self.desk.shown(&screens).into_iter().find(|p| p.id == id)).map_or(String::new(), |p| p.screen);
        let Some(id) = self.desk.add(&screens, &on) else { return };
        self.arrange();
        self.changed();
        if beside.is_some() {
            self.write_in(id);
            if let Some(s) = self.sheets.iter().find(|s| s.id == id) {
                win::focus(s.h);
            }
        }
    }

    /// Begin to write in a note.
    fn write_in(&mut self, id: u64) {
        if self.writes(id) {
            return;
        }
        self.leave();
        if let Some(n) = self.desk.get(id) {
            self.edit = Some((id, TextBox::page(&n.text), History::default()));
            self.repaint(id);
        }
    }
    fn leave(&mut self) {
        let Some((id, t, _)) = self.edit.take() else { return };
        self.column = None;
        if let Some(n) = self.desk.get_mut(id).filter(|n| n.text != t.text) {
            n.text = t.text;
            self.changed();
        }
        if let Some(s) = self.sheets.iter().find(|s| s.id == id) {
            win::cancel_ime(s.h);
        }
        self.repaint(id);
    }
    fn change(&mut self, f: impl FnOnce(&mut TextBox)) {
        let Some((id, t, h)) = &mut self.edit else { return };
        let (id, was) = (*id, t.clone());
        f(t);
        if was.text != t.text {
            if let Some(n) = self.desk.get_mut(id) {
                n.text.clone_from(&t.text);
            }
            h.note(was, t);
            self.changed();
        }
        self.column = None;
        self.repaint(id);
    }
    /// Move the caret, and nothing else.
    fn choose(&mut self, f: impl FnOnce(&mut TextBox)) {
        let Some((id, t, _)) = &mut self.edit else { return };
        f(t);
        let id = *id;
        self.column = None;
        self.repaint(id);
    }
    /// The character at a point of the desktop.
    fn character(&self, id: u64, x: i32, y: i32) -> usize {
        let (Some(s), Some(n), Some((_, t, _))) = (self.sheets.iter().find(|s| s.id == id), self.desk.get(id), &self.edit) else { return 0 };
        let (area, (x, y)) = (desk::text_area(n.size()), s.point(x, y));
        self.gfx.shared.page_at(&Page { text: &t.text, size: SIZE, weight: WEIGHT, width: area.w }, (x - area.x, y - area.y + s.scroll))
    }
    /// A line up or down, in the same column as far as there is one.
    fn line(&mut self, down: bool, select: bool) {
        let Some((id, t, _)) = &mut self.edit else { return };
        let Some(n) = self.desk.get(*id) else { return };
        let (id, sh) = (*id, &self.gfx.shared);
        let page = Page { text: &t.text.clone(), size: SIZE, weight: WEIGHT, width: desk::text_area(n.size()).w };
        let c = sh.page_caret(&page, t.caret);
        let x = self.column.unwrap_or(c.x);
        let y = if down { c.bottom() + c.h / 2.0 } else { c.y - c.h / 2.0 };
        let to = match () {
            _ if y < 0.0 => 0,
            _ if y > sh.page_height(&page) => t.len(),
            _ => sh.page_at(&page, (x, y)),
        };
        t.place(to, select);
        self.column = Some(x);
        self.repaint(id);
    }
    fn key(&mut self, k: VIRTUAL_KEY) {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        // AltGr is both at once, and makes letters.
        let ctrl = ctrl && !win::held(VK_MENU);
        if ctrl && k == VK_N {
            let id = self.edit.as_ref().map(|e| e.0).or_else(|| self.sheets.last().map(|s| s.id));
            return self.add(id);
        }
        let Some((id, t, h)) = &mut self.edit else { return };
        let id = *id;
        if t.composing() {
            return;
        }
        match k {
            VK_ESCAPE => self.leave(),
            VK_UP | VK_DOWN => self.line(k == VK_DOWN, shift),
            VK_LEFT | VK_RIGHT => {
                // To the side the key points to, which is further in a text that is read from the right.
                let on = (k == VK_RIGHT) != starts_rtl(&t.text);
                self.choose(|t| {
                    t.go(
                        match (on, ctrl) {
                            (true, false) => Move::Right,
                            (true, true) => Move::WordRight,
                            (false, false) => Move::Left,
                            (false, true) => Move::WordLeft,
                        },
                        shift,
                    )
                });
            }
            VK_HOME if ctrl => self.choose(|t| t.place(0, shift)),
            VK_END if ctrl => self.choose(|t| t.place(t.len(), shift)),
            VK_HOME => self.choose(|t| t.go(Move::Start, shift)),
            VK_END => self.choose(|t| t.go(Move::End, shift)),
            VK_BACK => self.change(|t| t.delete(if ctrl { Move::WordLeft } else { Move::Left })),
            VK_DELETE => self.change(|t| t.delete(if ctrl { Move::WordRight } else { Move::Right })),
            VK_A if ctrl => self.choose(TextBox::select_all),
            VK_C | VK_X if ctrl => {
                let s = t.selected();
                // Other programs expect the line breaks of Windows.
                if !s.is_empty() && clipboard::write(self.host, &Clip::Text(s.replace('\n', "\r\n"))) && k == VK_X {
                    self.change(|t| t.insert(""));
                }
            }
            VK_V if ctrl => {
                if let Some(s) = clipboard::read_text(self.host) {
                    self.change(|t| t.insert(&s));
                }
            }
            VK_Z | VK_Y if ctrl => {
                let back = k == VK_Z && !shift;
                if h.step(t, back) {
                    if let Some(n) = self.desk.get_mut(id) {
                        n.text.clone_from(&t.text);
                    }
                    self.changed();
                    self.repaint(id);
                }
            }
            _ => {}
        }
    }
}
