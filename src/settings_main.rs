#![windows_subsystem = "windows"]
#![allow(non_snake_case, dead_code)]

#[macro_use]
mod i18n;
mod display;
mod preferences;
mod settings;
mod start_icon;
mod util;

use preferences::{Config, Field, Kind, CATEGORIES, FIELDS};
use serde_json::Value;
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use util::{fill, make_font, paint_buffered, px, register_class, rgb, round, text, w16};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::{
    Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
    Gdi::*,
};
use windows_sys::Win32::System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW};
use windows_sys::Win32::UI::Controls::{
    Dialogs::*, DRAWITEMSTRUCT, EM_SETLIMITTEXT, EM_SETMARGINS, ODS_FOCUS, ODS_SELECTED,
};
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_LBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PAGE: COLORREF = rgb(21, 23, 28);
const SIDEBAR: COLORREF = rgb(17, 19, 23);
const SURFACE: COLORREF = rgb(30, 34, 41);
const BORDER: COLORREF = rgb(56, 63, 74);
const FOREGROUND: COLORREF = rgb(232, 236, 243);
const SECONDARY: COLORREF = rgb(170, 179, 193);
const ACCENT: COLORREF = rgb(125, 186, 255);
const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER_SAVE: usize = 1;
const TIMER_PREVIEW: usize = 2;
const NAV: usize = 100;
const FIELD: usize = 200;
const RESET: usize = 300;
const BROWSE: usize = 400;
const IMPORT: usize = 501;
const EXPORT: usize = 502;
const RESET_PAGE: usize = 503;
const LIGHTBAR_ACTIONS: usize = 504;
const ROW_HEIGHT: i32 = 34;
const CLASS: &str = "LightbarSettingsWindow";

struct Row {
    Index: usize,
    Input: HWND,
    Reset: HWND,
    Browse: HWND,
}

struct View {
    Window: HWND,
    Instance: HINSTANCE,
    Dpi: u32,
    Category: usize,
    Nav: Vec<HWND>,
    Rows: Vec<Row>,
    Actions: [HWND; 4],
    Font: HFONT,
    Heading: HFONT,
    Brush: HBRUSH,
    Config: Config,
    Status: String,
    Failed: bool,
    Pending: Option<usize>,
    Preview: RECT,
    HoverPreview: bool,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

fn With<R>(Action: impl FnOnce(&mut View) -> R) -> Option<R> {
    VIEW.with(|View| View.try_borrow_mut().ok()?.as_mut().map(Action))
}

fn ValueOf(Config: &Config, Field: &Field) -> Value {
    serde_json::to_value(Config).unwrap_or_default()[Field.Key].clone()
}

fn Label(Field: &Field, Value: &Value) -> String {
    match Field.Kind {
        Kind::Toggle => {
            if Value.as_bool() == Some(true) {
                "On".into()
            } else {
                "Off".into()
            }
        }
        Kind::Alignment => {
            ["Left", "Centered apps", "Follow Windows"][Value.as_u64().unwrap_or(0) as usize].into()
        }
        Kind::Search => [
            "Follow Windows",
            "Hidden",
            "Icon",
            "Search box",
            "Icon and label",
        ][Value.as_u64().unwrap_or(0) as usize]
            .into(),
        Kind::AutoHide => ["Follow Windows", "Always visible", "Auto-hide"]
            [Value.as_u64().unwrap_or(0) as usize]
            .into(),
        _ => Value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| Value.to_string()),
    }
}

unsafe fn Control(View: &View, Class: &str, Caption: &str, Style: u32, Id: usize) -> HWND {
    let Control = CreateWindowExW(
        0,
        w16(Class).as_ptr(),
        w16(Caption).as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | Style,
        0,
        0,
        0,
        0,
        View.Window,
        Id as HMENU,
        View.Instance,
        null(),
    );
    SendMessageW(Control, WM_SETFONT, View.Font as WPARAM, 1);
    Control
}

unsafe fn Button(View: &View, Caption: &str, Id: usize) -> HWND {
    Control(View, "BUTTON", Caption, BS_OWNERDRAW as u32, Id)
}

