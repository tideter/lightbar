use crate::preferences::{self, Config};
use crate::util::{fill, make_font, paint_buffered, px, register_class, rgb, round, text, w16};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{Dwm::*, Gdi::*};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_SWITCHER: u32 = WM_APP + 58;
const FORWARD: usize = 1;
const BACK: usize = 2;
const UP: usize = 3;
const DOWN: usize = 4;
const SELECT: usize = 5;
const ESCAPE: usize = 6;
const BLUE: COLORREF = rgb(113, 179, 255);
const TEXT: COLORREF = rgb(235, 239, 247);

static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static EAT: AtomicU32 = AtomicU32::new(0);

struct Card {
    Window: HWND,
    Title: String,
    Icon: HICON,
    Thumbnail: isize,
    Rect: RECT,
    Preview: RECT,
}

impl Drop for Card {
    fn drop(&mut self) {
        unsafe {
            if self.Thumbnail != 0 {
                DwmUnregisterThumbnail(self.Thumbnail);
            }
            if !self.Icon.is_null() {
                DestroyIcon(self.Icon);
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
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.Font) };
    }
}

struct State {
    Window: HWND,
    Session: Option<Session>,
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

    let Monitor = MonitorFromWindow(Foreground, MONITOR_DEFAULTTOPRIMARY);
    let mut Info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..zeroed()
    };
    if GetMonitorInfoW(Monitor, &mut Info) == 0 {
        return;
    }
    let Work = Info.rcWork;
    let Dpi = crate::bar::monitor_dpi(Foreground);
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
    let X = Work.left + (Work.right - Work.left - Width) / 2;
    let Y = Work.top + (Work.bottom - Work.top - Height) / 2;
    let mut Pointer = POINT { x: 0, y: 0 };
    GetCursorPos(&mut Pointer);

    let Some(Window) = With(|State| {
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
        });
        State.Window
    }) else {
        return;
    };

    let Style = GetWindowLongW(Window, GWL_EXSTYLE);
    let Layered = if Config.SwitcherOpacity < 100 {
        WS_EX_LAYERED as i32
    } else {
        0
    };
    SetWindowLongW(
        Window,
        GWL_EXSTYLE,
        (Style & !(WS_EX_LAYERED as i32)) | Layered,
    );
    if Layered != 0 {
        SetLayeredWindowAttributes(
            Window,
            0,
            (Config.SwitcherOpacity * 255 / 100) as u8,
            LWA_ALPHA,
        );
    }
    SetWindowPos(
        Window,
        HWND_TOPMOST,
        X,
        Y,
        Width,
        Height,
        SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    UpdatePage();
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
                let Icon = crate::bar::SwitcherIcon(Source);
                let Title = crate::bar::window_title(Source);
                let Title = if Title.is_empty() {
                    "Untitled window".into()
                } else {
                    Title
                };
                Session.Cards.push(Card {
                    Window: Source,
                    Title,
                    Icon,
                    Thumbnail,
                    Rect,
                    Preview,
                });
            }
        }
        InvalidateRect(State.Window, null(), 0);
    });
}

