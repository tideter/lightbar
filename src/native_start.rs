use crate::util::px;
use std::mem::{size_of, zeroed};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowRect, IsWindowVisible, SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
};

fn IsStartExecutable(Exe: &str, SystemApps: &Path) -> bool {
    let File = Path::new(Exe);
    if !File
        .file_name()
        .is_some_and(|Name| Name.eq_ignore_ascii_case("StartMenuExperienceHost.exe"))
    {
        return false;
    }
    let Some(Parent) = File.parent() else {
        return false;
    };
    Parent.parent().is_some_and(|Parent| {
        Parent
            .as_os_str()
            .eq_ignore_ascii_case(SystemApps.as_os_str())
    }) && Parent
        .file_name()
        .and_then(|Name| Name.to_str())
        .is_some_and(|Name| {
            Name.to_ascii_lowercase()
                .starts_with("microsoft.windows.startmenuexperiencehost_")
        })
}

unsafe fn PanelBounds(Window: HWND) -> Option<(RECT, MONITORINFO)> {
    if IsWindowVisible(Window) == 0 {
        return None;
    }
    let mut Bounds: RECT = zeroed();
    if GetWindowRect(Window, &mut Bounds) == 0
        || Bounds.right - Bounds.left < 180
        || Bounds.bottom - Bounds.top < 180
    {
        return None;
    }
    let mut Monitor: MONITORINFO = zeroed();
    Monitor.cbSize = size_of::<MONITORINFO>() as u32;
    let Handle = MonitorFromWindow(Window, MONITOR_DEFAULTTONEAREST);
    if GetMonitorInfoW(Handle, &mut Monitor) == 0
        || Bounds.right - Bounds.left >= Monitor.rcMonitor.right - Monitor.rcMonitor.left
    {
        return None;
    }
    let mut Cloaked: u32 = 0;
    DwmGetWindowAttribute(
        Window,
        DWMWA_CLOAKED as u32,
        (&mut Cloaked as *mut u32).cast(),
        4,
    );
    if Cloaked != 0 {
        return None;
    }

    static SYSTEM_APPS: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    let SystemApps = SYSTEM_APPS
        .get_or_init(|| {
            std::env::var_os("SystemRoot").map(|Root| Path::new(&Root).join("SystemApps"))
        })
        .as_ref()?;
    let Exe = crate::bar::exe_of(Window)?;
    IsStartExecutable(&Exe, SystemApps).then_some((Bounds, Monitor))
}

pub unsafe fn VisiblePanel(Window: HWND) -> bool {
    PanelBounds(Window).is_some()
}

fn LeftPosition(Work: RECT, Width: i32, Gap: i32) -> i32 {
    (Work.left + Gap).min((Work.right - Width).max(Work.left))
}

unsafe extern "system" fn AlignPanel(Window: HWND, _: LPARAM) -> BOOL {
    let Some((Bounds, Monitor)) = PanelBounds(Window) else {
        return 1;
    };
    let X = LeftPosition(
        Monitor.rcWork,
        Bounds.right - Bounds.left,
        px(GetDpiForWindow(Window).max(96), 12),
    );
    if X != Bounds.left {
        SetWindowPos(
            Window,
            null_mut(),
            X,
            Bounds.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
    1
}

pub unsafe fn Align() {
    EnumWindows(Some(AlignPanel), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn NativeStartAnchorsToTheLeftOnNegativeCoordinateDisplays() {
        let Work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        assert_eq!(LeftPosition(Work, 600, 12), -1908);
        assert_eq!(LeftPosition(Work, 1915, 12), -1915);
    }

    #[test]
    fn OnlyTheWindowsStartHostIsEligibleForRepositioning() {
        let Apps = Path::new(r"C:\Windows\SystemApps");
        assert!(IsStartExecutable(
            r"c:\windows\systemapps\Microsoft.Windows.StartMenuExperienceHost_abc\StartMenuExperienceHost.exe",
            Apps
        ));
        assert!(!IsStartExecutable(
            r"c:\other\Microsoft.Windows.StartMenuExperienceHost_abc\StartMenuExperienceHost.exe",
            Apps
        ));
        assert!(!IsStartExecutable(
            r"c:\windows\systemapps\Microsoft.Windows.StartMenuExperienceHost_abc\SearchHost.exe",
            Apps
        ));
    }
}