unsafe fn Rebuild(View: &mut View) {
    for Row in View.Rows.drain(..) {
        for Control in [Row.Input, Row.Reset, Row.Browse] {
            if !Control.is_null() {
                DestroyWindow(Control);
            }
        }
    }
    for (Index, Field) in FIELDS
        .iter()
        .enumerate()
        .filter(|(_, Field)| Field.Category == View.Category)
    {
        let Caption = Label(Field, &ValueOf(&View.Config, Field));
        let Input = match Field.Kind {
            Kind::Toggle | Kind::Alignment | Kind::AutoHide | Kind::Search => {
                Button(View, &Caption, FIELD + Index)
            }
            _ => {
                let Edit = Control(View, "EDIT", &Caption, ES_AUTOHSCROLL as u32, FIELD + Index);
                SendMessageW(
                    Edit,
                    EM_SETLIMITTEXT,
                    if matches!(Field.Kind, Kind::File) {
                        32767
                    } else {
                        12
                    },
                    0,
                );
                let Margin = px(View.Dpi, 7) as isize;
                SendMessageW(Edit, EM_SETMARGINS, 3, Margin | (Margin << 16));
                Edit
            }
        };
        let Reset = Button(View, "Reset", RESET + Index);
        let Browse = if matches!(Field.Kind, Kind::File) {
            Button(View, "Browse…", BROWSE + Index)
        } else {
            null_mut()
        };
        View.Rows.push(Row {
            Index,
            Input,
            Reset,
            Browse,
        });
    }
    Layout(View);
    for &Button in &View.Nav {
        InvalidateRect(Button, null(), 1);
    }
    InvalidateRect(View.Window, null(), 0);
}

unsafe fn Place(Control: HWND, X: i32, Y: i32, W: i32, H: i32) {
    MoveWindow(Control, X, Y, W.max(1), H.max(1), 1);
}

unsafe fn Layout(View: &mut View) {
    let mut Client: RECT = zeroed();
    GetClientRect(View.Window, &mut Client);
    let P = |Value| px(View.Dpi, Value);
    let Left = P(204);
    let Right = Client.right - P(24);
    let PageWidth = (Right - Left).max(P(310));
    let FieldX = Left + PageWidth * 45 / 100;
    for (Index, &Button) in View.Nav.iter().enumerate() {
        Place(Button, P(12), P(57 + Index as i32 * 36), P(166), P(32));
    }
    for (Number, Row) in View.Rows.iter().enumerate() {
        let Y = P(72 + Number as i32 * ROW_HEIGHT);
        let Browse = !Row.Browse.is_null();
        let ResetX = Right - P(56);
        let BrowseX = ResetX - if Browse { P(84) } else { 0 };
        Place(Row.Input, FieldX, Y, BrowseX - FieldX - P(8), P(26));
        if Browse {
            Place(Row.Browse, BrowseX, Y, P(78), P(26));
        }
        Place(Row.Reset, ResetX, Y, P(56), P(26));
    }
    let Bottom = Client.bottom - P(42);
    Place(View.Actions[0], Left, Bottom, P(70), P(28));
    Place(View.Actions[1], Left + P(77), Bottom, P(70), P(28));
    Place(View.Actions[2], Right - P(112), Bottom, P(112), P(28));
    Place(View.Actions[3], Left + P(154), Bottom, P(95), P(28));
    let PreviewY = P(84 + View.Rows.len() as i32 * ROW_HEIGHT);
    View.Preview = RECT {
        left: Left,
        top: PreviewY,
        right: Right,
        bottom: (Bottom - P(40)).min(PreviewY + P(122)).max(PreviewY),
    };
}

unsafe fn ReadControl(Control: HWND) -> String {
    let mut Buffer = vec![0; GetWindowTextLengthW(Control).max(0) as usize + 1];
    let Length = GetWindowTextW(Control, Buffer.as_mut_ptr(), Buffer.len() as i32).max(0) as usize;
    String::from_utf16_lossy(&Buffer[..Length])
}

unsafe fn NotifyTaskbar() {
    let Bar = FindWindowW(w16("Shell_TrayWnd").as_ptr(), w16("Rust Taskbar").as_ptr());
    if !Bar.is_null() {
        PostMessageW(Bar, preferences::WM_PREFERENCES, 0, 0);
    }
}

unsafe fn Status(View: &mut View, Status: impl Into<String>) {
    View.Status = Status.into();
    InvalidateRect(View.Window, null(), 0);
}