pub unsafe fn Close(Activate: bool) {
    let Session = With(|State| (State.Window, State.Session.take()));
    if let Some((Window, Some(Session))) = Session {
        let Target = if Activate {
            Session.Windows[Session.Selection]
        } else {
            Session.PreviousForeground
        };
        let ShouldFocus = IsWindow(Target) != 0 && (Activate || GetForegroundWindow() == Window);
        if ShouldFocus {
            crate::bar::activate(Target);
        }
        drop(Session);
        ShowWindow(Window, SW_HIDE);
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
    paint_buffered(Window, |Dc, W, H| {
        With(|State| {
            let Some(Session) = &State.Session else {
                return;
            };
            let Background = preferences::ColorRef(&Session.Config.SwitcherBackground)
                .unwrap_or(rgb(23, 27, 36));
            fill(
                Dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: W,
                    bottom: H,
                },
                Background,
            );
            let Header = RECT {
                left: Session.Gap,
                top: 0,
                right: Session.Width - Session.Gap,
                bottom: Session.Header,
            };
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
                let Radius = px(Session.Dpi, 12);
                round(
                    Dc,
                    &Card.Rect,
                    if Selected { BLUE } else { rgb(69, 78, 93) },
                    Radius,
                );
                let Inset = px(Session.Dpi, 2);
                let mut Inside = Card.Rect;
                InflateRect(&mut Inside, -Inset, -Inset);
                round(
                    Dc,
                    &Inside,
                    if Selected {
                        rgb(39, 55, 76)
                    } else {
                        rgb(32, 38, 49)
                    },
                    Radius - Inset,
                );
                let Size = px(Session.Dpi, 19);
                let IconX = Inside.left + px(Session.Dpi, 10);
                let IconY = (Card.Preview.bottom + Card.Rect.bottom - Size) / 2;
                if !Card.Icon.is_null() {
                    DrawIconEx(
                        Dc,
                        IconX,
                        IconY,
                        Card.Icon,
                        Size,
                        Size,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    );
                    if Card.Thumbnail == 0 {
                        let Large = px(Session.Dpi, 44).min(Card.Preview.bottom - Card.Preview.top);
                        DrawIconEx(
                            Dc,
                            (Card.Preview.left + Card.Preview.right - Large) / 2,
                            (Card.Preview.top + Card.Preview.bottom - Large) / 2,
                            Card.Icon,
                            Large,
                            Large,
                            0,
                            null_mut(),
                            DI_NORMAL,
                        );
                    }
                }
                let Title = RECT {
                    left: IconX + Size + px(Session.Dpi, 9),
                    top: Card.Preview.bottom,
                    right: Inside.right - px(Session.Dpi, 8),
                    bottom: Card.Rect.bottom,
                };
                text(Dc, &Card.Title, &Title, Session.Font, TEXT, Flags);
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
        WM_MOUSEMOVE => {
            let (X, Y) = crate::util::xy(Long);
            let Mutated = With(|State| {
                let Session = State.Session.as_mut()?;
                let mut Pointer = POINT { x: X, y: Y };
                ClientToScreen(Window, &mut Pointer);
                if Pointer.x == Session.Pointer.x && Pointer.y == Session.Pointer.y {
                    return None;
                }
                Session.Pointer = Pointer;
                let Index = Session
                    .Cards
                    .iter()
                    .position(|Card| PtInRect(&Card.Rect, POINT { x: X, y: Y }) != 0)?;
                let Current = Session.Page * Session.Capacity + Index;
                (std::mem::replace(&mut Session.Selection, Current) != Current).then_some(())
            })
            .flatten();
            if Mutated.is_some() {
                InvalidateRect(Window, null(), 0);
            }
            0
        }
        WM_LBUTTONUP => {
            let (X, Y) = crate::util::xy(Long);
            let Target = With(|State| {
                State
                    .Session
                    .as_ref()?
                    .Cards
                    .iter()
                    .find(|Card| PtInRect(&Card.Rect, POINT { x: X, y: Y }) != 0)
                    .map(|Card| Card.Window)
            })
            .flatten();
            if let Some(Target) = Target {
                ACTIVE.store(false, Ordering::Relaxed);
                With(|State| {
                    if let Some(Session) = State.Session.as_mut() {
                        if let Some(Index) =
                            Session.Windows.iter().position(|&Window| Window == Target)
                        {
                            Session.Selection = Index;
                        }
                    }
                });
                Close(true);
            }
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
        ACTIVE.store(false, Ordering::Relaxed);
    }
}

pub unsafe fn Create(Instance: HINSTANCE) {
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
        null_mut(),
        null_mut(),
        Instance,
        null(),
    );
    if !Window.is_null() {
        STATE.with(|State| {
            *State.borrow_mut() = Some(crate::switcher::State {
                Window,
                Session: None,
            })
        });
        Sync();
    }
}
