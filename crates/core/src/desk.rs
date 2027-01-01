//! What lies on the desktop: notes for now, and where they go when the screens change.
//!
//! A thing remembers the screen it was put on and its place there, both counted from the corner of the free part of that screen and in
//! units at 100 %. So it survives another scale, and a screen that is gone: until it is back, the thing is shown elsewhere, and only
//! moving it by hand gives it a new home.
use crate::{rect, Rect};
use serde::{Deserialize, Serialize};

/// Of a new note, and the least and the most it can be made.
pub const SIZE: (f32, f32) = (240.0, 220.0);
pub const LEAST: (f32, f32) = (160.0, 96.0);
pub const MOST: (f32, f32) = (900.0, 900.0);
/// What is left of a note that is rolled up, and what has to stay in reach of any.
pub const STRIP: f32 = 36.0;
/// Between things, and to the edge.
pub const GAP: f32 = 16.0;
const TITLE: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Paper,
    Glass,
    Plain,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub id: u64,
    pub text: String,
    pub look: Look,
    /// Which of the colours of that look.
    pub colour: u8,
    /// The path of the device, as in `bar.screens`.
    pub screen: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rolled: bool,
    pub locked: bool,
    /// Left out of pictures of the screen.
    pub private: bool,
    /// Put away, but still found by the search.
    pub archived: bool,
}
impl Default for Note {
    fn default() -> Self {
        Note { id: 0, text: String::new(), look: Look::Paper, colour: 0, screen: String::new(), x: GAP, y: GAP, w: SIZE.0, h: SIZE.1, rolled: false, locked: false, private: false, archived: false }
    }
}
impl Note {
    /// Its first line that says something.
    pub fn title(&self) -> Option<String> {
        let line = self.text.lines().map(str::trim).find(|l| !l.is_empty())?;
        Some(if line.chars().count() > TITLE { line.chars().take(TITLE - 1).collect::<String>().trim_end().to_string() + "…" } else { line.into() })
    }
    /// What it takes up on the screen.
    pub fn size(&self) -> (f32, f32) {
        // A file can be edited by hand, and a number in it can be none.
        let within = |v: f32, least: f32, most: f32, new: f32| if v.is_finite() { v.clamp(least, most) } else { new };
        let (w, h) = (within(self.w, LEAST.0, MOST.0, SIZE.0), within(self.h, LEAST.1, MOST.1, SIZE.1));
        (w, if self.rolled { STRIP } else { h })
    }
}

/// A screen as far as it matters here: the size of its free part in units.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub w: f32,
    pub h: f32,
    pub primary: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Desk {
    pub notes: Vec<Note>,
}
impl Desk {
    pub fn get(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }
    pub fn get_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }
    /// A new one where there is room, in the look of the last.
    pub fn add(&mut self, screens: &[Screen], on: &str) -> Option<u64> {
        let s = screens.iter().find(|s| s.name == on).or_else(|| main(screens))?;
        let taken: Vec<Rect> = self.shown(screens).into_iter().filter(|p| p.screen == s.name).map(|p| p.rect).collect();
        let (x, y) = room(s, SIZE, &taken);
        let id = self.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        let (look, colour) = self.notes.last().map_or(Default::default(), |n| (n.look, n.colour));
        self.notes.push(Note { id, look, colour, screen: s.name.clone(), x, y, ..Default::default() });
        Some(id)
    }
    pub fn copy(&mut self, id: u64) -> Option<u64> {
        let mut n = self.get(id)?.clone();
        n.id = self.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        (n.x, n.y, n.archived, n.locked) = (n.x + GAP, n.y + GAP, false, false);
        let id = n.id;
        self.notes.push(n);
        Some(id)
    }
    /// Somebody moved it, so this is its home now.
    pub fn put(&mut self, id: u64, screen: &str, x: f32, y: f32) {
        if let Some(n) = self.get_mut(id).filter(|n| !n.locked) {
            (n.screen, n.x, n.y) = (screen.into(), x, y);
        }
    }
    /// Where everything is to be shown on the screens that are there. The last one is on top. Nothing is written down by this.
    pub fn shown(&self, screens: &[Screen]) -> Vec<Placed> {
        let Some(main) = main(screens) else { return vec![] };
        self.notes
            .iter()
            .filter(|n| !n.archived)
            .map(|n| {
                let s = screens.iter().find(|s| s.name == n.screen);
                let (w, h) = n.size();
                let (x, y) = reach((n.x, n.y), (w, h), s.unwrap_or(main));
                Placed { id: n.id, screen: s.unwrap_or(main).name.clone(), rect: rect(x, y, w, h), away: s.is_none() }
            })
            .collect()
    }
    /// Those with all of these words, the archived ones last.
    pub fn find(&self, words: &str) -> Vec<&Note> {
        let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
        let mut v: Vec<&Note> = self
            .notes
            .iter()
            .filter(|n| {
                !words.is_empty() && {
                    let t = n.text.to_lowercase();
                    words.iter().all(|w| t.contains(w))
                }
            })
            .collect();
        v.sort_by_key(|n| n.archived);
        v
    }
}

