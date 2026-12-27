use crate::util::{shell_exec, w16};
use std::mem::size_of;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HANDLE, HWND, LPARAM};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::{
    OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowTextW, GetWindowThreadProcessId, ShowWindowAsync,
    GWL_EXSTYLE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

const KEY: &str = r"Software\Valve\Steam";
const ACTIVE_KEY: &str = r"Software\Valve\Steam\ActiveProcess";
const WINDOW_ID: &str = "aumid:Valve.Steam.Client";
const OPEN_MAIN: &str = r#"-- "steam://open/main""#;

fn InstalledExe() -> Option<String> {
    let mut Buffer = [0u16; 1024];
    let mut Bytes = size_of::<[u16; 1024]>() as u32;
    let Result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w16(KEY).as_ptr(),
            w16("SteamExe").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            Buffer.as_mut_ptr().cast(),
            &mut Bytes,
        )
    };
    if Result != 0 || Bytes < 2 {
        return None;
    }
    let Exe = String::from_utf16_lossy(&Buffer[..Bytes as usize / 2 - 1]).replace('/', "\\");
    let Path = Path::new(&Exe);
    (Path.is_absolute() && IsNamed(Path, "steam.exe") && Path.is_file()).then_some(Exe)
}

fn IsNamed(Path: &Path, Name: &str) -> bool {
    Path.file_name()
        .is_some_and(|Part| Part.eq_ignore_ascii_case(Name))
}

fn IsClientOrHelper(Exe: &str, Client: &str) -> bool {
    if Exe.eq_ignore_ascii_case(Client) {
        return true;
    }
    let Exe = Path::new(Exe);
    if !IsNamed(Exe, "steamwebhelper.exe") {
        return false;
    }
    let Some(Platform) = Exe.parent() else {
        return false;
    };
    let Some(Cef) = Platform.parent().filter(|Path| IsNamed(Path, "cef")) else {
        return false;
    };
    let Some(Bin) = Cef.parent().filter(|Path| IsNamed(Path, "bin")) else {
        return false;
    };
    Path::new(Client)
        .parent()
        .zip(Bin.parent())
        .is_some_and(|(ClientDir, HelperDir)| {
            ClientDir
                .as_os_str()
                .eq_ignore_ascii_case(HelperDir.as_os_str())
        })
}

pub fn ClientExe(Exe: &str) -> Option<String> {
    let Path = Path::new(Exe);
    if !IsNamed(Path, "steam.exe") && !IsNamed(Path, "steamwebhelper.exe") {
        return None;
    }
    InstalledExe().filter(|Client| IsClientOrHelper(Exe, Client))
}

pub fn MatchesPin(PinExe: Option<&str>, GroupKey: &str, GroupExe: Option<&str>) -> bool {
    GroupKey.eq_ignore_ascii_case(WINDOW_ID)
        && GroupExe.zip(PinExe).is_some_and(|(Group, Pin)| {
            IsNamed(Path::new(Group), "steam.exe") && IsClientOrHelper(Pin, Group)
        })
}

unsafe fn ExistingElevation(Client: &str) -> Option<bool> {
    let mut Pid = 0u32;
    let mut Bytes = size_of::<u32>() as u32;
    if RegGetValueW(
        HKEY_CURRENT_USER,
        w16(ACTIVE_KEY).as_ptr(),
        w16("pid").as_ptr(),
        RRF_RT_REG_DWORD,
        null_mut(),
        (&mut Pid as *mut u32).cast(),
        &mut Bytes,
    ) != 0
        || Pid == 0
    {
        return None;
    }
    let (mut ClientSession, mut OurSession) = (0, 0);
    if ProcessIdToSessionId(Pid, &mut ClientSession) == 0
        || ProcessIdToSessionId(std::process::id(), &mut OurSession) == 0
        || ClientSession != OurSession
    {
        return None;
    }
    let Process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, Pid);
    if Process.is_null() {
        return None;
    }
    if !ProcessExe(Process).is_some_and(|Exe| Exe.eq_ignore_ascii_case(Client)) {
        CloseHandle(Process);
        return None;
    }
    let mut Token = null_mut();
    let Elevated = if OpenProcessToken(Process, TOKEN_QUERY, &mut Token) != 0 {
        let mut Elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut Returned = 0;
        let Read = GetTokenInformation(
            Token,
            TokenElevation,
            (&mut Elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut Returned,
        );
        CloseHandle(Token);
        Read != 0 && Elevation.TokenIsElevated != 0
    } else {
        false
    };
    CloseHandle(Process);
    Some(Elevated)
}

unsafe fn ProcessExe(Process: HANDLE) -> Option<String> {
    let mut Path = [0u16; 1024];
    let mut Len = Path.len() as u32;
    (QueryFullProcessImageNameW(Process, PROCESS_NAME_WIN32, Path.as_mut_ptr(), &mut Len) != 0)
        .then(|| String::from_utf16_lossy(&Path[..Len as usize]))
}

unsafe extern "system" fn FindMainWindow(Window: HWND, Context: LPARAM) -> BOOL {
    let Style = GetWindowLongW(Window, GWL_EXSTYLE) as u32;
    if Style & WS_EX_APPWINDOW == 0 || Style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0 {
        return 1;
    }
    let mut Caption = [0u16; 8];
    let Length = GetWindowTextW(Window, Caption.as_mut_ptr(), Caption.len() as i32);
    if Length != 5
        || !Caption[..Length as usize]
            .iter()
            .copied()
            .eq("Steam".encode_utf16())
    {
        return 1;
    }
    let (Client, Found) = &mut *(Context as *mut (&str, HWND));
    let mut Pid = 0;
    GetWindowThreadProcessId(Window, &mut Pid);
    let Process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, Pid);
    if Process.is_null() {
        return 1;
    }
    let Matches = ProcessExe(Process).is_some_and(|Exe| IsClientOrHelper(&Exe, Client));
    CloseHandle(Process);
    if Matches {
        *Found = Window;
        0
    } else {
        1
    }
}

pub unsafe fn OpenExisting(Exe: Option<&str>) -> bool {
    let Some(Client) = Exe.and_then(ClientExe) else {
        return false;
    };
    let mut Query: (&str, HWND) = (Client.as_str(), null_mut());
    EnumWindows(
        Some(FindMainWindow),
        (&mut Query as *mut (&str, HWND)) as LPARAM,
    );
    if !Query.1.is_null() && ShowWindowAsync(Query.1, SW_RESTORE) != 0 {
        crate::util::force_foreground(Query.1);
        return true;
    }
    let Some(Elevated) = ExistingElevation(&Client) else {
        return false;
    };
    let Verb = if Elevated { "runas" } else { "open" };
    shell_exec(Verb, &Client, OPEN_MAIN);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn SteamHelperAndPinMatchOnlyTheirClientInstallation() {
        let Client = r"c:\games\Steam\steam.exe";
        assert!(MatchesPin(Some(Client), WINDOW_ID, Some(Client)));
        assert!(MatchesPin(
            Some(r"C:\Games\Steam\bin\cef\cef.win64\steamwebhelper.exe"),
            WINDOW_ID,
            Some(Client)
        ));
        assert!(!MatchesPin(
            Some(r"C:\Other\bin\cef\cef.win64\steamwebhelper.exe"),
            WINDOW_ID,
            Some(Client)
        ));
        assert!(!MatchesPin(Some(Client), "aumid:OtherApp", Some(Client)));
    }
}
