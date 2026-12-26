use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::OnceLock;
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_MEDIA: u32 = WM_APP + 77;
pub const PREVIOUS: usize = 1;
pub const TOGGLE: usize = 2;
pub const NEXT: usize = 4;
pub const PLAYING: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Previous,
    Toggle,
    Next,
}

impl Action {
    pub fn Flag(self) -> usize {
        match self {
            Self::Previous => PREVIOUS,
            Self::Toggle => TOGGLE,
            Self::Next => NEXT,
        }
    }
}

pub struct Identity {
    pub Id: Option<String>,
    pub Exe: Option<String>,
}

impl Identity {
    fn Matches(&self, Source: &str) -> bool {
        if self
            .Id
            .as_ref()
            .is_some_and(|Id| Id.eq_ignore_ascii_case(Source))
        {
            return true;
        }
        let Some(Exe) = self.Exe.as_ref() else {
            return false;
        };
        if self
            .Id
            .as_ref()
            .is_some_and(|Id| Id.contains('!') || Id.to_ascii_lowercase().contains("_crx_"))
            || Source.contains('!')
        {
            return false;
        }
        let SourcePath = Source.strip_prefix("file:///").unwrap_or(Source);
        let SourcePath = SourcePath.replace('/', "\\");
        if SourcePath.contains('\\') {
            return Exe.eq_ignore_ascii_case(&SourcePath);
        }
        let Name = Exe.rsplit('\\').next().unwrap_or(Exe);
        Name.eq_ignore_ascii_case(Source)
            || Name
                .strip_suffix(".exe")
                .is_some_and(|Name| Name.eq_ignore_ascii_case(Source))
    }
}

enum Job {
    Show(u32, usize, Identity),
    Hide,
    Updated(u32),
    Invoke(u32, Action),
}

struct OpenSession {
    Ticket: u32,
    Preview: usize,
    Session: Session,
    Changed: Option<EventRegistrationToken>,
}

impl Drop for OpenSession {
    fn drop(&mut self) {
        if let Some(Token) = self.Changed {
            let _ = self.Session.RemovePlaybackInfoChanged(Token);
        }
    }
}

static WORKER: OnceLock<Sender<Job>> = OnceLock::new();

pub fn Show(Preview: HWND, Ticket: u32, Identity: Identity) {
    if Identity.Id.is_none() && Identity.Exe.is_none() {
        return;
    }
    let Worker = WORKER.get_or_init(|| {
        let (Sender, Receiver) = mpsc::channel();
        let Events = Sender.clone();
        std::thread::spawn(move || Run(Receiver, Events));
        Sender
    });
    let _ = Worker.send(Job::Show(Ticket, Preview as usize, Identity));
}

pub fn Hide() {
    if let Some(Worker) = WORKER.get() {
        let _ = Worker.send(Job::Hide);
    }
}

pub fn Invoke(Ticket: u32, Action: Action) {
    if let Some(Worker) = WORKER.get() {
        let _ = Worker.send(Job::Invoke(Ticket, Action));
    }
}

fn Controls(Session: &Session) -> Option<usize> {
    let Playback = Session.GetPlaybackInfo().ok()?;
    let Controls = Playback.Controls().ok()?;
    let Playing = Playback.PlaybackStatus().ok() == Some(Status::Playing);
    let Toggle = Controls.IsPlayPauseToggleEnabled().unwrap_or(false)
        || if Playing {
            Controls.IsPauseEnabled().unwrap_or(false)
        } else {
            Controls.IsPlayEnabled().unwrap_or(false)
        };
    Some(
        usize::from(Controls.IsPreviousEnabled().unwrap_or(false)) * PREVIOUS
            | usize::from(Toggle) * TOGGLE
            | usize::from(Controls.IsNextEnabled().unwrap_or(false)) * NEXT
            | usize::from(Playing) * PLAYING,
    )
}

