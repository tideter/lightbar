//! Fenster-Vorschau beim Überfahren eines Taskleisten-Buttons: je Fenster der
//! App eine Live-Miniatur über die DWM-Thumbnail-API (die Grafikkarte
//! zeichnet, wir kopieren nichts), dazu Icon, Titel und Schließen-Knopf.
//!
//! Klick auf eine Miniatur aktiviert das Fenster, Mittelklick oder X schließt es.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::preview_media::{self, Action};
use crate::util::*;

const TIMER_HIDE: usize = 1;
const WM_MOUSELEAVE: u32 = 0x02A3;

// Logische Maße
const MAX_W: i32 = 240;
const MAX_H: i32 = 150;
const MIN_W: i32 = 160;
const PAD: i32 = 8;
const TITLE_H: i32 = 28;
const MEDIA_H: i32 = 36;
const ALL_ACTIONS: usize = preview_media::PREVIOUS | preview_media::TOGGLE | preview_media::NEXT;

static HWND_PREVIEW: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

struct Item {
    target: HWND,
    thumb: isize,
    title: String,
    /// Gesamte Kachel, Miniatur und X-Knopf (Client-Koordinaten).
    cell: RECT,
    thumb_rect: RECT,
    close_rect: RECT,
    /// Keine Live-Miniatur (minimiert/leer): großes Icon zeichnen.
    placeholder: bool,
}

struct State {
    items: Vec<Item>,
    icon: HICON,
    dpi: u32,
    font: HFONT,
    icons: HFONT,
    mouse: (i32, i32),
    tracking: bool,
    Anchor: RECT,
    Width: i32,
    ContentHeight: i32,
    MediaTicket: u32,
    MediaWanted: bool,
    MediaFlags: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| {
        let mut g = s.try_borrow_mut().ok()?;
        g.as_mut().map(f)
    })
}

fn hwnd() -> HWND {
    HWND_PREVIEW.load(Ordering::Relaxed)
}

pub fn visible() -> bool {
    let h = hwnd();
    unsafe { !h.is_null() && IsWindowVisible(h) != 0 }
}