unsafe fn Save(View: &mut View, Config: Config) -> bool {
    let Result = preferences::Path()
        .ok_or_else(|| std::io::Error::other("AppData is unavailable"))
        .and_then(|Path| Config.Save(&Path));
    match Result {
        Ok(()) => {
            if View.Config.NormalIcon != Config.NormalIcon
                || View.Config.HoverIcon != Config.HoverIcon
                || View.Config.PressedIcon != Config.PressedIcon
            {
                start_icon::Clear();
            }
            View.Config = Config;
            View.Failed = false;
            Status(View, "Saved");
            NotifyTaskbar();
            true
        }
        Err(Error) => {
            Status(View, format!("Could not save settings. {Error}"));
            false
        }
    }
}

unsafe fn Commit(View: &mut View, Index: usize, Value: Value) -> bool {
    if View.Failed {
        Status(
            View,
            "Import a valid file to replace the unreadable configuration.",
        );
        return false;
    }
    let Current = preferences::Path().and_then(|Path| preferences::Load(&Path).ok());
    let Some(Current) = Current else {
        Status(View, "Could not read the current configuration.");
        return false;
    };
    let mut New = serde_json::to_value(&Current).unwrap_or_default();
    New[FIELDS[Index].Key] = Value;
    let Ok(Config) = serde_json::from_value(New) else {
        return false;
    };
    if Config == Current {
        View.Config = Current;
        Status(View, "Saved");
        return true;
    }
    Save(View, Config)
}

unsafe fn Flush(View: &mut View) {
    KillTimer(View.Window, TIMER_SAVE);
    let Some(Index) = View.Pending.take() else {
        return;
    };
    let Some(Row) = View.Rows.iter().find(|Row| Row.Index == Index) else {
        return;
    };
    let Field = &FIELDS[Index];
    let Input = ReadControl(Row.Input);
    let Some(Value) = preferences::Validate(Field.Kind, Input.trim()) else {
        Status(
            View,
            match Field.Kind {
                Kind::Number(Low, High) => format!("Enter a value from {Low} to {High}."),
                Kind::Color => "Use a color such as #202020.".into(),
                _ => "Enter a valid value.".into(),
            },
        );
        return;
    };
    if matches!(Field.Kind, Kind::File)
        && !Input.trim().is_empty()
        && !start_icon::IsSupported(std::path::Path::new(Input.trim()))
    {
        Status(View, "The selected icon could not be opened.");
        return;
    }
    Commit(View, Index, Value);
}

unsafe fn Dialog(Window: HWND, Export: bool, Icon: bool) -> Option<PathBuf> {
    let Filter = if Icon {
        "Images (PNG, GIF, ICO, SVG, WebP, JPEG)\0*.png;*.gif;*.ico;*.svg;*.webp;*.jpg;*.jpeg\0All files\0*.*\0"
    } else {
        "Lightbar settings (*.json)\0*.json\0"
    };
    let Filter = w16(Filter);
    let mut Name = vec![0u16; 32768];
    let Title = w16(if Icon {
        "Select Start icon"
    } else if Export {
        "Export Lightbar settings"
    } else {
        "Import Lightbar settings"
    });
    let Extension = w16("json");
    let mut Dialog: OPENFILENAMEW = zeroed();
    Dialog.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    Dialog.hwndOwner = Window;
    Dialog.lpstrFilter = Filter.as_ptr();
    Dialog.lpstrTitle = Title.as_ptr();
    Dialog.lpstrFile = Name.as_mut_ptr();
    Dialog.nMaxFile = Name.len() as u32;
    Dialog.lpstrDefExt = if Icon { null() } else { Extension.as_ptr() };
    Dialog.Flags = OFN_EXPLORER
        | OFN_NOCHANGEDIR
        | OFN_PATHMUSTEXIST
        | OFN_HIDEREADONLY
        | if Export {
            OFN_OVERWRITEPROMPT
        } else {
            OFN_FILEMUSTEXIST
        };
    let Chosen = if Export {
        GetSaveFileNameW(&mut Dialog)
    } else {
        GetOpenFileNameW(&mut Dialog)
    };
    (Chosen != 0).then(|| {
        PathBuf::from(String::from_utf16_lossy(
            &Name[..Name
                .iter()
                .position(|&Unit| Unit == 0)
                .unwrap_or(Name.len())],
        ))
    })
}

