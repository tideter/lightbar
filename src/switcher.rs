use crate::preferences::{self, Config};
use crate::util::{fill, make_font, paint_buffered, px, register_class, rgb, round, text, w16};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{Dwm::*, Gdi::*};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_SWITCHER: u32 = WM_APP + 58;
const WM_LOAD_ICONS: u32 = WM_APP + 1;
const WM_MOUSELEAVE: u32 = 0x02A3;
const FORWARD: usize = 1;
const BACK: usize = 2;
const UP: usize = 3;
const DOWN: usize = 4;
const SELECT: usize = 5;
const ESCAPE: usize = 6;
const BLUE: COLORREF = rgb(113, 179, 255);
const TEXT: COLORREF = rgb(235, 239, 247);
const CARD_RADIUS: i32 = 12;
const LABEL_ICON_SIZE: i32 = 24;
const PLACEHOLDER_ICON_SIZE: i32 = 48;

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EAT: AtomicU32 = AtomicU32::new(0);

struct Card {
    Window: HWND,
    Title: String,
    Icons: CardIcons,
    Thumbnail: isize,
    Rect: RECT,
    Preview: RECT,
    Close: RECT,
}

struct CardIcons {
    Label: HICON,
    Placeholder: HICON,
}

impl Drop for CardIcons {
    fn drop(&mut self) {
        for Icon in [self.Label, self.Placeholder] {
            if !Icon.is_null() {
                unsafe {
                    DestroyIcon(Icon);
                }
            }
        }
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        unsafe {
            if self.Thumbnail != 0 {
                DwmUnregisterThumbnail(self.Thumbnail);
            }
        }
    }
}

struct Session {
    Config: std::sync::Arc<Config>,
    Dpi: u32,
    Font: HFONT,
    PreviousForeground: HWND,
    Cards: Vec<Card>,
    Windows: Vec<HWND>,
    Selection: usize,
    Page: usize,
    Columns: usize,
    Capacity: usize,
    Width: i32,
    Gap: i32,
    CellWidth: i32,
    CellHeight: i32,
    Header: i32,
    Pointer: POINT,
    HoverClose: Option<HWND>,
    TrackingMouse: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.Font) };
    }
}

struct State {
    Window: HWND,
    Backdrop: HWND,
    Session: Option<Session>,
    IconGeneration: usize,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn With<R>(Action: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|Slot| Slot.try_borrow_mut().ok()?.as_mut().map(Action))
}

pub unsafe fn Key(Code: u16, Press: bool, Alt: bool) -> bool {
    let Command = match Code {
        VK_TAB => {
            if GetAsyncKeyState(VK_SHIFT as i32) < 0 {
                BACK
            } else {
                FORWARD
            }
        }
        VK_LEFT => BACK,
        VK_RIGHT => FORWARD,
        VK_UP => UP,
        VK_DOWN => DOWN,
        VK_RETURN => SELECT,
        VK_ESCAPE => ESCAPE,
        _ => 0,
    };
    let Bit = match Code {
        VK_TAB => 1,
        VK_LEFT => 2,
        VK_RIGHT => 4,
        VK_UP => 8,
        VK_DOWN => 16,
        VK_RETURN => 32,
        VK_ESCAPE => 64,
        _ => 0,
    };
    if !Press && Bit != 0 && EAT.fetch_and(!Bit, Ordering::Relaxed) & Bit != 0 {
        return true;
    }
    if !Press
        && matches!(Code, VK_MENU | VK_LMENU | VK_RMENU)
        && ACTIVE.swap(false, Ordering::Relaxed)
    {
        PostMessageW(crate::bar::hwnd(), WM_SWITCHER, SELECT, 0);
        return false;
    }
    if !Press || Command == 0 || !ENABLED.load(Ordering::Relaxed) {
        return false;
    }
    if Code == VK_TAB
        && Alt
        && GetAsyncKeyState(VK_CONTROL as i32) >= 0
        && GetAsyncKeyState(VK_LWIN as i32) >= 0
        && GetAsyncKeyState(VK_RWIN as i32) >= 0
    {
        if PostMessageW(crate::bar::hwnd(), WM_SWITCHER, Command, 0) == 0 {
            return false;
        }
        if !ACTIVE.swap(true, Ordering::Relaxed) {
            crate::util::send_keys(&[(0xE8, false), (0xE8, true)]);
        }
    } else if Code != VK_TAB && ACTIVE.load(Ordering::Relaxed) {
        PostMessageW(crate::bar::hwnd(), WM_SWITCHER, Command, 0);
        if matches!(Command, ESCAPE | SELECT) {
            ACTIVE.store(false, Ordering::Relaxed);
        }
    } else {
        return false;
    }
    EAT.fetch_or(Bit, Ordering::Relaxed);
    true
}