/// Vorschau für die Fenster `targets` neben `anchor` (Button, Bildschirmkoordinaten).
pub unsafe fn show(targets: &[HWND], icon: HICON, anchor: RECT, dpi: u32, Media: Option<preview_media::Identity>) {
    let h = hwnd();
    let targets: Vec<HWND> = targets.iter().copied().filter(|&t| IsWindow(t) != 0).collect();
    if h.is_null() || targets.is_empty() {
        return;
    }
    KillTimer(h, TIMER_HIDE);
    let same = with(|s| s.items.iter().map(|i| i.target).eq(targets.iter().copied())).unwrap_or(false);
    if visible() && same {
        return;
    }
    StopMedia();
    release_thumbs();

    // Viele Fenster: erst kleinere Miniaturen, dann mehrere Reihen – und notfalls
    // noch kleiner, damit nichts über den Bildschirmrand ragt.
    let pad = px(dpi, PAD);
    let title_h = px(dpi, TITLE_H);
    // Platz neben der Leiste auf ihrem Bildschirm (auch Zweitleisten, jede Kante).
    let (room_w, room_h) = crate::display::room_near(anchor, px(dpi, 8));
    let n = targets.len() as i32;
    let min_w = px(dpi, 80);
    let cols = n.min(((room_w - px(dpi, 16)) / (min_w + 2 * pad)).max(1));
    let rows = (n + cols - 1) / cols;
    let fit = ((room_w - px(dpi, 16)) / cols - 2 * pad).max(min_w);
    let mut max_w = px(dpi, MAX_W).min(fit);
    let mut max_h = px(dpi, MAX_H) * max_w / px(dpi, MAX_W);
    let chrome = pad + title_h + pad / 2 + pad;
    let FooterRoom = if Media.is_some() { px(dpi, MEDIA_H) } else { 0 };
    let fit_h = ((room_h - px(dpi, 16) - FooterRoom) / rows - chrome).max(px(dpi, 24));
    if max_h > fit_h {
        max_w = (max_w * fit_h / max_h).max(px(dpi, 32));
        max_h = fit_h;
    }
    let cell_w = max_w.max(px(dpi, MIN_W).min(fit)) + 2 * pad;
    let close = px(dpi, 28);

    let mut items = Vec::with_capacity(targets.len());
    let mut thumb_h_max = 0;
    for (k, &target) in targets.iter().enumerate() {
        let mut thumb: isize = 0;
        let registered = DwmRegisterThumbnail(h, target, &mut thumb) == 0;
        let mut src: SIZE = zeroed();
        if registered {
            DwmQueryThumbnailSourceSize(thumb, &mut src);
        }
        // Minimierte Fenster: DWM hält ein verkleinertes Standbild bereit (z. B.
        // 200 × 93 bei einem 1872 × 872-Fenster, gleiches Seitenverhältnis) – das
        // zeigt auch Windows. Nur wenn gar kein Bild da ist (Größe 0, verborgene
        // Fenster) oder nur eine flache Titelleiste, kommt das App-Symbol.
        let stub = IsIconic(target) != 0 && src.cy < 40;
        let placeholder = !registered || src.cx <= 0 || src.cy <= 0 || stub;
        let (tw, th) = if placeholder {
            (max_w, max_h * 2 / 3)
        } else {
            let scale = (max_w as f32 / src.cx as f32).min(max_h as f32 / src.cy as f32);
            ((src.cx as f32 * scale) as i32, (src.cy as f32 * scale) as i32)
        };
        thumb_h_max = thumb_h_max.max(th);
        let x0 = (k as i32 % cols) * cell_w;
        let top = pad + title_h + pad / 2;
        items.push(Item {
            target,
            thumb: if registered { thumb } else { 0 },
            title: window_title(target),
            cell: RECT { left: x0, top: 0, right: x0 + cell_w, bottom: 0 },
            thumb_rect: RECT { left: x0 + (cell_w - tw) / 2, top, right: x0 + (cell_w - tw) / 2 + tw, bottom: top + th },
            close_rect: RECT { left: x0 + cell_w - pad - close, top: pad, right: x0 + cell_w - pad, bottom: pad + title_h },
            placeholder,
        });
    }
    // Reihen gleich hoch; Miniaturen in ihrer Reihe unten bündig.
    let row_h = pad + title_h + pad / 2 + thumb_h_max + pad;
    for (k, item) in items.iter_mut().enumerate() {
        let y0 = (k as i32 / cols) * row_h;
        item.cell.top = y0;
        item.cell.bottom = y0 + row_h;
        let off = y0 + thumb_h_max - (item.thumb_rect.bottom - item.thumb_rect.top);
        item.thumb_rect.top += off;
        item.thumb_rect.bottom += off;
        item.close_rect.top += y0;
        item.close_rect.bottom += y0;
    }
    let w = cell_w * cols;
    let hgt = row_h * rows;

    let Ticket = with(|s| {
        s.mouse = (-1, -1);
        s.Anchor = anchor;
        s.Width = w;
        s.ContentHeight = hgt;
        s.MediaWanted = Media.is_some();
        if s.dpi != dpi {
            DeleteObject(s.font);
            DeleteObject(s.icons);
            s.font = make_font(dpi, 12, FW_NORMAL);
            s.icons = icon_font(dpi, 10);
            s.dpi = dpi;
        }
        // Eigene Kopie: Das Gruppen-Icon der Leiste kann beim nächsten Einlesen
        // (refresh) zerstört werden, während die Vorschau noch offen ist.
        let copy = if icon.is_null() { null_mut() } else { CopyIcon(icon) };
        let old = std::mem::replace(&mut s.icon, copy);
        if !old.is_null() {
            DestroyIcon(old);
        }
        s.items = items;
        s.MediaTicket
    });

    let (x, y) = crate::display::place_near(anchor, w, hgt, px(dpi, 8), crate::display::Along::Center);
    // Beim Wechsel zwischen Buttons nur verschieben, sonst einblenden.
    if visible() {
        crate::anim::Finish(h);
        SetWindowPos(h, HWND_TOPMOST, x, y, w, hgt, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    } else {
        crate::anim::pop_in(h, x, y, w, hgt, crate::display::pop_offset(px(dpi, 12)));
    }

    with(|s| {
        for item in &s.items {
            if item.thumb == 0 {
                continue;
            }
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: item.thumb_rect,
                rcSource: zeroed(),
                opacity: 255,
                fVisible: (!item.placeholder) as BOOL,
                fSourceClientAreaOnly: 0,
            };
            DwmUpdateThumbnailProperties(item.thumb, &props);
        }
    });
    InvalidateRect(h, null(), 0);
    if let (Some(Ticket), Some(Identity)) = (Ticket, Media) {
        preview_media::Show(h, Ticket, Identity);
    }
}

