#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

static FILES: [(&str, &[u8]); 4] = [
    ("lightbar.exe", include_bytes!("payload/lightbar.exe.gz")),
    (
        "lightbar-settings.exe",
        include_bytes!("payload/lightbar-settings.exe.gz"),
    ),
    ("LICENSE", include_bytes!("payload/LICENSE.gz")),
    (
        "THIRD-PARTY-NOTICES.txt",
        include_bytes!("payload/THIRD-PARTY-NOTICES.txt.gz"),
    ),
];

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(
        Window: *mut std::ffi::c_void,
        Text: *const u16,
        Caption: *const u16,
        Flags: u32,
    ) -> i32;
}

fn Dialog(Text: &str, Flags: u32) -> i32 {
    let Text: Vec<u16> = Text.encode_utf16().chain(Some(0)).collect();
    let Caption: Vec<u16> = "Lightbar setup".encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), Text.as_ptr(), Caption.as_ptr(), Flags) }
}

fn Extract(Folder: &Path) -> io::Result<()> {
    std::fs::create_dir(Folder)?;
    let Result = FILES.iter().try_for_each(|(Name, Contents)| {
        let mut Source = flate2::read::GzDecoder::new(*Contents);
        let mut Destination = std::fs::File::create(Folder.join(Name))?;
        io::copy(&mut Source, &mut Destination).map(|_| ())
    });
    if Result.is_err() {
        Clean(Folder);
    }
    Result
}

fn Clean(Folder: &Path) {
    for (Name, _) in FILES {
        let _ = std::fs::remove_file(Folder.join(Name));
    }
    let _ = std::fs::remove_dir(Folder);
}

fn Install() -> io::Result<()> {
    let Now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let Folder = std::env::temp_dir().join(format!(
        "Lightbar-setup-{}-{}",
        std::process::id(),
        Now.as_nanos()
    ));
    Extract(&Folder)?;
    let Result = Command::new(Folder.join("lightbar.exe"))
        .arg("--install")
        .status();
    Clean(&Folder);
    if !Result?.success() {
        return Err(io::Error::other(
            "Lightbar could not complete its installation.",
        ));
    }
    Ok(())
}

fn main() {
    let mut Arguments = std::env::args_os().skip(1);
    if Arguments
        .next()
        .as_deref()
        .is_some_and(|Argument| Argument == "--extract")
    {
        let Result = Arguments
            .next()
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("Choose an extraction folder."))
            .and_then(|Folder| Extract(&Folder));
        if Result.is_err() {
            std::process::exit(1);
        }
        return;
    }
    if Dialog(
        "Install Lightbar for your Windows account and start it when you sign in?",
        0x124,
    ) != 6
    {
        return;
    }
    if let Err(Error) = Install() {
        Dialog(&Error.to_string(), 0x10);
        std::process::exit(1);
    }
}