unsafe extern "system" fn Collect(Window: HWND, Arg: LPARAM) -> BOOL {
    if crate::bar::is_task_window(Window) {
        let Windows = &mut *(Arg as *mut Vec<HWND>);
        Windows.push(Window);
    }
    1
}

fn CenterOnMonitor(Work: RECT, Width: i32, Height: i32) -> POINT {
    POINT {
        x: Work.left + (Work.right - Work.left - Width).max(0) / 2,
        y: Work.top + (Work.bottom - Work.top - Height).max(0) / 2,
    }
}

unsafe fn Open(Command: usize) {
    let Config = preferences::Get();
    let Foreground = GetForegroundWindow();
    let mut Windows = Vec::new();
    EnumWindows(Some(Collect), &mut Windows as *mut Vec<HWND> as LPARAM);
    if Windows.is_empty() {
        return;
    }
    let Current = Windows.iter().position(|&Window| Window == Foreground);
    if let Some(Index) = Current {
        Windows.rotate_left(Index);
    }
    let Selection = match (Command, Current) {
        (BACK, _) => Windows.len() - 1,
        (_, Some(_)) if Windows.len() > 1 => 1,
        _ => 0,
    };

    let mut Pointer = POINT { x: 0, y: 0 };
    let Monitor = if GetCursorPos(&mut Pointer) != 0 {
        MonitorFromPoint(Pointer, MONITOR_DEFAULTTONEAREST)
    } else {
        MonitorFromWindow(Foreground, MONITOR_DEFAULTTOPRIMARY)
    };
    let mut Info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    if GetMonitorInfoW(Monitor, &mut Info) == 0 {
        return;
    }
    let Work = Info.rcWork;
    let (mut Dpi, mut DpiY) = (96, 96);
    if GetDpiForMonitor(Monitor, MDT_EFFECTIVE_DPI, &mut Dpi, &mut DpiY) != 0 || Dpi == 0 {
        Dpi = 96;
    }
    let Gap = px(Dpi, Config.SwitcherSpacing);
    let Header = px(Dpi, 44);
    let Label = px(Dpi, 40);
    let AvailableWidth = (Work.right - Work.left - 4 * Gap).max(64);
    let AvailableHeight = (Work.bottom - Work.top - Header - 3 * Gap).max(64);
    let CellWidth = (px(Dpi, Config.PreviewWidth) + Gap).min(AvailableWidth);
    let CellHeight = (px(Dpi, Config.PreviewHeight) + Label).min(AvailableHeight);
    let Columns = ((AvailableWidth + Gap) / (CellWidth + Gap)).clamp(1, 5) as usize;
    let Columns = Columns.min(Windows.len());
    let Rows = ((AvailableHeight + Gap) / (CellHeight + Gap)).clamp(1, 3) as usize;
    let Rows = Rows.min(Windows.len().div_ceil(Columns));
    let Capacity = Columns * Rows;
    let Width = Columns as i32 * (CellWidth + Gap) + Gap;
    let Height = Rows as i32 * (CellHeight + Gap) + Gap + Header;
    let Origin = CenterOnMonitor(Work, Width, Height);

    let Some((Window, Backdrop)) = With(|State| {
        State.Session = Some(Session {
            Config: Config.clone(),
            Dpi,
            Font: make_font(Dpi, 13, FW_NORMAL),
            PreviousForeground: Foreground,
            Cards: Vec::new(),
            Windows,
            Selection,
            Page: usize::MAX,
            Columns,
            Capacity,
            Width,
            Gap,
            CellWidth,
            CellHeight,
            Header,
            Pointer,
            HoverClose: None,
            TrackingMouse: false,
        });
        (State.Window, State.Backdrop)
    }) else {
        return;
    };

    SetLayeredWindowAttributes(
        Backdrop,
        0,
        (Config.SwitcherOpacity * 255 / 100) as u8,
        LWA_ALPHA,
    );
    SetWindowPos(
        Window,
        HWND_TOPMOST,
        Origin.x,
        Origin.y,
        Width,
        Height,
        SWP_NOACTIVATE,
    );
    UpdatePage();
    SetWindowPos(
        Backdrop,
        HWND_TOPMOST,
        Origin.x,
        Origin.y,
        Width,
        Height,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    InvalidateRect(Backdrop, null(), 0);
    SetWindowPos(
        Window,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
    );
    SetForegroundWindow(Window);
}

pub unsafe fn ForegroundSource(Window: HWND) -> HWND {
    With(|State| {
        if State.Window == Window {
            State
                .Session
                .as_ref()
                .map_or(Window, |Session| Session.PreviousForeground)
        } else {
            Window
        }
    })
    .unwrap_or(Window)
}

unsafe fn UpdatePage() {
    With(|State| {
        let Some(Session) = State.Session.as_mut() else {
            return;
        };
        let Page = Session.Selection / Session.Capacity;
        if Page != Session.Page {
            Session.Page = Page;
            Session.Cards.clear();
            Session.HoverClose = None;
            let First = Page * Session.Capacity;
            for (Index, &Source) in Session
                .Windows
                .iter()
                .skip(First)
                .take(Session.Capacity)
                .enumerate()
            {
                let X = Session.Gap
                    + (Index % Session.Columns) as i32 * (Session.CellWidth + Session.Gap);
                let Y = Session.Header
                    + Session.Gap
                    + (Index / Session.Columns) as i32 * (Session.CellHeight + Session.Gap);
                let Rect = RECT {
                    left: X,
                    top: Y,
                    right: X + Session.CellWidth,
                    bottom: Y + Session.CellHeight,
                };
                let Margin = px(Session.Dpi, 5);
                let Preview = RECT {
                    left: X + Margin,
                    top: Y + Margin,
                    right: Rect.right - Margin,
                    bottom: Rect.bottom - px(Session.Dpi, 38),
                };
                let CloseSize = px(Session.Dpi, 28);
                let CloseRight = Rect.right - Margin;
                let CloseTop = (Preview.bottom + Rect.bottom - CloseSize) / 2;
                let Close = RECT {
                    left: CloseRight - CloseSize,
                    top: CloseTop,
                    right: CloseRight,
                    bottom: CloseTop + CloseSize,
                };
                let mut Thumbnail = 0;
                if DwmRegisterThumbnail(State.Window, Source, &mut Thumbnail) == 0 {
                    let mut Original: SIZE = zeroed();
                    let Success = DwmQueryThumbnailSourceSize(Thumbnail, &mut Original) == 0;
                    if Success
                        && Original.cx > 0
                        && Original.cy > 0
                        && (IsIconic(Source) == 0 || Original.cy >= 40)
                    {
                        let Fit = ((Preview.right - Preview.left) as f64 / Original.cx as f64)
                            .min((Preview.bottom - Preview.top) as f64 / Original.cy as f64);
                        let W = (Original.cx as f64 * Fit).round().max(1.0) as i32;
                        let H = (Original.cy as f64 * Fit).round().max(1.0) as i32;
                        let Left = (Preview.left + Preview.right - W) / 2;
                        let Top = (Preview.top + Preview.bottom - H) / 2;
                        let Properties = DWM_THUMBNAIL_PROPERTIES {
                            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                            rcDestination: RECT {
                                left: Left,
                                top: Top,
                                right: Left + W,
                                bottom: Top + H,
                            },
                            rcSource: zeroed(),
                            opacity: 255,
                            fVisible: 1,
                            fSourceClientAreaOnly: 0,
                        };
                        if DwmUpdateThumbnailProperties(Thumbnail, &Properties) != 0 {
                            DwmUnregisterThumbnail(Thumbnail);
                            Thumbnail = 0;
                        }
                    } else {
                        DwmUnregisterThumbnail(Thumbnail);
                        Thumbnail = 0;
                    }
                }
                let Title = crate::bar::window_title(Source);
                let Title = if Title.is_empty() {
                    "Untitled window".into()
                } else {
                    Title
                };
                Session.Cards.push(Card {
                    Window: Source,
                    Title,
                    Icons: CardIcons {
                        Label: null_mut(),
                        Placeholder: null_mut(),
                    },
                    Thumbnail,
                    Rect,
                    Preview,
                    Close,
                });
            }
            ClipForeground(State.Window, Session);
            State.IconGeneration = State.IconGeneration.wrapping_add(1);
            PostMessageW(State.Window, WM_LOAD_ICONS, State.IconGeneration, 0);
        }
        InvalidateRect(State.Window, null(), 0);
    });
}

fn PlaceholderSize(Card: &Card, Dpi: u32) -> i32 {
    px(Dpi, PLACEHOLDER_ICON_SIZE)
        .min(Card.Preview.bottom - Card.Preview.top)
        .min(Card.Preview.right - Card.Preview.left)
}

unsafe fn LoadPageIcons(Window: HWND, Generation: usize) {
    let Requests = With(|State| {
        let Session = State
            .Session
            .as_ref()
            .filter(|_| State.IconGeneration == Generation)?;
        let Icons: Vec<_> = Session
            .Cards
            .iter()
            .map(|Card| {
                let Size = PlaceholderSize(Card, Session.Dpi);
                (
                    Card.Window,
                    (Card.Thumbnail == 0 && Size > 0).then_some(Size),
                )
            })
            .collect();
        Some((Session.Dpi, Icons))
    })
    .flatten();
    let Some((Dpi, Requests)) = Requests else {
        return;
    };
    let Icons = Requests
        .into_iter()
        .map(|(Source, Size)| {
            let (Label, Placeholder) =
                crate::bar::SwitcherIcons(Source, px(Dpi, LABEL_ICON_SIZE), Size, Dpi);
            CardIcons { Label, Placeholder }
        })
        .collect::<Vec<_>>();
    let Applied = With(|State| {
        let Some(Session) = State
            .Session
            .as_mut()
            .filter(|_| State.IconGeneration == Generation)
        else {
            return false;
        };
        for (Card, Icons) in Session.Cards.iter_mut().zip(Icons) {
            Card.Icons = Icons;
        }
        true
    })
    .unwrap_or(false);
    if Applied {
        InvalidateRect(Window, null(), 0);
    }
}

fn HeaderBounds(Session: &Session) -> RECT {
    RECT {
        left: Session.Gap,
        top: px(Session.Dpi, 8),
        right: Session.Width - Session.Gap,
        bottom: Session.Header,
    }
}

unsafe fn ClipForeground(Window: HWND, Session: &Session) {
    let Header = HeaderBounds(Session);
    let Corner = px(Session.Dpi, CARD_RADIUS);
    let Region = CreateRoundRectRgn(
        Header.left,
        Header.top,
        Header.right,
        Header.bottom,
        Corner,
        Corner,
    );
    if Region.is_null() {
        return;
    }
    for Card in &Session.Cards {
        let Rect = Card.Rect;
        let CardRegion =
            CreateRoundRectRgn(Rect.left, Rect.top, Rect.right, Rect.bottom, Corner, Corner);
        if !CardRegion.is_null() {
            CombineRgn(Region, Region, CardRegion, RGN_OR);
            DeleteObject(CardRegion);
        }
    }
    if SetWindowRgn(Window, Region, 1) == 0 {
        DeleteObject(Region);
    }
}

pub unsafe fn WindowGone(Source: HWND) {
    let Remaining = With(|State| {
        let Session = State.Session.as_mut()?;
        let Index = Session
            .Windows
            .iter()
            .position(|&Window| Window == Source)?;
        if crate::bar::is_task_window(Source) {
            return None;
        }
        Session.Windows.remove(Index);
        let Count = Session.Windows.len();
        Session.Selection = (Session.Selection - usize::from(Index < Session.Selection))
            .min(Count.saturating_sub(1));
        Session.Page = usize::MAX;
        Some(Count)
    })
    .flatten();
    match Remaining {
        Some(0) => Close(false),
        Some(_) => UpdatePage(),
        None => {}
    }
}

pub unsafe fn Close(Activate: bool) {
    ACTIVE.store(false, Ordering::Relaxed);
    let Session = With(|State| (State.Window, State.Backdrop, State.Session.take()));
    if let Some((Window, Backdrop, Some(Session))) = Session {
        let Target = if Activate {
            Session
                .Windows
                .get(Session.Selection)
                .copied()
                .unwrap_or(null_mut())
        } else {
            Session.PreviousForeground
        };
        let ShouldFocus = IsWindow(Target) != 0 && (Activate || GetForegroundWindow() == Window);
        if ShouldFocus {
            crate::bar::activate(Target);
        }
        drop(Session);
        ShowWindow(Window, SW_HIDE);
        ShowWindow(Backdrop, SW_HIDE);
    }
}

pub unsafe fn Command(Command: usize) {
    if Command == SELECT || Command == ESCAPE {
        Close(Command == SELECT);
        return;
    }
    let Exists = With(|State| {
        let Some(Session) = State.Session.as_mut() else {
            return false;
        };
        let Delta = match Command {
            BACK => -1,
            UP => -(Session.Columns as isize),
            DOWN => Session.Columns as isize,
            _ => 1,
        };
        Session.Selection = (Session.Selection as isize + Delta)
            .rem_euclid(Session.Windows.len() as isize) as usize;
        true
    })
    .unwrap_or(false);
    if Exists {
        UpdatePage();
    } else if matches!(Command, FORWARD | BACK) {
        Open(Command);
    }
}

unsafe fn Paint(Window: HWND) {
    paint_buffered(Window, |Dc, _, _| {
        With(|State| {
            let Some(Session) = &State.Session else {
                return;
            };
            let mut Header = HeaderBounds(Session);
            let Surface = rgb(32, 38, 49);
            fill(Dc, &Header, Surface);
            InflateRect(&mut Header, -px(Session.Dpi, 10), 0);
            let Flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
            text(Dc, "Switch windows", &Header, Session.Font, TEXT, Flags);
            text(
                Dc,
                &format!("{} / {}", Session.Selection + 1, Session.Windows.len()),
                &Header,
                Session.Font,
                rgb(165, 176, 195),
                Flags | DT_RIGHT,
            );
            for (Index, Card) in Session.Cards.iter().enumerate() {
                let Selected = Session.Selection == Session.Page * Session.Capacity + Index;
                let Radius = px(Session.Dpi, CARD_RADIUS);
                fill(
                    Dc,
                    &Card.Rect,
                    if Selected { BLUE } else { rgb(69, 78, 93) },
                );
                let Inset = px(Session.Dpi, 2);
                let mut Inside = Card.Rect;
                InflateRect(&mut Inside, -Inset, -Inset);
                round(
                    Dc,
                    &Inside,
                    if Selected { rgb(39, 55, 76) } else { Surface },
                    Radius - Inset,
                );
                let Size = px(Session.Dpi, LABEL_ICON_SIZE);
                let IconX = Inside.left + px(Session.Dpi, 10);
                let IconY = (Card.Preview.bottom + Card.Rect.bottom - Size) / 2;
                if !Card.Icons.Label.is_null() {
                    DrawIconEx(
                        Dc,
                        IconX,
                        IconY,
                        Card.Icons.Label,
                        Size,
                        Size,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                }
                if !Card.Icons.Placeholder.is_null() {
                    let Large = PlaceholderSize(Card, Session.Dpi);
                    DrawIconEx(
                        Dc,
                        (Card.Preview.left + Card.Preview.right - Large) / 2,
                        (Card.Preview.top + Card.Preview.bottom - Large) / 2,
                        Card.Icons.Placeholder,
                        Large,
                        Large,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                }
                let Title = RECT {
                    left: IconX + Size + px(Session.Dpi, 9),
                    top: Card.Preview.bottom,
                    right: Card.Close.left - px(Session.Dpi, 6),
                    bottom: Card.Rect.bottom,
                };
                text(Dc, &Card.Title, &Title, Session.Font, TEXT, Flags);
                if Session.HoverClose == Some(Card.Window) {
                    round(Dc, &Card.Close, rgb(142, 49, 61), px(Session.Dpi, 6));
                }
                let CenterX = (Card.Close.left + Card.Close.right) / 2;
                let CenterY = (Card.Close.top + Card.Close.bottom) / 2;
                let Arm = px(Session.Dpi, 4);
                let Pen = CreatePen(PS_SOLID, px(Session.Dpi, 1).max(1), TEXT);
                if !Pen.is_null() {
                    let Previous = SelectObject(Dc, Pen);
                    MoveToEx(Dc, CenterX - Arm, CenterY - Arm, null_mut());
                    LineTo(Dc, CenterX + Arm + 1, CenterY + Arm + 1);
                    MoveToEx(Dc, CenterX + Arm, CenterY - Arm, null_mut());
                    LineTo(Dc, CenterX - Arm - 1, CenterY + Arm + 1);
                    SelectObject(Dc, Previous);
                    DeleteObject(Pen);
                }
            }
        });
    });
}

unsafe extern "system" fn WindowProc(
    Window: HWND,
    Message: u32,
    Word: WPARAM,
    Long: LPARAM,
) -> LRESULT {
    match Message {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            Paint(Window);
            0
        }
        WM_LOAD_ICONS => {
            LoadPageIcons(Window, Word);
            0
        }
        WM_MOUSEMOVE => {
            let (X, Y) = crate::util::xy(Long);
            let Mutated = With(|State| {
                let Session = State.Session.as_mut()?;
                let Point = POINT { x: X, y: Y };
                if !Session.TrackingMouse {
                    let mut Tracking = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: Window,
                        dwHoverTime: 0,
                    };
                    Session.TrackingMouse = TrackMouseEvent(&mut Tracking) != 0;
                }
                let mut Pointer = Point;
                ClientToScreen(Window, &mut Pointer);
                if Pointer.x == Session.Pointer.x && Pointer.y == Session.Pointer.y {
                    return None;
                }
                Session.Pointer = Pointer;
                let Card = Session
                    .Cards
                    .iter()
                    .enumerate()
                    .find(|(_, Card)| PtInRect(&Card.Rect, Point) != 0);
                let Hover = Card.and_then(|(_, Card)| {
                    (PtInRect(&Card.Close, Point) != 0).then_some(Card.Window)
                });
                let HoverChanged = std::mem::replace(&mut Session.HoverClose, Hover) != Hover;
                let SelectionChanged = Card.is_some_and(|(Index, _)| {
                    let Current = Session.Page * Session.Capacity + Index;
                    std::mem::replace(&mut Session.Selection, Current) != Current
                });
                (HoverChanged || SelectionChanged).then_some(())
            })
            .flatten();
            if Mutated.is_some() {
                InvalidateRect(Window, null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            let Changed = With(|State| {
                State.Session.as_mut().is_some_and(|Session| {
                    Session.TrackingMouse = false;
                    Session.HoverClose.take().is_some()
                })
            })
            .unwrap_or(false);
            if Changed {
                InvalidateRect(Window, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let (X, Y) = crate::util::xy(Long);
            let Point = POINT { x: X, y: Y };
            let Target = With(|State| {
                let Session = State.Session.as_ref()?;
                Session
                    .Cards
                    .iter()
                    .enumerate()
                    .find(|(_, Card)| PtInRect(&Card.Rect, Point) != 0)
                    .map(|(Index, Card)| {
                        (
                            Card.Window,
                            Session.Page * Session.Capacity + Index,
                            PtInRect(&Card.Close, Point) != 0,
                        )
                    })
            })
            .flatten();
            if let Some((Target, Index, IsClose)) = Target {
                if IsClose {
                    PostMessageW(Target, WM_CLOSE, 0, 0);
                } else {
                    With(|State| {
                        if let Some(Session) = State.Session.as_mut() {
                            Session.Selection = Index;
                        }
                    });
                    Close(true);
                }
            }
            0
        }
        _ => DefWindowProcW(Window, Message, Word, Long),
    }
}

unsafe extern "system" fn BackdropProc(
    Window: HWND,
    Message: u32,
    Word: WPARAM,
    Long: LPARAM,
) -> LRESULT {
    match Message {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_buffered(Window, |Dc, Width, Height| {
                With(|State| {
                    let Some(Session) = &State.Session else {
                        return;
                    };
                    let Color = preferences::ColorRef(&Session.Config.SwitcherBackground)
                        .unwrap_or(rgb(23, 27, 36));
                    fill(
                        Dc,
                        &RECT {
                            left: 0,
                            top: 0,
                            right: Width,
                            bottom: Height,
                        },
                        Color,
                    );
                });
            });
            0
        }
        _ => DefWindowProcW(Window, Message, Word, Long),
    }
}

pub unsafe fn Sync() {
    let Config = preferences::Get();
    let Ready = With(|State| !State.Window.is_null()).unwrap_or(false);
    ENABLED.store(Ready && Config.Switcher, Ordering::Relaxed);
    if !Config.Switcher {
        Close(false);
    }
}

pub unsafe fn Create(Instance: HINSTANCE) {
    let BackdropClass = w16("LightbarSwitcherBackdrop");
    register_class(Instance, &BackdropClass, Some(BackdropProc), 0);
    let Backdrop = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
        BackdropClass.as_ptr(),
        null(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        null_mut(),
        null_mut(),
        Instance,
        null(),
    );
    if Backdrop.is_null() {
        return;
    }
    let Class = w16("LightbarWindowSwitcher");
    register_class(Instance, &Class, Some(WindowProc), 0);
    let Window = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        Class.as_ptr(),
        w16("Lightbar Window Switcher").as_ptr(),
        WS_POPUP,
        0,
        0,
        0,
        0,
        Backdrop,
        null_mut(),
        Instance,
        null(),
    );
    if !Window.is_null() {
        STATE.with(|State| {
            *State.borrow_mut() = Some(crate::switcher::State {
                Window,
                Backdrop,
                Session: None,
                IconGeneration: 0,
            })
        });
        Sync();
    } else {
        DestroyWindow(Backdrop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn CentersWithinTheWorkAreaOnANegativeCoordinateMonitor() {
        let Work = RECT {
            left: -1920,
            top: -50,
            right: 0,
            bottom: 990,
        };
        let Center = CenterOnMonitor(Work, 800, 400);
        assert_eq!((Center.x, Center.y), (-1360, 270));
    }
}