fn StopMedia() {
    if with(|State| {
        State.MediaTicket = State.MediaTicket.wrapping_add(1);
        State.MediaFlags = 0;
        std::mem::take(&mut State.MediaWanted)
    }).unwrap_or(false) {
        preview_media::Hide();
    }
}

unsafe fn ApplyMedia(Window: HWND, Ticket: u32, Flags: usize) {
    let Some((Anchor, W, H, Dpi, Resize)) = with(|State| {
        if !State.MediaWanted || State.MediaTicket != Ticket || State.MediaFlags == Flags {
            return None;
        }
        let Before = State.MediaFlags & ALL_ACTIONS != 0;
        let After = Flags & ALL_ACTIONS != 0;
        State.MediaFlags = Flags;
        let H = State.ContentHeight + if After { px(State.dpi, MEDIA_H) } else { 0 };
        Some((State.Anchor, State.Width, H, State.dpi, Before != After))
    }).flatten() else { return };
    if Resize && IsWindowVisible(Window) != 0 {
        let (X, Y) = crate::display::place_near(Anchor, W, H, px(Dpi, 8), crate::display::Along::Center);
        crate::anim::Finish(Window);
        SetWindowPos(Window, HWND_TOPMOST, X, Y, W, H, SWP_NOACTIVATE);
    }
    InvalidateRect(Window, null(), 0);
}

fn MediaButtons(State: &State) -> impl Iterator<Item = (Action, RECT)> + '_ {
    let Size = px(State.dpi, 25);
    let Gap = px(State.dpi, 5);
    let Left = (State.Width - 3 * Size - 2 * Gap) / 2;
    let Top = State.ContentHeight + (px(State.dpi, MEDIA_H) - Size) / 2;
    [Action::Previous, Action::Toggle, Action::Next].into_iter().enumerate()
        .filter(move |_| State.MediaFlags & ALL_ACTIONS != 0)
        .map(move |(Index, Action)| {
            let X = Left + Index as i32 * (Size + Gap);
            (Action, RECT { left: X, right: X + Size, top: Top, bottom: Top + Size })
        })
}

