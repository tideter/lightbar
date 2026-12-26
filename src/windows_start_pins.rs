use std::io;
use std::os::windows::process::CommandExt;
use std::path::Path;
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;

fn Expand(Value: &str) -> Option<String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_ProgramData, FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY,
    };
    for (Prefix, Folder) in [
        ("%APPDATA%", FOLDERID_RoamingAppData),
        ("%ALLUSERSPROFILE%", FOLDERID_ProgramData),
    ] {
        if let Some(Suffix) = Value
            .get(Prefix.len()..)
            .filter(|_| Value[..Prefix.len()].eq_ignore_ascii_case(Prefix))
        {
            if let Ok(Directory) =
                unsafe { SHGetKnownFolderPath(&Folder, KF_FLAG_DONT_VERIFY, HANDLE::default()) }
            {
                let Root = unsafe { Directory.to_string().ok() };
                unsafe { CoTaskMemFree(Some(Directory.0.cast())) };
                if let Some(Root) = Root {
                    return Some(format!("{Root}{Suffix}"));
                }
            }
        }
    }
    let Value = crate::util::w16(Value);
    let Size = unsafe { ExpandEnvironmentStringsW(Value.as_ptr(), std::ptr::null_mut(), 0) };
    if Size == 0 || Size > 32768 {
        return None;
    }
    let mut Buffer = vec![0u16; Size as usize];
    let Written = unsafe { ExpandEnvironmentStringsW(Value.as_ptr(), Buffer.as_mut_ptr(), Size) };
    (Written == Size).then(|| String::from_utf16_lossy(&Buffer[..Written as usize - 1]))
}

pub fn Parse(Bytes: &[u8]) -> io::Result<Vec<String>> {
    let Text = String::from_utf8_lossy(Bytes);
    let Values: serde_json::Value = serde_json::from_str(Text.trim_start_matches('\u{feff}'))?;
    let Pins = Values["pinnedList"]
        .as_array()
        .ok_or_else(|| io::Error::other("The Start layout is missing pinnedList"))?;
    let mut Imported = Vec::<String>::new();
    for Pin in Pins.iter().take(240) {
        let Id = ["packagedAppId", "desktopAppId"]
            .into_iter()
            .find_map(|Key| Pin[Key].as_str().map(str::to_owned))
            .or_else(|| {
                Pin["desktopAppLink"]
                    .as_str()
                    .and_then(Expand)
                    .filter(|Link| {
                        Path::new(Link).is_absolute()
                            && Path::new(Link)
                                .extension()
                                .is_some_and(|Ext| Ext.eq_ignore_ascii_case("lnk"))
                    })
            });
        if let Some(Id) =
            Id.filter(|Value| !Value.is_empty() && !Value.contains(['\r', '\n', '\0']))
        {
            if !Imported
                .iter()
                .any(|Existing| Existing.eq_ignore_ascii_case(&Id))
            {
                Imported.push(Id);
            }
        }
    }
    Ok(Imported)
}

pub fn Export() -> io::Result<Vec<String>> {
    let Windows = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::other("SystemRoot is unavailable"))?;
    let PowerShell = Path::new(&Windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let Stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let File = std::env::temp_dir().join(format!(
        "Lightbar-Start-{}-{Stamp}.json",
        std::process::id()
    ));
    let Result = std::process::Command::new(PowerShell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Export-StartLayout -Path $env:LIGHTBAR_START_EXPORT -ErrorAction Stop",
        ])
        .env("LIGHTBAR_START_EXPORT", &File)
        .creation_flags(0x0800_0000)
        .status()
        .and_then(|Status| {
            if Status.success() {
                std::fs::read(&File)
            } else {
                Err(io::Error::other(
                    "Windows could not export its Start layout",
                ))
            }
        });
    let _ = std::fs::remove_file(File);
    Parse(&Result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn KeepsOrderAndClassicShortcuts() {
        let Pins = Parse(br#"{"pinnedList":[{"desktopAppLink":"C:\\Programs\\Example.lnk"},{"packagedAppId":"Example_123!App"},{"desktopAppId":"EXAMPLE_123!APP"},{"desktopAppLink":"relative.lnk"}]}"#).unwrap();
        assert_eq!(Pins, [r"C:\Programs\Example.lnk", "Example_123!App"]);
    }
}
