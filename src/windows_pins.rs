use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use windows::core::Interface;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CLSIDFromString, CoCreateInstance, CoTaskMemFree, IPersistStream, CLSCTX_INPROC_SERVER,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCreateMemStream, SHGetKnownFolderPath, SHGetNameFromIDList, ShellLink,
    KF_FLAG_DONT_VERIFY, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};

const MAX_BYTES: u32 = 4 * 1024 * 1024;
const MAX_PINS: usize = 200;
const LINK_SIGNATURE: [u8; 20] = [
    0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
];

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Shortcut {
    pub Name: String,
    pub File: Option<String>,
    pub Target: Option<String>,
}

pub struct Pin {
    pub Key: String,
    pub Shortcut: Shortcut,
    Bytes: Option<Vec<u8>>,
}

thread_local! {
    static SHORTCUTS: RefCell<Option<HashMap<String, Shortcut>>> = const { RefCell::new(None) };
}

fn Directory() -> Option<PathBuf> {
    Some(crate::util::data_dir()?.join("windows-pins"))
}

fn ReadRegistry(Name: &str) -> Option<Vec<u8>> {
    let Key = crate::util::w16("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband");
    let Name = crate::util::w16(Name);
    let mut Size = 0;
    let Read = |Data, Size| unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            Key.as_ptr(),
            Name.as_ptr(),
            RRF_RT_REG_BINARY,
            std::ptr::null_mut(),
            Data,
            Size,
        )
    };
    if Read(std::ptr::null_mut(), &mut Size) != 0 || Size > MAX_BYTES {
        return None;
    }
    let mut Buffer = vec![0u8; Size as usize];
    if Read(Buffer.as_mut_ptr().cast(), &mut Size) != 0 {
        return None;
    }
    Buffer.truncate(Size as usize);
    Some(Buffer)
}

fn Frames(mut Input: &[u8]) -> Option<Vec<&[u8]>> {
    let mut Frames = Vec::new();
    while Input != [0xff] {
        let Record = Input.strip_prefix(&[0])?;
        let Size = u32::from_le_bytes(Record.get(..4)?.try_into().ok()?) as usize;
        let (Pidl, Rest) = Record.get(4..)?.split_at_checked(Size)?;
        if Frames.len() >= MAX_PINS || LastItem(Pidl).is_none() {
            return None;
        }
        Frames.push(Pidl);
        Input = Rest;
    }
    Some(Frames)
}

fn LastItem(mut Pidl: &[u8]) -> Option<&[u8]> {
    let mut Last = None;
    while Pidl != [0, 0] {
        let Size = u16::from_le_bytes(Pidl.get(..2)?.try_into().ok()?) as usize;
        if Size < 2 {
            return None;
        }
        let (Item, Rest) = Pidl.split_at_checked(Size)?;
        Last = Some(Item);
        Pidl = Rest;
    }
    Last
}

fn CachedIdentity(Pidl: &[u8]) -> Option<String> {
    let Item = LastItem(Pidl)?;
    for (Offset, Signature) in Item.windows(4).enumerate() {
        if Signature != [0x1d, 0x00, 0xef, 0xbe] || Offset < 4 {
            continue;
        }
        let Start = Offset - 4;
        let Size = u16::from_le_bytes(Item[Start..Start + 2].try_into().ok()?) as usize;
        let Some(Block) = Item.get(Start..Start + Size) else {
            continue;
        };
        if Block.get(8..10) != Some(&[2, 0]) || Block.len() < 14 {
            continue;
        }
        let Units: Vec<_> = Block[10..]
            .chunks_exact(2)
            .map(|Unit| u16::from_le_bytes([Unit[0], Unit[1]]))
            .take_while(|&Unit| Unit != 0)
            .collect();
        if let Ok(Identity) = String::from_utf16(&Units) {
            if !Identity.is_empty() && !Identity.contains(['\t', '\n', '\r']) {
                return Some(Identity);
            }
        }
    }
    None
}

unsafe fn KnownFolderPath(Identity: &str) -> Option<String> {
    let (Folder, Relative) = Identity.split_once('\\')?;
    if !Folder.starts_with('{') || !Folder.ends_with('}') {
        return None;
    }
    let Folder = crate::util::w16(Folder);
    let Guid = CLSIDFromString(windows::core::PCWSTR(Folder.as_ptr())).ok()?;
    let Path = SHGetKnownFolderPath(
        &Guid,
        KF_FLAG_DONT_VERIFY,
        windows::Win32::Foundation::HANDLE::default(),
    )
    .ok()?;
    let Result = Path.to_string().ok();
    CoTaskMemFree(Some(Path.0.cast()));
    Some(
        PathBuf::from(Result?)
            .join(Relative)
            .to_string_lossy()
            .into_owned(),
    )
}

#[derive(Default)]
struct Identity {
    Path: String,
    Name: String,
}