unsafe fn LightbarActions(Window: HWND) {
    let Bar = FindWindowW(w16("Shell_TrayWnd").as_ptr(), w16("Rust Taskbar").as_ptr());
    let Menu = CreatePopupMenu();
    if Menu.is_null() { return }
    let Actions = [
        (1, "Start Lightbar"),
        (2, "Quit Lightbar"),
        (3, "Enable sign-in startup"),
        (4, "Disable sign-in startup"),
        (5, "Import Windows taskbar pins"),
        (6, "Import Windows Start pins"),
    ];
    for (Id, Label) in Actions {
        let Disabled = if Bar.is_null() && matches!(Id, 2 | 5 | 6) { MF_GRAYED } else { 0 };
        AppendMenuW(Menu, MF_STRING | Disabled, Id, w16(Label).as_ptr());
    }
    let mut Position = POINT { x: 0, y: 0 };
    GetCursorPos(&mut Position);
    let Command = TrackPopupMenu(Menu, TPM_RETURNCMD | TPM_BOTTOMALIGN, Position.x, Position.y, 0, Window, null());
    DestroyMenu(Menu);
    if matches!(Command, 2 | 5 | 6) && !Bar.is_null() {
        let Action = match Command { 2 => 3, 5 => 1, _ => 2 };
        PostMessageW(Bar, WM_APP + 63, Action, 0);
    }
    if matches!(Command, 1 | 3 | 4) {
        if let Ok(Path) = std::env::current_exe() {
            let mut Process = std::process::Command::new(Path.with_file_name("lightbar.exe"));
            match Command {
                3 => { Process.arg("--startup-on"); }
                4 => { Process.arg("--startup-off"); }
                _ => {}
            }
            if let Err(Error) = Process.spawn() {
                With(|View| Status(View, format!("Could not open Lightbar. {Error}")));
            }
        }
    }
}

unsafe fn HandleCommand(Window: HWND, Id: usize, Code: usize) {
    if Code == EN_CHANGE as usize && (FIELD..FIELD + FIELDS.len()).contains(&Id) {
        With(|View| {
            let Index = Id - FIELD;
            if View.Pending.is_some_and(|Pending| Pending != Index) {
                Flush(View)
            }
            View.Pending = Some(Index);
            SetTimer(Window, TIMER_SAVE, 330, None);
        });
        return;
    }
    if Code != BN_CLICKED as usize {
        return;
    }
    if (BROWSE..BROWSE + FIELDS.len()).contains(&Id) {
        With(|View| Flush(View));
        let Some(Path) = Dialog(Window, false, true) else {
            return;
        };
        With(|View| {
            let Index = Id - BROWSE;
            if !start_icon::IsSupported(&Path) {
                Status(View, "The selected icon could not be opened.");
            } else if Commit(View, Index, Value::from(Path.to_string_lossy().as_ref())) {
                Rebuild(View);
            }
        });
        return;
    }
    if Id == LIGHTBAR_ACTIONS {
        LightbarActions(Window);
        return;
    }
    if matches!(Id, IMPORT | EXPORT) {
        With(|View| Flush(View));
        let Some(Path) = Dialog(Window, Id == EXPORT, false) else {
            return;
        };
        With(|View| {
            if Id == EXPORT {
                match View.Config.Save(&Path) {
                    Ok(()) => Status(View, "Settings exported"),
                    Err(Error) => Status(View, format!("Export failed. {Error}")),
                }
            } else {
                match preferences::Load(&Path) {
                    Ok(Config) => {
                        if Save(View, Config) {
                            Rebuild(View)
                        }
                    }
                    Err(Error) => Status(View, format!("Import failed. {Error}")),
                }
            }
        });
        return;
    }

    With(|View| {
        Flush(View);
        if (NAV..NAV + CATEGORIES.len()).contains(&Id) {
            View.Category = Id - NAV;
            View.HoverPreview = false;
            Rebuild(View);
        } else if (RESET..RESET + FIELDS.len()).contains(&Id) {
            let Index = Id - RESET;
            if Commit(View, Index, ValueOf(&Config::default(), &FIELDS[Index])) {
                Rebuild(View);
            }
        } else if Id == RESET_PAGE {
            if View.Failed {
                Status(
                    View,
                    "Import a valid file to replace the unreadable configuration.",
                );
                return;
            }
            let mut Values = serde_json::to_value(&View.Config).unwrap_or_default();
            let Default = serde_json::to_value(Config::default()).unwrap_or_default();
            for Field in FIELDS
                .iter()
                .filter(|Field| Field.Category == View.Category)
            {
                Values[Field.Key] = Default[Field.Key].clone();
            }
            if serde_json::from_value(Values).is_ok_and(|Config| Save(View, Config)) {
                Rebuild(View)
            }
        } else if (FIELD..FIELD + FIELDS.len()).contains(&Id) {
            let Index = Id - FIELD;
            let Field = &FIELDS[Index];
            let Current = ValueOf(&View.Config, Field);
            let Next = match Field.Kind {
                Kind::Toggle => Value::Bool(!Current.as_bool().unwrap_or(false)),
                Kind::Search => Value::from((Current.as_i64().unwrap_or(0) + 1) % 5),
                Kind::Alignment | Kind::AutoHide => {
                    Value::from((Current.as_i64().unwrap_or(0) + 1) % 3)
                }
                _ => return,
            };
            if Commit(View, Index, Next) {
                if let Some(Row) = View.Rows.iter().find(|Row| Row.Index == Index) {
                    SetWindowTextW(
                        Row.Input,
                        w16(&Label(Field, &ValueOf(&View.Config, Field))).as_ptr(),
                    );
                    InvalidateRect(Row.Input, null(), 1);
                }
            }
        }
    });
}

