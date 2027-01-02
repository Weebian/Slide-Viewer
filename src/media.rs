//! Video and sound through Windows' own media player (MFPlay).
#[cfg(windows)]
mod win {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::WindowsAndMessaging::*;

    pub struct Player { player: IMFPMediaPlayer, window: Option<HWND> }

    /// `area` is x, y, width, height inside the owner window; None means sound only.
    pub fn play(file: &std::path::Path, owner: isize, area: Option<[i32; 4]>) -> Option<Player> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let owner = HWND(owner as *mut _);
            let window = match area {
                Some([x, y, wd, ht]) => {
                    let mut p = POINT { x, y };
                    let _ = ClientToScreen(owner, &mut p);
                    Some(CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), PCWSTR::null(),
                        WS_POPUP | WS_VISIBLE, p.x, p.y, wd, ht, Some(owner), None, None, None).ok()?)
                }
                None => None,
            };
            let mut player = None;
            let url = HSTRING::from(file.as_os_str());
            MFPCreateMediaPlayer(&url, true, MFP_OPTION_NONE, None, window, Some(&mut player)).ok()?;
            Some(Player { player: player?, window })
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            unsafe {
                let _ = self.player.Shutdown();
                if let Some(w) = self.window { let _ = DestroyWindow(w); }
            }
        }
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub struct Player;
#[cfg(not(windows))]
pub fn play(_: &std::path::Path, _: isize, _: Option<[i32; 4]>) -> Option<Player> { None }
