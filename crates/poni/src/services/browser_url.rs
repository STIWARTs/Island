//! Reads the active YouTube URL from a visible browser window using Windows UI
//! Automation, so the lyrics worker can fetch timed captions for playing
//! YouTube lectures without a browser extension.
//!
//! Runs on the lyrics worker (an MTA thread) only when a browser tab is
//! playing and song lyrics weren't found. Nothing runs at rest or on a timer.

use poni_core::yt_transcript;
use windows::core::{Interface, VARIANT};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, TRUE};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCondition,
    IUIAutomationValuePattern, TreeScope_Descendants, UIA_ControlTypePropertyId,
    UIA_EditControlTypeId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextW, IsWindowVisible,
};

const CONNECT_MS: u32 = 800;
const TRANSACTION_MS: u32 = 1200;

/// Browser top-level window classes (Chromium family and Firefox).
const BROWSER_CLASSES: [&str; 2] = ["Chrome_WidgetWin_1", "MozillaWindowClass"];

struct Search {
    title_needle: String,
    exact: Vec<HWND>,
    other: Vec<HWND>,
}

/// Find a YouTube video URL in a visible browser window whose title matches
/// `video_title` (falling back to any visible browser window if none match).
pub fn find_youtube_url(video_title: &str) -> Option<String> {
    let mut search = Search {
        title_needle: video_title.trim().to_lowercase(),
        exact: Vec::new(),
        other: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut search as *mut Search as isize));
    }
    if search.exact.is_empty() && search.other.is_empty() {
        return None;
    }
    let uia = create_uia()?;
    let cond = unsafe {
        uia.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_EditControlTypeId.0),
        )
    }
    .ok()?;
    for hwnd in search.exact.into_iter().chain(search.other) {
        if let Some(url) = read_url_from_window(&uia, &cond, hwnd) {
            if yt_transcript::extract_video_id(&url).is_some() {
                return Some(url);
            }
        }
    }
    None
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return TRUE;
    }
    let class = window_class(hwnd);
    if !BROWSER_CLASSES.contains(&class.as_str()) {
        return TRUE;
    }
    let title = window_title(hwnd);
    if title.is_empty() {
        return TRUE;
    }
    let search = unsafe { &mut *(lp.0 as *mut Search) };
    let tl = title.to_lowercase();
    if !search.title_needle.is_empty() && tl.contains(&search.title_needle) {
        search.exact.push(hwnd);
    } else if tl.contains("youtube") {
        search.other.push(hwnd);
    }
    TRUE
}

fn create_uia() -> Option<IUIAutomation> {
    if let Ok(u8) = unsafe {
        CoCreateInstance::<_, IUIAutomation2>(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
    } {
        let _ = unsafe { u8.SetConnectionTimeout(CONNECT_MS) };
        let _ = unsafe { u8.SetTransactionTimeout(TRANSACTION_MS) };
        if let Ok(base) = u8.cast::<IUIAutomation>() {
            return Some(base);
        }
    }
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()
}

fn read_url_from_window(
    uia: &IUIAutomation,
    cond: &IUIAutomationCondition,
    hwnd: HWND,
) -> Option<String> {
    let root = unsafe { uia.ElementFromHandle(hwnd) }.ok()?;
    let all = unsafe { root.FindAll(TreeScope_Descendants, cond) }.ok()?;
    let len = unsafe { all.Length() }.ok()?;
    for i in 0..len.min(64) {
        let Ok(el) = (unsafe { all.GetElement(i) }) else {
            continue;
        };
        let Ok(pat) = (unsafe { el.GetCurrentPattern(UIA_ValuePatternId) }) else {
            continue;
        };
        let Ok(val_pat) = pat.cast::<IUIAutomationValuePattern>() else {
            continue;
        };
        let Ok(val) = (unsafe { val_pat.CurrentValue() }) else {
            continue;
        };
        let s = val.to_string();
        if s.contains("youtube.com/") || s.contains("youtu.be/") {
            return Some(s);
        }
    }
    None
}

fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
