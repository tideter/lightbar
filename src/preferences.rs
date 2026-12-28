use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::sync::{Arc, LazyLock, RwLock};
use windows_sys::Win32::Foundation::COLORREF;
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

pub const WM_PREFERENCES: u32 = WM_APP + 57;
#[allow(dead_code)]
pub const CATEGORIES: [&str; 9] = [
    "General",
    "Appearance",
    "Taskbar",
    "Start Button",
    "Auto-hide and Hover",
    "Window Switcher",
    "System Tray",
    "Performance",
    "Advanced",
];

#[derive(Clone, Copy)]
pub enum Kind {
    Toggle,
    Number(i32, i32),
    Color,
    File,
    Alignment,
    AutoHide,
    Search,
}

pub struct Field {
    #[allow(dead_code)]
    pub Category: usize,
    pub Label: &'static str,
    pub Kind: Kind,
    pub Key: &'static str,
}

macro_rules! DefinePreferences {
    ($($Key:ident: $Type:ty = $Default:expr, $Category:literal, $Label:literal, $Kind:expr;)*) => {
        #[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
        #[serde(default)]
        pub struct Config {
            $(pub $Key: $Type,)*
            #[serde(flatten)]
            pub Extra: serde_json::Map<String, serde_json::Value>,
        }

        impl Default for Config {
            fn default() -> Self {
                Self { $($Key: $Default,)* Extra: Default::default() }
            }
        }

        pub static FIELDS: &[Field] = &[
            $(Field { Category: $Category, Label: $Label, Kind: $Kind, Key: stringify!($Key) },)*
        ];
    };
}

use Kind::*;

DefinePreferences! {
    Alignment: i32 = 0, 0, "Application alignment", Alignment;
    UseWindowsStart: bool = false, 0, "Use Windows Start menu", Toggle;
    Background: String = "#202020".into(), 1, "Background color", Color;
    Opacity: i32 = 100, 1, "Opacity (%)", Number(25, 100);
    Radius: i32 = 0, 1, "Corner radius (px)", Number(0, 40);
    Floating: bool = false, 1, "Floating taskbar", Toggle;
    FloatingInset: i32 = 8, 1, "Floating inset (px)", Number(2, 32);
    Height: i32 = 0, 2, "Height (0 = preset)", Number(0, 128);
    AppIcon: i32 = 0, 2, "App icon size (0 = preset)", Number(0, 80);
    Spacing: i32 = 0, 2, "Extra icon spacing (px)", Number(0, 32);
    Padding: i32 = 0, 2, "Taskbar padding (px)", Number(0, 32);
    TaskManager: bool = false, 2, "Task Manager button", Toggle;
    CpuMeter: bool = false, 2, "CPU meter in Task Manager button", Toggle;
    StartWidth: i32 = 0, 3, "Button width (0 = preset)", Number(0, 128);
    StartHeight: i32 = 0, 3, "Button height (0 = preset)", Number(0, 128);
    StartPadding: i32 = 0, 3, "Icon padding (px)", Number(0, 32);
    StartIcon: i32 = 20, 3, "Icon size (px)", Number(8, 96);
    NormalIcon: String = String::new(), 3, "Normal icon", File;
    HoverIcon: String = String::new(), 3, "Hovered icon", File;
    PressedIcon: String = String::new(), 3, "Pressed icon", File;
    AnimateHover: bool = false, 3, "Animate hover", Toggle;
    AnimatePress: bool = false, 3, "Animate click", Toggle;
    AutoHide: i32 = 0, 4, "Auto-hide mode", AutoHide;
    RevealDelay: i32 = 120, 4, "Reveal delay (ms)", Number(0, 3000);
    HideDelay: i32 = 400, 4, "Hide delay (ms)", Number(0, 3000);
    SlideDuration: i32 = 150, 4, "Animation duration (ms)", Number(0, 900);
    Magnification: i32 = 0, 4, "Hover magnification (%)", Number(0, 80);
    Thumbnails: bool = true, 4, "Window thumbnail previews", Toggle;
    FullscreenReveal: bool = false, 4, "Show taskbar in fullscreen", Toggle;
    Switcher: bool = false, 5, "Use Lightbar Alt+Tab", Toggle;
    PreviewWidth: i32 = 300, 5, "Preview width (px)", Number(120, 640);
    PreviewHeight: i32 = 180, 5, "Preview height (px)", Number(80, 480);
    SwitcherBackground: String = "#171b24".into(), 5, "Background color", Color;
    SwitcherOpacity: i32 = 100, 5, "Background opacity (%)", Number(0, 100);
    SwitcherSpacing: i32 = 12, 5, "Preview spacing (px)", Number(4, 40);
    ShowTray: bool = true, 6, "Notification area icons", Toggle;
    ShowClock: bool = true, 6, "Clock", Toggle;
    GamingMode: bool = false, 7, "Gaming mode", Toggle;
    AnimatedIcons: bool = true, 7, "Animated Start icons", Toggle;
    ExtraMonitors: bool = true, 8, "Allow taskbars on additional monitors", Toggle;
    Search: i32 = 0, 2, "Taskbar search", Search;
    PreviewMedia: bool = true, 4, "Media controls in previews", Toggle;
    AppWheelVolume: bool = true, 4, "Scroll over apps to adjust their volume", Toggle;
}