unsafe fn DrawMedia(Dc: HDC, State: &State) {
    if State.MediaFlags & ALL_ACTIONS == 0 { return }
    let Line = RECT { left: px(State.dpi, 8), right: State.Width - px(State.dpi, 8),
        top: State.ContentHeight, bottom: State.ContentHeight + 1 };
    fill(Dc, &Line, rgb(57, 57, 57));
    let Unit = px(State.dpi, 1).max(1);
    let Size = px(State.dpi, 6);
    for (Action, Rect) in MediaButtons(State) {
        let Enabled = State.MediaFlags & Action.Flag() != 0;
        let Hover = Enabled && inside(&Rect, State.mouse.0, State.mouse.1);
        round(Dc, &Rect, if Hover { rgb(76, 80, 87) } else { rgb(53, 56, 61) }, px(State.dpi, 8));
        let Color = if Enabled { TEXT } else { rgb(125, 128, 132) };
        let X = (Rect.left + Rect.right) / 2;
        let Y = (Rect.top + Rect.bottom) / 2;
        let Top = Y - Size;
        let Bottom = Y + Size;
        let Vertical = |X| fill(Dc, &RECT { left: X, right: X + Unit, top: Top, bottom: Bottom }, Color);
        if matches!(Action, Action::Toggle) && State.MediaFlags & preview_media::PLAYING != 0 {
            Vertical(X - 3 * Unit);
            Vertical(X + 2 * Unit);
            continue;
        }
        let FaceLeft = matches!(Action, Action::Previous);
        let Shift = if matches!(Action, Action::Toggle) { Unit } else { 0 };
        let Start = if FaceLeft { X + Size - Unit } else { X - Size + Unit + Shift };
        let Tip = if FaceLeft { X - Size + Unit } else { X + Size - Unit + Shift };
        let Triangle = [POINT { x: Start, y: Top }, POINT { x: Start, y: Bottom }, POINT { x: Tip, y: Y }];
        let Brush = CreateSolidBrush(Color);
        if !Brush.is_null() {
            let PreviousBrush = SelectObject(Dc, Brush);
            let PreviousPen = SelectObject(Dc, GetStockObject(NULL_PEN));
            Polygon(Dc, Triangle.as_ptr(), Triangle.len() as i32);
            SelectObject(Dc, PreviousPen);
            SelectObject(Dc, PreviousBrush);
            DeleteObject(Brush);
        }
        match Action {
            Action::Previous => Vertical(X - Size - Unit),
            Action::Next => Vertical(X + Size),
            Action::Toggle => {}
        }
    }
}

unsafe fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe fn release_thumbs() {
    let thumbs: Vec<isize> = with(|s| s.items.drain(..).map(|i| i.thumb).collect()).unwrap_or_default();
    for t in thumbs {
        if t != 0 {
            DwmUnregisterThumbnail(t);
        }
    }
}

pub unsafe fn hide() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    KillTimer(h, TIMER_HIDE);
    StopMedia();
    crate::anim::Finish(h);
    release_thumbs();
    if IsWindowVisible(h) != 0 {
        ShowWindow(h, SW_HIDE);
    }
}

/// Mit kurzer Verzögerung schließen – genug Zeit, um mit der Maus vom
/// Button in die Vorschau zu wechseln.
pub unsafe fn schedule_hide() {
    let h = hwnd();
    if !h.is_null() && IsWindowVisible(h) != 0 {
        SetTimer(h, TIMER_HIDE, 250, None);
    }
}