fn Choose(Manager: &Manager, Identity: &Identity) -> Option<Session> {
    let Current = Manager.GetCurrentSession().ok();
    let mut Matching = Manager.GetSessions().ok()?.into_iter().filter(|Session| {
        Session
            .SourceAppUserModelId()
            .is_ok_and(|Id| Identity.Matches(&Id.to_string_lossy()))
    });
    let First = Matching.next()?;
    if let Some(Second) = Matching.next() {
        let Current = Current?;
        [First, Second]
            .into_iter()
            .chain(Matching)
            .find(|Session| *Session == Current)
    } else {
        Some(First)
    }
}

fn SendState(Open: &OpenSession) {
    let State = Controls(&Open.Session).unwrap_or(0);
    unsafe {
        PostMessageW(
            Open.Preview as HWND,
            WM_MEDIA,
            Open.Ticket as usize,
            State as isize,
        );
    }
}

fn Run(Receiver: Receiver<Job>, Events: Sender<Job>) {
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
        return;
    }
    let Ok(Manager) = Manager::RequestAsync().and_then(|Request| Request.get()) else {
        return;
    };
    let mut Open = None::<OpenSession>;
    while let Ok(Job) = Receiver.recv() {
        match Job {
            Job::Show(Ticket, Preview, Identity) => {
                Open = Choose(&Manager, &Identity).map(|Session| {
                    let Events = Events.clone();
                    let Callback = TypedEventHandler::new(move |_, _| {
                        let _ = Events.send(Job::Updated(Ticket));
                        Ok(())
                    });
                    let Changed = Session.PlaybackInfoChanged(&Callback).ok();
                    OpenSession {
                        Ticket,
                        Preview,
                        Session,
                        Changed,
                    }
                });
                if let Some(Open) = Open.as_ref() {
                    SendState(Open);
                }
            }
            Job::Hide => Open = None,
            Job::Updated(Ticket) => {
                if let Some(Open) = Open.as_ref().filter(|Open| Open.Ticket == Ticket) {
                    SendState(Open);
                }
            }
            Job::Invoke(Ticket, Action) => {
                let Some(Open) = Open.as_ref().filter(|Open| Open.Ticket == Ticket) else {
                    continue;
                };
                let Flags = Controls(&Open.Session).unwrap_or(0);
                if Flags & Action.Flag() == 0 {
                    continue;
                }
                let Result = match Action {
                    Action::Previous => Open.Session.TrySkipPreviousAsync(),
                    Action::Next => Open.Session.TrySkipNextAsync(),
                    Action::Toggle => {
                        let Toggle = Open
                            .Session
                            .TryTogglePlayPauseAsync()
                            .and_then(|Operation| Operation.get())
                            .unwrap_or(false);
                        if Toggle {
                            SendState(Open);
                            continue;
                        }
                        if Flags & PLAYING != 0 {
                            Open.Session.TryPauseAsync()
                        } else {
                            Open.Session.TryPlayAsync()
                        }
                    }
                };
                let _ = Result.and_then(|Operation| Operation.get());
                SendState(Open);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn SessionMatchingKeepsBrowserAppsSeparate() {
        let Player = Identity {
            Id: Some("Sonora.Player".into()),
            Exe: Some(r"c:\tools\sonora.exe".into()),
        };
        assert!(Player.Matches("sonora.player"));
        assert!(Player.Matches("Sonora"));
        assert!(Player.Matches(r"C:\Tools\Sonora.exe"));
        assert!(!Player.Matches(r"C:\Elsewhere\Sonora.exe"));
        let Pwa = Identity {
            Id: Some("Helium._crx_one".into()),
            Exe: Some(r"c:\helium\helium.exe".into()),
        };
        assert!(Pwa.Matches("Helium._crx_one"));
        assert!(!Pwa.Matches("Helium._crx_two"));
        assert!(!Pwa.Matches("Helium"));
    }
}