/// What there is to take hold of on a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The strip at the top.
    Move,
    Text,
    /// The lower right corner.
    Size,
    Add,
    More,
    /// What `More` shows in the strip.
    Colour(u8),
    Lock,
    Remove,
}
pub const COLOURS: u8 = 5;
/// Around the text, and below it.
pub const MARGIN: f32 = 18.0;
const BUTTON: f32 = 28.0;
const CORNER: f32 = 18.0;

/// Where the text of a note goes.
pub fn text_area((w, h): (f32, f32)) -> Rect {
    rect(MARGIN, STRIP, (w - 2.0 * MARGIN).max(1.0), (h - STRIP - MARGIN * 0.75).max(1.0))
}
/// The buttons in the strip, from left to right. `open`: with what `More` shows.
pub fn buttons(w: f32, open: bool) -> Vec<(Part, Rect)> {
    let y = (STRIP - BUTTON) / 2.0;
    if !open {
        let at = |n: f32| rect(w - 4.0 - n * BUTTON, y, BUTTON, BUTTON);
        return vec![(Part::Add, at(2.0)), (Part::More, at(1.0))];
    }
    let all = (0..COLOURS).map(Part::Colour).chain([Part::Lock, Part::Remove, Part::More]);
    // A narrow note has narrow buttons.
    let one = ((w - 8.0) / (COLOURS as f32 + 3.0)).min(BUTTON);
    let left = w - 4.0 - one * (COLOURS as f32 + 3.0);
    all.enumerate().map(|(i, p)| (p, rect(left + i as f32 * one, y, one, BUTTON))).collect()
}
/// What is at a point of a note.
pub fn part_at(n: &Note, open: bool, (x, y): (f32, f32)) -> Part {
    let (w, h) = n.size();
    if let Some((p, _)) = buttons(w, open).into_iter().find(|(_, r)| r.contains(x, y)) {
        return p;
    }
    match () {
        _ if n.rolled || y < STRIP => Part::Move,
        _ if !n.locked && x > w - CORNER && y > h - CORNER => Part::Size,
        _ => Part::Text,
    }
}
/// How far a text is moved up so that the caret, from `top` to `bottom`, can be seen in `view`.
pub fn scrolled(at: f32, (top, bottom): (f32, f32), view: f32, total: f32) -> f32 {
    at.min(top).max(bottom - view).clamp(0.0, (total - view).max(0.0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub id: u64,
    pub screen: String,
    pub rect: Rect,
    /// Its own screen is not there.
    pub away: bool,
}

fn main(screens: &[Screen]) -> Option<&Screen> {
    screens.iter().find(|s| s.primary).or(screens.first())
}
/// Close to where it belongs, but so that it can be taken hold of: its strip is on the screen, and a good part of its width.
fn reach((x, y): (f32, f32), (w, h): (f32, f32), s: &Screen) -> (f32, f32) {
    let (x, y) = (if x.is_finite() { x } else { GAP }, if y.is_finite() { y } else { GAP });
    let seen = (x + w).min(s.w) - x.max(0.0);
    let x = if seen >= (w / 3.0).min(s.w) { x } else { x.min(s.w - w).max(0.0) };
    let y = if y >= 0.0 && y + STRIP <= s.h { y } else { y.min(s.h - h).max(0.0) };
    (x, y)
}
/// The first place without anything in it: down the right side, then the next column. Where all is full, they lie in steps.
fn room(s: &Screen, (w, h): (f32, f32), taken: &[Rect]) -> (f32, f32) {
    let free = |x: f32, y: f32| taken.iter().all(|t| x >= t.right() + GAP || t.x >= x + w + GAP || y >= t.bottom() + GAP || t.y >= y + h + GAP);
    let mut x = s.w - GAP - w;
    while x >= GAP {
        let mut y = GAP;
        while y + h + GAP <= s.h {
            if free(x, y) {
                return (x, y);
            }
            y += GAP;
        }
        x -= w + GAP;
    }
    let step = (taken.len() % 8) as f32 * 2.0 * GAP;
    ((s.w - GAP - w - step).max(0.0), (GAP + step).min((s.h - h).max(0.0)))
}

/// What is dragged or made larger clings to edges nearby: those of the screen and those of its neighbours.
pub fn snap(r: Rect, (sw, sh): (f32, f32), others: &[Rect], within: f32) -> (f32, f32) {
    let near = |at: f32, size: f32, whole: f32, lines: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut best = (within, at);
        let mut to = |v: f32| {
            let d = (v - at).abs();
            if d < best.0 {
                best = (d, v);
            }
        };
        [GAP, whole - GAP - size].into_iter().for_each(&mut to);
        for (a, b) in lines {
            [a, b - size, b + GAP, a - GAP - size].into_iter().for_each(&mut to);
        }
        best.1
    };
    (near(r.x, r.w, sw, &mut others.iter().map(|o| (o.x, o.right()))), near(r.y, r.h, sh, &mut others.iter().map(|o| (o.y, o.bottom()))))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(name: &str, w: f32, h: f32, primary: bool) -> Screen {
        Screen { name: name.into(), w, h, primary }
    }
    fn two() -> Vec<Screen> {
        vec![screen("laptop", 1536.0, 912.0, true), screen("desk", 1920.0, 1040.0, false)]
    }
    #[test]
    fn a_note_goes_home_when_its_screen_is_back() {
        let mut d = Desk::default();
        let id = d.add(&two(), "desk").unwrap();
        d.put(id, "desk", 1500.0, 800.0);
        let home = d.shown(&two());
        let alone = d.shown(&two()[..1]);
        assert_eq!((alone[0].screen.as_str(), alone[0].away), ("laptop", true));
        assert!(alone[0].rect.right() <= 1536.0 + 240.0 * 2.0 / 3.0 && alone[0].rect.y + STRIP <= 912.0, "{alone:?}");
        assert_eq!(d.shown(&two()), home, "being shown elsewhere is not written down");
        // Moved by hand while it was away, it stays there.
        d.put(id, "laptop", 40.0, 50.0);
        assert_eq!((d.shown(&two())[0].screen.as_str(), d.shown(&two())[0].rect.x), ("laptop", 40.0));
    }
    #[test]
    fn every_note_can_be_taken_hold_of() {
        for (w, h) in [(1536.0, 912.0), (800.0, 600.0), (200.0, 120.0)] {
            let s = [screen("a", w, h, true)];
            for x in [-5000.0, -200.0, 0.0, 700.0, 9000.0, f32::NAN, f32::INFINITY] {
                for y in [-5000.0, -1.0, 0.0, 580.0, 9000.0, f32::NAN] {
                    for rolled in [false, true] {
                        let d = Desk { notes: vec![Note { screen: "a".into(), x, y, rolled, ..Default::default() }] };
                        let r = d.shown(&s)[0].rect;
                        assert!(r.y >= 0.0 && r.y + STRIP <= h && r.x < w && r.right() > 0.0, "{x} {y} on {w}x{h}: {r:?}");
                    }
                }
            }
        }
    }
    #[test]
    fn new_notes_do_not_cover_others() {
        let (mut d, s) = (Desk::default(), two());
        for _ in 0..12 {
            d.add(&s, "laptop").unwrap();
        }
        let all = d.shown(&s);
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                assert!(a.rect.x >= b.rect.right() || b.rect.x >= a.rect.right() || a.rect.y >= b.rect.bottom() || b.rect.y >= a.rect.bottom(), "{a:?} {b:?}");
            }
        }
        // Full, or too small for even one: still somewhere, and with no screen at all there is no note.
        for _ in 0..40 {
            d.add(&s, "laptop").unwrap();
        }
        assert!(Desk::default().add(&[screen("tiny", 100.0, 80.0, true)], "").is_some());
        assert_eq!(Desk::default().add(&[], ""), None);
    }
    #[test]
    fn locked_notes_stay() {
        let mut d = Desk::default();
        let id = d.add(&two(), "laptop").unwrap();
        d.get_mut(id).unwrap().locked = true;
        let was = d.clone();
        d.put(id, "desk", 1.0, 1.0);
        assert_eq!(d, was);
        let copy = d.copy(id).unwrap();
        assert!(copy != id && !d.get(copy).unwrap().locked);
    }
    #[test]
    fn edges_attract() {
        let s = (1536.0, 912.0);
        assert_eq!(snap(rect(20.0, 500.0, 240.0, 220.0), s, &[], 8.0), (16.0, 500.0));
        assert_eq!(snap(rect(1283.0, 678.0, 240.0, 220.0), s, &[], 8.0), (1280.0, 676.0));
        let other = [rect(600.0, 300.0, 240.0, 220.0)];
        assert_eq!(snap(rect(853.0, 304.0, 240.0, 220.0), s, &other, 8.0), (856.0, 300.0));
        assert_eq!(snap(rect(700.0, 100.0, 240.0, 120.0), s, &other, 8.0), (700.0, 100.0));
    }
    #[test]
    fn a_damaged_file_keeps_what_can_be_read() {
        let dir = std::env::temp_dir().join(format!("smooth-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("desk.json");
        std::fs::write(&p, r#"{"notes":[{"id":1,"text":"kept"},{"id":"no"},{"id":3,"w":null},{"id":4,"text":"also","look":"glass","later":1}]}"#).unwrap();
        let d: Desk = crate::store::load(&p);
        assert_eq!(d.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["kept", "also"]);
        assert!(p.with_extension("bad").exists());
        crate::store::save(&p, &d).unwrap();
        assert_eq!(crate::store::load::<Desk>(&p), d);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn every_part_can_be_reached() {
        for w in [LEAST.0, SIZE.0, MOST.0] {
            let mut n = Note { w, h: LEAST.1, ..Default::default() };
            for open in [false, true] {
                let all = buttons(w, open);
                for (p, r) in &all {
                    assert_eq!(part_at(&n, open, r.center_point()), *p, "{w}");
                    assert!(r.x >= 0.0 && r.right() <= w && r.w >= 16.0, "{w}: {r:?}");
                }
                assert!(all.windows(2).all(|p| p[0].1.right() <= p[1].1.x + 0.01));
            }
            assert_eq!(part_at(&n, false, (10.0, 10.0)), Part::Move);
            assert_eq!(part_at(&n, false, text_area(n.size()).center_point()), Part::Text);
            assert_eq!(part_at(&n, false, (w - 3.0, n.h - 3.0)), Part::Size);
            n.locked = true;
            assert_eq!(part_at(&n, false, (w - 3.0, n.h - 3.0)), Part::Text);
            n.rolled = true;
            assert_eq!(part_at(&n, false, (10.0, 20.0)), Part::Move);
        }
    }
    #[test]
    fn the_caret_stays_in_sight() {
        assert_eq!(scrolled(0.0, (0.0, 20.0), 100.0, 60.0), 0.0);
        assert_eq!(scrolled(0.0, (180.0, 200.0), 100.0, 300.0), 100.0);
        assert_eq!(scrolled(150.0, (40.0, 60.0), 100.0, 300.0), 40.0);
        assert_eq!(scrolled(150.0, (40.0, 60.0), 100.0, 90.0), 0.0, "what is deleted leaves no gap");
    }
    #[test]
    fn notes_are_found_by_all_words() {
        let n = |id, text: &str, archived| Note { id, text: text.into(), archived, ..Default::default() };
        let d = Desk { notes: vec![n(1, "Buy milk\nand BREAD", true), n(2, "bread recipe with Milk", false), n(3, "milk", false)] };
        assert_eq!(d.find("milk bread").iter().map(|n| n.id).collect::<Vec<_>>(), [2, 1]);
        assert!(d.find("  ").is_empty());
        assert_eq!(n(1, " \n  Zażółć \nx", false).title(), Some("Zażółć".into()));
    }
}