unsafe fn Frame(Dc: HDC, Rect: RECT, Surface: COLORREF, Edge: COLORREF, Thickness: i32) {
    fill(Dc, &Rect, Edge);
    let mut Inside = Rect;
    InflateRect(&mut Inside, -Thickness, -Thickness);
    if Inside.right > Inside.left && Inside.bottom > Inside.top {
        fill(Dc, &Inside, Surface)
    }
}

unsafe fn Preview(View: &View, Dc: HDC) {
    let Rect = View.Preview;
    let P = |Value| px(View.Dpi, Value);
    if Rect.bottom - Rect.top < P(62) {
        return;
    }
    let Config = &View.Config;
    let Flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
    Frame(Dc, Rect, SIDEBAR, BORDER, P(1));
    let Caption = RECT {
        left: Rect.left + P(12),
        top: Rect.top,
        right: Rect.right - P(12),
        bottom: Rect.top + P(30),
    };
    text(Dc, "Live preview", &Caption, View.Font, SECONDARY, Flags);
    if View.Category == 5 {
        let Surface = RECT {
            left: Rect.left + P(12),
            top: Rect.top + P(31),
            right: Rect.right - P(12),
            bottom: Rect.bottom - P(10),
        };
        let Background = util::mix(
            SIDEBAR,
            preferences::ColorRef(&Config.SwitcherBackground).unwrap_or(SURFACE),
            Config.SwitcherOpacity as f32 / 100.0,
        );
        round(Dc, &Surface, Background, P(8));
        let Gap = P(Config.SwitcherSpacing).min((Surface.right - Surface.left) / 8);
        let W = (P(Config.PreviewWidth) / 3).min((Surface.right - Surface.left - 4 * Gap) / 3);
        let Height = (P(Config.PreviewHeight) / 3).min(Surface.bottom - Surface.top - P(6));
        for Index in 0..3 {
            let X = Surface.left + Gap + (Gap + W) * Index;
            let Y = (Surface.top + Surface.bottom - Height) / 2;
            Frame(
                Dc,
                RECT {
                    left: X,
                    right: X + W,
                    top: Y,
                    bottom: Y + Height,
                },
                SURFACE,
                if Index == 1 { ACCENT } else { BORDER },
                P(1),
            );
            let Close = RECT { left: X + W - P(14), top: Y, right: X + W - P(3), bottom: Y + Height };
            text(Dc, "×", &Close, View.Font, SECONDARY, DT_CENTER | Flags);
        }
        return;
    }

    let Edge = if Config.Floating {
        P(Config.FloatingInset)
    } else {
        P(2)
    };
    let Height = P(if Config.Height == 0 {
        44
    } else {
        Config.Height.max(28)
    })
    .min(Rect.bottom - Caption.bottom - P(5));
    let Bar = RECT {
        left: Rect.left + Edge,
        top: Rect.bottom - Height - P(4),
        right: Rect.right - Edge,
        bottom: Rect.bottom - P(4),
    };
    let Background = util::mix(
        SIDEBAR,
        Config.BackgroundColor(),
        Config.Opacity as f32 / 100.0,
    );
    round(Dc, &Bar, Background, P(Config.Radius * 2));
    let Pad = P(Config.Padding).min((Bar.right - Bar.left) / 8);
    let StartWidth = P(if Config.StartWidth == 0 {
        43
    } else {
        Config.StartWidth.max(16)
    });
    let StartHeight = P(if Config.StartHeight == 0 {
        40
    } else {
        Config.StartHeight.max(16)
    })
    .min(Height);
    let StartX = Bar.left + Pad + P(6);
    let Center = (Bar.top + Bar.bottom) / 2;
    let Start = RECT {
        left: StartX,
        top: Center - StartHeight / 2,
        right: StartX + StartWidth,
        bottom: Center + StartHeight / 2,
    };
    let Pressed = View.HoverPreview && GetKeyState(VK_LBUTTON as i32) < 0;
    if View.HoverPreview {
        round(Dc, &Start, SURFACE, P(6))
    }
    let Path = if Pressed && !Config.PressedIcon.is_empty() {
        &Config.PressedIcon
    } else if View.HoverPreview && !Config.HoverIcon.is_empty() {
        &Config.HoverIcon
    } else {
        &Config.NormalIcon
    };
    let Factor = if Pressed && Config.AnimatePress {
        0.88
    } else if View.HoverPreview && Config.AnimateHover {
        1.16
    } else {
        1.0
    };
    let Size = ((P(Config.StartIcon) as f32 * Factor) as i32)
        .min(StartHeight.min(StartWidth) - 2 * P(Config.StartPadding));
    if Size >= P(4) {
        let X = (Start.left + Start.right - Size) / 2;
        let Y = Center - Size / 2;
        let Icon = RECT {
            left: X,
            top: Y,
            right: X + Size,
            bottom: Y + Size,
        };
        let (Drawn, Due) =
            start_icon::Draw(Dc, Path, Icon, Config.AnimatedIcons && !Config.GamingMode);
        if !Drawn {
            round(Dc, &Icon, ACCENT, Size)
        }
        if let Some(Due) = Due {
            SetTimer(View.Window, TIMER_PREVIEW, Due, None);
        } else {
            KillTimer(View.Window, TIMER_PREVIEW);
        }
    }
    let Icon = P(if Config.AppIcon == 0 {
        22
    } else {
        Config.AppIcon
    })
    .min(Height - P(6));
    let Gap = P(10 + Config.Spacing);
    let Left = if Config.Alignment == 1 {
        ((Bar.right + Bar.left - 3 * (Icon + Gap)) / 2).max(Start.right + Gap)
    } else {
        Start.right + Gap
    };
    for (Index, Color) in [rgb(144, 182, 232), rgb(221, 175, 107), rgb(127, 192, 166)]
        .into_iter()
        .enumerate()
    {
        let X = Left + Index as i32 * (Icon + Gap);
        if X + Icon < Bar.right - P(87) {
            round(
                Dc,
                &RECT {
                    left: X,
                    top: Center - Icon / 2,
                    right: X + Icon,
                    bottom: Center + Icon / 2,
                },
                Color,
                P(7),
            );
        }
    }
    let Right = RECT {
        left: Bar.right - P(88),
        top: Bar.top,
        right: Bar.right - P(9) - Pad,
        bottom: Bar.bottom,
    };
    let Label = match (Config.ShowClock, Config.ShowTray) {
        (true, true) => "•  12:45",
        (true, false) => "12:45",
        (false, true) => "•",
        _ => "",
    };
    text(Dc, Label, &Right, View.Font, FOREGROUND, Flags | DT_RIGHT);
}