unsafe fn Identify(Pidl: &[u8]) -> Identity {
    let Read = |Kind| {
        let Name = SHGetNameFromIDList(Pidl.as_ptr().cast(), Kind).ok()?;
        let Result = Name.to_string().ok();
        CoTaskMemFree(Some(Name.0.cast()));
        Result
    };
    Identity {
        Path: Read(SIGDN_DESKTOPABSOLUTEPARSING).unwrap_or_default(),
        Name: Read(SIGDN_NORMALDISPLAY).unwrap_or_default(),
    }
}

fn ItemName(Identity: &Identity) -> &str {
    let Name = Identity.Name.as_str();
    Name.strip_suffix(".lnk").unwrap_or(Name)
}

unsafe fn AppId(Link: &IShellLinkW) -> Option<String> {
    let Value = Link
        .cast::<IPropertyStore>()
        .ok()?
        .GetValue(&PKEY_AppUserModel_ID)
        .ok()?;
    let Text = PropVariantToStringAlloc(&Value).ok()?;
    let Result = Text.to_string().ok();
    CoTaskMemFree(Some(Text.0.cast()));
    Result.filter(|Value| !Value.is_empty() && !Value.contains(['\0', '\t', '\n', '\r']))
}

unsafe fn FromLink(Bytes: &[u8], Display: &Identity) -> Option<Pin> {
    let Link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    let Stream = SHCreateMemStream(Some(Bytes))?;
    Link.cast::<IPersistStream>().ok()?.Load(&Stream).ok()?;
    let mut Path = [0u16; 32768];
    let _ = Link.GetPath(&mut Path, std::ptr::null_mut(), 0);
    let Length = Path
        .iter()
        .position(|&Unit| Unit == 0)
        .unwrap_or(Path.len());
    let Target = (Length != 0).then(|| String::from_utf16_lossy(&Path[..Length]));
    let Id = AppId(&Link).or_else(|| PackagedId(&Display.Path).map(str::to_owned));
    let Key = if let Some(Id) = Id {
        format!("aumid:{Id}")
    } else {
        format!("exe:{}", crate::bar::normalize_exe(Target.as_deref()?))
    };
    let Name = if ItemName(Display).is_empty() {
        Target
            .as_deref()
            .and_then(|Target| std::path::Path::new(Target).file_stem()?.to_str())
            .unwrap_or_else(|| Key.split_once(':').map_or(&Key, |(_, Value)| Value))
            .to_owned()
    } else {
        ItemName(Display).to_owned()
    };
    let Packaged = Key
        .split_once(':')
        .is_some_and(|(Kind, Value)| Kind == "aumid" && Value.contains('!'));
    Some(Pin {
        Key,
        Shortcut: Shortcut {
            Name,
            File: None,
            Target: Target.filter(|Target| !Target.to_lowercase().contains("\\windowsapps\\")),
        },
        Bytes: (!Packaged).then(|| Bytes.to_vec()),
    })
}

fn PackagedId(Parsing: &str) -> Option<&str> {
    let Last = Parsing.rsplit('\\').next()?;
    let (Family, Application) = Last.split_once('!')?;
    if Family.contains('_')
        && !Application.is_empty()
        && !Last.contains(['/', ':', '\t', '\n', '\r'])
    {
        Some(Last)
    } else {
        None
    }
}

unsafe fn FromPidl(Pidl: &[u8]) -> Option<Pin> {
    let Display = Identify(Pidl);
    if let Some(Pin) = ReadLinkFile(Path::new(&Display.Path)) {
        return Some(Pin);
    }
    let Identity = CachedIdentity(Pidl).or_else(|| PackagedId(&Display.Path).map(str::to_owned))?;
    let (Key, Target) = if Identity.contains('\\') {
        let Target = if Path::new(&Identity).is_absolute() {
            Identity
        } else {
            KnownFolderPath(&Identity)?
        };
        if !Path::new(&Target)
            .extension()
            .is_some_and(|Extension| Extension.eq_ignore_ascii_case("exe"))
        {
            return None;
        }
        (
            format!("exe:{}", crate::bar::normalize_exe(&Target)),
            Some(Target),
        )
    } else {
        if Identity.contains(['/', ':']) {
            return None;
        }
        (format!("aumid:{Identity}"), None)
    };
    Some(Pin {
        Key,
        Shortcut: Shortcut {
            Name: ItemName(&Display).into(),
            File: None,
            Target,
        },
        Bytes: None,
    })
}

unsafe fn FromRegistry() -> Option<Vec<Pin>> {
    let Favorites = ReadRegistry("Favorites")?;
    Some(
        Frames(&Favorites)?
            .into_iter()
            .filter_map(|Pidl| FromPidl(Pidl))
            .collect(),
    )
}