unsafe fn paint(hwnd: HWND) {
    paint_buffered(hwnd, |dc, w, h| {
        with(|s| {
            let d = s.dpi;
            fill(dc, &RECT { left: 0, top: 0, right: w, bottom: h }, rgb(44, 44, 44));
            let pad = px(d, PAD);
            for item in &s.items {
                let hovering = inside(&item.cell, s.mouse.0, s.mouse.1);
                if hovering && s.items.len() > 1 {
                    let c = RECT { left: item.cell.left + 2, top: item.cell.top + 2, right: item.cell.right - 2, bottom: item.cell.bottom - 2 };
                    round(dc, &c, rgb(58, 58, 58), px(d, 6));
                }
                let row = RECT { left: item.cell.left + pad, top: item.cell.top + pad, right: item.cell.right - pad, bottom: item.cell.top + pad + px(d, TITLE_H) };
                let is = px(d, 16);
                DrawIconEx(dc, row.left + px(d, 4), row.top + (row.bottom - row.top - is) / 2, s.icon, is, is, 0, null_mut(), DI_NORMAL);
                let text_right = if hovering { item.close_rect.left - px(d, 4) } else { row.right };
                let tr = RECT { left: row.left + px(d, 28), right: text_right, ..row };
                text(dc, &item.title, &tr, s.font, TEXT, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                if hovering {
                    if inside(&item.close_rect, s.mouse.0, s.mouse.1) {
                        round(dc, &item.close_rect, rgb(196, 43, 28), px(d, 4));
                    }
                    text(dc, "\u{E8BB}", &item.close_rect, s.icons, TEXT, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
                if item.placeholder {
                    // Minimiert oder ohne Inhalt: großes App-Icon statt Live-Bild.
                    round(dc, &item.thumb_rect, rgb(36, 36, 36), px(d, 4));
                    let big = px(d, 48);
                    let r = item.thumb_rect;
                    DrawIconEx(dc, (r.left + r.right - big) / 2, (r.top + r.bottom - big) / 2, s.icon, big, big, 0, null_mut(), DI_NORMAL);
                }
            }
            DrawMedia(dc, s);
        });
    });
}

/// Element unter dem Punkt: (Fenster, auf dem X-Knopf).
fn item_at(x: i32, y: i32) -> Option<(HWND, bool)> {
    with(|s| s.items.iter().find(|i| inside(&i.cell, x, y)).map(|i| (i.target, inside(&i.close_rect, x, y)))).flatten()
}

fn HoverTarget(State: &State, (X, Y): (i32, i32)) -> (Option<usize>, bool, Option<Action>) {
    let Item = State.items.iter().position(|Item| inside(&Item.cell, X, Y));
    let Close = Item.is_some_and(|Index| inside(&State.items[Index].close_rect, X, Y));
    let Media = MediaButtons(State).find(|(_, Rect)| inside(Rect, X, Y)).map(|(Action, _)| Action);
    (Item, Close, Media)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        preview_media::WM_MEDIA => {
            ApplyMedia(hwnd, wp as u32, lp as usize);
            0
        }
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_TIMER => {
            if wp == TIMER_HIDE {
                hide();
            }
            0
        }
        WM_MOUSEMOVE => {
            KillTimer(hwnd, TIMER_HIDE);
            let p = xy(lp);
            let (start, Changed) = with(|s| {
                let Changed = HoverTarget(s, s.mouse) != HoverTarget(s, p);
                s.mouse = p;
                (!std::mem::replace(&mut s.tracking, true), Changed)
            }).unwrap_or_default();
            if start {
                let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut tme);
            }
            if Changed { InvalidateRect(hwnd, null(), 0); }
            0
        }
        WM_MOUSELEAVE => {
            with(|s| {
                s.mouse = (-1, -1);
                s.tracking = false;
            });
            InvalidateRect(hwnd, null(), 0);
            schedule_hide();
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = xy(lp);
            let Media = with(|State| MediaButtons(State)
                .find(|(_, Rect)| inside(Rect, x, y))
                .map(|(Action, _)| (State.MediaTicket, Action, State.MediaFlags & Action.Flag() != 0))).flatten();
            if let Some((Ticket, Action, Enabled)) = Media {
                if Enabled { preview_media::Invoke(Ticket, Action); }
                return 0;
            }
            let Some((target, on_close)) = item_at(x, y) else { return 0 };
            if on_close {
                PostMessageW(target, WM_CLOSE, 0, 0);
                // Bei mehreren Fenstern bleibt die Vorschau offen; die Leiste
                // aktualisiert sie beim nächsten Überfahren.
                hide();
            } else {
                hide();
                if IsIconic(target) != 0 {
                    ShowWindow(target, SW_RESTORE);
                }
                force_foreground(target);
            }
            0
        }
        WM_MBUTTONUP => {
            let (x, y) = xy(lp);
            if let Some((target, _)) = item_at(x, y) {
                hide();
                PostMessageW(target, WM_CLOSE, 0, 0);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub unsafe fn create(inst: HINSTANCE) {
    let class = w16("LightbarPreview");
    register_class(inst, &class, Some(wndproc), 0);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED,
        class.as_ptr(),
        null(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        inst,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    crate::anim::make_opaque(hwnd);
    let round_pref: u32 = 2;
    let border = BORDER;
    DwmSetWindowAttribute(hwnd, 33, &round_pref as *const _ as _, 4);
    DwmSetWindowAttribute(hwnd, 34, &border as *const _ as _, 4);
    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            items: Vec::new(),
            icon: null_mut(),
            dpi: 0,
            font: null_mut(),
            icons: null_mut(),
            mouse: (-1, -1),
            tracking: false,
            Anchor: zeroed(),
            Width: 0,
            ContentHeight: 0,
            MediaTicket: 0,
            MediaWanted: false,
            MediaFlags: 0,
        })
    });
    HWND_PREVIEW.store(hwnd, Ordering::Relaxed);
}