unsafe fn Paint(Window: HWND) {
    paint_buffered(Window, |Dc, W, H| {
        With(|View| {
            let P = |Value| px(View.Dpi, Value);
            let Rect = RECT {
                left: 0,
                top: 0,
                right: W,
                bottom: H,
            };
            fill(Dc, &Rect, PAGE);
            fill(
                Dc,
                &RECT {
                    right: P(190),
                    ..Rect
                },
                SIDEBAR,
            );
            fill(
                Dc,
                &RECT {
                    left: P(190),
                    right: P(191),
                    ..Rect
                },
                BORDER,
            );
            let Flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
            let Brand = RECT {
                left: P(22),
                top: P(12),
                right: P(165),
                bottom: P(49),
            };
            text(Dc, "Lightbar", &Brand, View.Heading, FOREGROUND, Flags);
            let Heading = RECT {
                left: P(204),
                top: P(16),
                right: W - P(20),
                bottom: P(59),
            };
            text(
                Dc,
                CATEGORIES[View.Category],
                &Heading,
                View.Heading,
                FOREGROUND,
                Flags,
            );
            for (Number, Row) in View.Rows.iter().enumerate() {
                let Y = P(72 + Number as i32 * ROW_HEIGHT);
                let Label = RECT {
                    left: Heading.left,
                    top: Y,
                    right: W - P(27),
                    bottom: Y + P(26),
                };
                text(
                    Dc,
                    FIELDS[Row.Index].Label,
                    &Label,
                    View.Font,
                    FOREGROUND,
                    Flags,
                );
                if matches!(
                    FIELDS[Row.Index].Kind,
                    Kind::Color | Kind::File | Kind::Number(..)
                ) {
                    let mut Input: RECT = zeroed();
                    GetWindowRect(Row.Input, &mut Input);
                    MapWindowPoints(null_mut(), View.Window, (&mut Input as *mut RECT).cast(), 2);
                    InflateRect(&mut Input, P(1), P(1));
                    Frame(Dc, Input, SURFACE, BORDER, P(1));
                }
            }
            Preview(View, Dc);
            let StatusRect = RECT {
                left: Heading.left,
                right: Heading.right,
                top: H - P(73),
                bottom: H - P(47),
            };
            text(Dc, &View.Status, &StatusRect, View.Font, SECONDARY, Flags);
        });
    });
}