pub fn ColorRef(Value: &str) -> Option<COLORREF> {
    let Value = Value.strip_prefix('#')?;
    if Value.len() != 6 || !Value.bytes().all(|Byte| Byte.is_ascii_hexdigit()) {
        return None;
    }
    let Value = u32::from_str_radix(Value, 16).ok()?;
    Some(((Value & 255) << 16) | (Value & 0x00ff00) | (Value >> 16))
}

pub fn Validate(Kind: Kind, Text: &str) -> Option<serde_json::Value> {
    use serde_json::Value;
    match Kind {
        Toggle => Text.parse::<bool>().ok().map(Value::Bool),
        Number(Min, Max) => Text
            .parse::<i32>()
            .ok()
            .filter(|Value| (Min..=Max).contains(Value))
            .map(Value::from),
        Search => Text
            .parse::<i32>()
            .ok()
            .filter(|Value| (0..=4).contains(Value))
            .map(Value::from),
        Alignment | AutoHide => Text
            .parse::<i32>()
            .ok()
            .filter(|Value| (0..=2).contains(Value))
            .map(Value::from),
        Color => ColorRef(Text).map(|_| Value::from(Text)),
        File => (Text.len() <= 32768 && !Text.contains('\0')).then(|| Value::from(Text)),
    }
}

pub fn Parse(Text: &str) -> io::Result<Config> {
    let Values: serde_json::Value = serde_json::from_str(Text)?;
    let Some(Values) = Values.as_object() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Expected a JSON object",
        ));
    };
    for Field in FIELDS {
        if let Some(Value) = Values.get(Field.Key) {
            let Text = Value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| Value.to_string());
            if Validate(Field.Kind, &Text).as_ref() != Some(Value) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, Field.Label));
            }
        }
    }
    Ok(serde_json::from_str(Text)?)
}

pub fn Load(Path: &Path) -> io::Result<Config> {
    match std::fs::read_to_string(Path) {
        Ok(Text) => Parse(&Text),
        Err(Error) if Error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(Error) => Err(Error),
    }
}

pub fn Path() -> Option<std::path::PathBuf> {
    Some(crate::util::data_dir()?.join("taskbar.json"))
}

static CURRENT: LazyLock<RwLock<Arc<Config>>> = LazyLock::new(|| {
    RwLock::new(Arc::new(
        Path().and_then(|Path| Load(&Path).ok()).unwrap_or_default(),
    ))
});

pub fn Get() -> Arc<Config> {
    CURRENT.read().unwrap().clone()
}

pub fn Reload() -> bool {
    let Some(New) = Path().and_then(|Path| Load(&Path).ok()) else {
        return false;
    };
    let mut Current = CURRENT.write().unwrap();
    if **Current == New {
        return false;
    }
    *Current = Arc::new(New);
    true
}

impl Config {
    pub fn Save(&self, Path: &Path) -> io::Result<()> {
        crate::util::write_atomic(Path, &serde_json::to_vec_pretty(self)?)
    }

    pub fn AlignLeft(&self) -> bool {
        match self.Alignment {
            1 => false,
            2 => crate::display::align_left(),
            _ => true,
        }
    }

    pub fn SearchMode(&self, Legacy: bool) -> u32 {
        if self.Search == 0 {
            crate::display::search_mode().max(u32::from(Legacy))
        } else {
            (self.Search - 1) as u32
        }
    }

    pub fn BackgroundColor(&self) -> COLORREF {
        ColorRef(&self.Background).unwrap_or(crate::util::BG)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn DefaultsKeepOptionalFeaturesOff() {
        let Config = Parse("{}").unwrap();
        assert_eq!(Config.Alignment, 0);
        assert!(Config.AlignLeft());
        assert!(!Config.TaskManager && !Config.CpuMeter && !Config.Switcher);
        assert!(!Config.FullscreenReveal && !Config.GamingMode);
    }

    #[test]
    fn JsonRoundTripPreservesAdditionalKeys() {
        let Config = Parse(r##"{"Height":64,"Background":"#102030","NormalIcon":"C:\\icons\\test.gif","FutureOption":73}"##).unwrap();
        assert_eq!(Config.BackgroundColor(), 0x00302010);
        assert_eq!(Config.NormalIcon, r"C:\icons\test.gif");
        let Serialized = serde_json::to_string(&Config).unwrap();
        assert_eq!(Parse(&Serialized).unwrap(), Config);
        assert_eq!(Config.Extra["FutureOption"], 73);
    }

    #[test]
    fn InvalidImportDoesNotBecomeAConfiguration() {
        for Text in [
            r#"{"Height":129}"#,
            r#"{"AutoHide":9}"#,
            r#"{"Switcher":"false"}"#,
            r#"{"Background":"invalid"}"#,
            "[]",
        ] {
            assert!(Parse(Text).is_err(), "{Text}");
        }
    }
}