unsafe fn ReadLinkFile(Path: &Path) -> Option<Pin> {
    if !Path
        .extension()
        .is_some_and(|Ext| Ext.eq_ignore_ascii_case("lnk"))
        || Path.metadata().ok()?.len() > MAX_BYTES as u64
    {
        return None;
    }
    let Bytes = std::fs::read(Path).ok()?;
    if !Bytes.starts_with(&LINK_SIGNATURE) {
        return None;
    }
    let Identity = Identity {
        Name: Path.file_stem()?.to_string_lossy().into_owned(),
        Path: Path.to_string_lossy().into_owned(),
    };
    FromLink(&Bytes, &Identity)
}

pub unsafe fn Read() -> Vec<Pin> {
    if let Some(Pins) = FromRegistry() {
        if !Pins.is_empty() {
            return Pins;
        }
    }
    let Some(AppData) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let Folder = PathBuf::from(AppData)
        .join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let mut Paths: Vec<_> = std::fs::read_dir(Folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|Entry| Entry.path())
        .collect();
    Paths.sort();
    Paths.iter().filter_map(|Path| ReadLinkFile(Path)).collect()
}

fn Load() -> HashMap<String, Shortcut> {
    Directory()
        .and_then(|Directory| std::fs::read(Directory.join("shortcuts.json")).ok())
        .and_then(|Bytes| serde_json::from_slice(&Bytes).ok())
        .unwrap_or_default()
}

pub fn Find(Key: &str) -> Option<Shortcut> {
    SHORTCUTS.with(|Cache| {
        Cache
            .borrow_mut()
            .get_or_insert_with(Load)
            .get(Key)
            .cloned()
    })
}

pub fn File(Shortcut: &Shortcut) -> Option<PathBuf> {
    let Name = Shortcut.File.as_ref()?;
    if Name.len() != 20
        || !Name.ends_with(".lnk")
        || !Name.as_bytes()[..16].iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }
    Some(Directory()?.join(Name))
}

pub fn Save(Pins: &mut [Pin]) -> io::Result<()> {
    let Folder = Directory().ok_or_else(|| io::Error::other("AppData is unavailable"))?;
    std::fs::create_dir_all(&Folder)?;
    let mut Saved = Load();
    for Pin in Pins {
        if let Some(Bytes) = Pin.Bytes.as_ref() {
            let Hash = Pin.Key.bytes().fold(0xcbf29ce484222325u64, |Hash, Byte| {
                (Hash ^ u64::from(Byte)).wrapping_mul(0x100000001b3)
            });
            let Name = format!("{Hash:016x}.lnk");
            crate::util::write_atomic(&Folder.join(&Name), Bytes)?;
            Pin.Shortcut.File = Some(Name);
        }
        Saved.insert(Pin.Key.clone(), Pin.Shortcut.clone());
    }
    crate::util::write_atomic(&Folder.join("shortcuts.json"), &serde_json::to_vec(&Saved)?)?;
    SHORTCUTS.with(|Cache| *Cache.borrow_mut() = Some(Saved));
    Ok(())
}

pub fn Imported() -> bool {
    Directory().is_some_and(|Folder| Folder.join("imported").exists())
}

pub fn MarkImported() -> io::Result<()> {
    let Folder = Directory().ok_or_else(|| io::Error::other("AppData is unavailable"))?;
    crate::util::write_atomic(&Folder.join("imported"), b"1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn Favorite(Value: &str) -> Vec<u8> {
        let Units: Vec<_> = Value
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let Size = 10 + Units.len() + 2;
        let mut Item = Vec::new();
        Item.extend_from_slice(&((Size + 2) as u16).to_le_bytes());
        Item.extend_from_slice(&(Size as u32).to_le_bytes());
        Item.extend_from_slice(&[0x1d, 0, 0xef, 0xbe, 2, 0]);
        Item.extend_from_slice(&Units);
        Item.extend_from_slice(&[0, 0, 0, 0]);
        Item
    }

    #[test]
    fn OrderedFavoritesUseTheCachedAppIdentity() {
        let One = Favorite("Test.Browser._crx_one");
        let Two = Favorite(r"C:\Apps\Example.exe");
        let FramesBytes: Vec<_> = [&One, &Two]
            .into_iter()
            .flat_map(|Item| {
                [0].into_iter()
                    .chain((Item.len() as u32).to_le_bytes())
                    .chain(Item.iter().copied())
            })
            .chain([0xff])
            .collect();
        let Favorites = Frames(&FramesBytes).unwrap();
        assert_eq!(
            Favorites
                .into_iter()
                .map(CachedIdentity)
                .collect::<Vec<_>>(),
            vec![
                Some("Test.Browser._crx_one".into()),
                Some(r"C:\Apps\Example.exe".into())
            ]
        );
        assert!(Frames(&FramesBytes[..FramesBytes.len() - 2]).is_none());
        assert!(LastItem(&[9, 0, 0, 0]).is_none());
    }
}