unsafe fn DrawButton(Item: &DRAWITEMSTRUCT) {
    With(|View| {
        let Id = Item.CtlID as usize;
        let Nav = (NAV..NAV + CATEGORIES.len()).contains(&Id);
        let Current = Nav && Id - NAV == View.Category;
        let Focus = Item.itemState & ODS_FOCUS != 0;
        let Press = Item.itemState & ODS_SELECTED != 0;
        let Background = if Current || Press {
            rgb(37, 52, 72)
        } else if Nav {
            SIDEBAR
        } else {
            SURFACE
        };
        let Edge = if Focus {
            ACCENT
        } else if Current || !Nav {
            BORDER
        } else {
            SIDEBAR
        };
        let P = |Value| px(View.Dpi, Value);
        Frame(Item.hDC, Item.rcItem, Background, Edge, P(1));
        let Rect = RECT {
            left: Item.rcItem.left + P(10),
            right: Item.rcItem.right - P(5),
            ..Item.rcItem
        };
        let Align = if Nav { DT_LEFT } else { DT_CENTER };
        text(
            Item.hDC,
            &ReadControl(Item.hwndItem),
            &Rect,
            View.Font,
            if Current { ACCENT } else { FOREGROUND },
            Align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    });
}

unsafe extern "system" fn WindowProc(
    Window: HWND,
    Message: u32,
    Word: WPARAM,
    Long: LPARAM,
) -> LRESULT {
    match Message {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            Paint(Window);
            0
        }
        WM_SIZE => {
            With(|View| {
                Layout(View);
                InvalidateRect(Window, null(), 0);
            });
            0
        }
        WM_GETMINMAXINFO => {
            let Dpi = GetDpiForWindow(Window).max(96);
            let Info = &mut *(Long as *mut MINMAXINFO);
            Info.ptMinTrackSize = POINT {
                x: px(Dpi, 735),
                y: px(Dpi, 580),
            };
            0
        }
        WM_DPICHANGED => {
            let Rect = *(Long as *const RECT);
            With(|View| {
                Flush(View);
                View.Dpi = (Word & 65535) as u32;
                DeleteObject(View.Font);
                DeleteObject(View.Heading);
                View.Font = make_font(View.Dpi, 13, FW_NORMAL);
                View.Heading = make_font(View.Dpi, 22, FW_SEMIBOLD);
                for &Control in View.Nav.iter().chain(&View.Actions) {
                    SendMessageW(Control, WM_SETFONT, View.Font as WPARAM, 1);
                }
                Rebuild(View);
            });
            SetWindowPos(
                Window,
                null_mut(),
                Rect.left,
                Rect.top,
                Rect.right - Rect.left,
                Rect.bottom - Rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            0
        }
        WM_CTLCOLOREDIT => {
            SetTextColor(Word as HDC, FOREGROUND);
            SetBkColor(Word as HDC, SURFACE);
            With(|View| View.Brush as LRESULT).unwrap_or(0)
        }
        WM_DRAWITEM => {
            DrawButton(&*(Long as *const DRAWITEMSTRUCT));
            1
        }
        WM_COMMAND => {
            HandleCommand(Window, Word & 65535, (Word >> 16) & 65535);
            0
        }
        WM_TIMER if Word == TIMER_SAVE => {
            With(|View| Flush(View));
            0
        }
        WM_TIMER if Word == TIMER_PREVIEW => {
            KillTimer(Window, TIMER_PREVIEW);
            With(|View| {
                InvalidateRect(Window, &View.Preview, 0);
            });
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE => {
            With(|View| {
                let (X, Y) = util::xy(Long);
                let Hover = PtInRect(&View.Preview, POINT { x: X, y: Y }) != 0;
                if std::mem::replace(&mut View.HoverPreview, Hover) != Hover
                    || Message != WM_MOUSEMOVE
                {
                    InvalidateRect(Window, &View.Preview, 0);
                }
                if Hover {
                    let mut Track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: Window,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut Track);
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            With(|View| {
                View.HoverPreview = false;
                InvalidateRect(Window, &View.Preview, 0);
            });
            0
        }
        WM_CLOSE => {
            With(|View| Flush(View));
            DestroyWindow(Window);
            0
        }
        WM_DESTROY => {
            With(|View| {
                DeleteObject(View.Font);
                DeleteObject(View.Heading);
                DeleteObject(View.Brush);
            });
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(Window, Message, Word, Long),
    }
}

fn main() {
    unsafe {
        let Lock = CreateMutexW(null(), 0, w16("Local\\LightbarSettingsWindow").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let Existing = FindWindowW(w16(CLASS).as_ptr(), null());
            if !Existing.is_null() {
                ShowWindow(Existing, SW_RESTORE);
                SetForegroundWindow(Existing);
            }
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let Instance = GetModuleHandleW(null());
        let Class = w16(CLASS);
        register_class(Instance, &Class, Some(WindowProc), CS_HREDRAW | CS_VREDRAW);
        let Window = CreateWindowExW(
            0,
            Class.as_ptr(),
            w16("Lightbar Settings").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            880,
            660,
            null_mut(),
            null_mut(),
            Instance,
            null(),
        );
        if Window.is_null() {
            return;
        }
        let Dark: BOOL = 1;
        DwmSetWindowAttribute(
            Window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&Dark as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        );
        let Dpi = GetDpiForWindow(Window).max(96);
        let mut Rect: RECT = zeroed();
        GetWindowRect(Window, &mut Rect);
        let Area = util::work_area_at(Rect.left, Rect.top);
        let W = px(Dpi, 880).min(Area.right - Area.left);
        let H = px(Dpi, 660).min(Area.bottom - Area.top);
        SetWindowPos(
            Window,
            null_mut(),
            Area.left + (Area.right - Area.left - W) / 2,
            Area.top + (Area.bottom - Area.top - H) / 2,
            W,
            H,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let Loaded = preferences::Path()
            .ok_or_else(|| std::io::Error::other("AppData is unavailable"))
            .and_then(|Path| preferences::Load(&Path));
        let Status = Loaded
            .as_ref()
            .err()
            .map(|Error| format!("Could not read settings. {Error}"))
            .unwrap_or_default();
        let Failed = Loaded.is_err();
        let mut View = View {
            Window,
            Instance,
            Dpi,
            Category: 0,
            Nav: Vec::new(),
            Rows: Vec::new(),
            Actions: [null_mut(); 4],
            Font: make_font(Dpi, 13, FW_NORMAL),
            Heading: make_font(Dpi, 22, FW_SEMIBOLD),
            Brush: CreateSolidBrush(SURFACE),
            Config: Loaded.unwrap_or_default(),
            Status,
            Failed,
            Pending: None,
            Preview: zeroed(),
            HoverPreview: false,
        };
        View.Nav = CATEGORIES
            .iter()
            .enumerate()
            .map(|(Index, Caption)| Button(&View, Caption, NAV + Index))
            .collect();
        View.Actions = [
            Button(&View, "Import", IMPORT),
            Button(&View, "Export", EXPORT),
            Button(&View, "Reset category", RESET_PAGE),
            Button(&View, "Lightbar actions", LIGHTBAR_ACTIONS),
        ];
        Rebuild(&mut View);
        VIEW.with(|Slot| *Slot.borrow_mut() = Some(View));
        ShowWindow(Window, SW_SHOWNORMAL);
        SetForegroundWindow(Window);

        let mut Message: MSG = zeroed();
        while GetMessageW(&mut Message, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(Window, &Message) == 0 {
                TranslateMessage(&Message);
                DispatchMessageW(&Message);
            }
        }
        CloseHandle(Lock);
    }
}
