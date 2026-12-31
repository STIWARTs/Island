//! Windows built-in speech synthesis (`ISpVoice`, SAPI 5) for the Script page.
//!
//! Loaded lazily on the first [`Speech::speak`] call so nothing of `sapi.dll`
//! loads at startup or sits in memory while the Script page is idle. All
//! calls are non-blocking (`SPF_ASYNC`) on the UI thread.

use std::cell::OnceCell;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpObjectTokenCategory, ISpVoice, SpObjectTokenCategory, SpVoice, SPF_ASYNC,
    SPF_PURGEBEFORESPEAK,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

/// Registry category holding installed SAPI 5 voices.
const SPCAT_VOICES: PCWSTR = w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices");

/// SAPI speech rate range is -10..=10, where 0 is normal (~140 wpm).
const BASE_WPM: i32 = 140;
const WPM_PER_STEP: i32 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
}

#[derive(Default)]
pub struct Speech {
    voice: OnceCell<Option<ISpVoice>>,
    paused: bool,
    active_voice_id: String,
}

/// Convert a COM-allocated `PWSTR` to a `String` and free it.
unsafe fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// Trim verbose Windows prefixes/suffixes for compact UI display
/// (e.g. `"Microsoft David Desktop - English (United States)"` -> `"David"`).
pub fn short_voice_name(full: &str) -> &str {
    let s = full.strip_prefix("Microsoft ").unwrap_or(full);
    let s = s.split(" - ").next().unwrap_or(s);
    s.strip_suffix(" Desktop")
        .or_else(|| s.strip_suffix(" Mobile"))
        .unwrap_or(s)
        .trim()
}

/// List all available Windows SAPI 5 voices.
pub fn list_voices() -> Vec<VoiceInfo> {
    let Ok(cat): Result<ISpObjectTokenCategory, _> =
        (unsafe { CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL) })
    else {
        return Vec::new();
    };
    if unsafe { cat.SetId(SPCAT_VOICES, false) }.is_err() {
        return Vec::new();
    }
    let Ok(enum_tokens) = (unsafe { cat.EnumTokens(PCWSTR::null(), PCWSTR::null()) }) else {
        return Vec::new();
    };
    let mut count = 0u32;
    if unsafe { enum_tokens.GetCount(&mut count) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let Ok(token) = (unsafe { enum_tokens.Item(i) }) else {
            continue;
        };
        let id = unsafe { token.GetId() }
            .map(|p| unsafe { take_pwstr(p) })
            .unwrap_or_default();
        let name = unsafe { token.GetStringValue(PCWSTR::null()) }
            .map(|p| unsafe { take_pwstr(p) })
            .unwrap_or_default();
        if !id.is_empty() && !name.is_empty() {
            out.push(VoiceInfo { id, name });
        }
    }
    out
}

fn find_token(voice_id: &str) -> Option<ISpObjectToken> {
    if voice_id.is_empty() {
        return None;
    }
    let cat: ISpObjectTokenCategory =
        unsafe { CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL) }.ok()?;
    unsafe { cat.SetId(SPCAT_VOICES, false) }.ok()?;
    let enum_tokens = unsafe { cat.EnumTokens(PCWSTR::null(), PCWSTR::null()) }.ok()?;
    let mut count = 0u32;
    unsafe { enum_tokens.GetCount(&mut count) }.ok()?;
    for i in 0..count {
        let Ok(token) = (unsafe { enum_tokens.Item(i) }) else {
            continue;
        };
        let id = unsafe { token.GetId() }
            .map(|p| unsafe { take_pwstr(p) })
            .unwrap_or_default();
        if id == voice_id {
            return Some(token);
        }
    }
    None
}

impl Speech {
    fn get_or_init(&self) -> Option<&ISpVoice> {
        self.voice
            .get_or_init(
                || match unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) } {
                    Ok(v) => Some(v),
                    Err(e) => {
                        pwarn!("script: speech voice unavailable ({e})");
                        None
                    }
                },
            )
            .as_ref()
    }

    /// Select a voice by token id (empty = Windows default).
    pub fn set_voice(&mut self, voice_id: &str) {
        if self.active_voice_id == voice_id {
            return;
        }
        self.active_voice_id = voice_id.to_string();
        let Some(v) = self.get_or_init().cloned() else {
            return;
        };
        if voice_id.is_empty() {
            let _ = unsafe { v.SetVoice(None) };
        } else if let Some(tok) = find_token(voice_id) {
            let _ = unsafe { v.SetVoice(&tok) };
        }
    }

    /// Speak `text` asynchronously at `wpm`, replacing any current utterance.
    pub fn speak(&mut self, text: &str, wpm: u32, voice_id: &str) {
        if text.trim().is_empty() {
            self.stop();
            return;
        }
        self.set_voice(voice_id);
        let Some(v) = self.get_or_init().cloned() else {
            return;
        };
        if self.paused {
            let _ = unsafe { v.Resume() };
            self.paused = false;
        }
        let _ = unsafe { v.SetRate(wpm_to_rate(wpm)) };
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0);
        let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
        if let Err(e) = unsafe { v.Speak(PCWSTR(wide.as_ptr()), flags, None) } {
            pwarn!("script: speak failed ({e})");
        }
    }

    /// Pause the current utterance, if speaking.
    pub fn pause(&mut self) {
        if self.paused {
            return;
        }
        if let Some(v) = self.voice.get().and_then(|o| o.as_ref()) {
            let _ = unsafe { v.Pause() };
            self.paused = true;
        }
    }

    /// Resume a paused utterance.
    pub fn resume(&mut self, wpm: u32) {
        if !self.paused {
            return;
        }
        if let Some(v) = self.voice.get().and_then(|o| o.as_ref()) {
            let _ = unsafe { v.SetRate(wpm_to_rate(wpm)) };
            let _ = unsafe { v.Resume() };
            self.paused = false;
        }
    }

    /// Stop speaking immediately and clear any queued text.
    pub fn stop(&mut self) {
        if let Some(v) = self.voice.get().and_then(|o| o.as_ref()) {
            if self.paused {
                let _ = unsafe { v.Resume() };
                self.paused = false;
            }
            let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
            let _ = unsafe { v.Speak(PCWSTR::null(), flags, None) };
        }
    }

    /// Update the speaking rate while playing.
    pub fn set_rate(&self, wpm: u32) {
        if let Some(v) = self.voice.get().and_then(|o| o.as_ref()) {
            let _ = unsafe { v.SetRate(wpm_to_rate(wpm)) };
        }
    }
}

/// Map words-per-minute to SAPI's `-10..=10` rate scale.
pub fn wpm_to_rate(wpm: u32) -> i32 {
    ((wpm as i32 - BASE_WPM) / WPM_PER_STEP).clamp(-10, 10)
}

/// Return the slice of `text` starting at the `word`-th whitespace-delimited
/// word (matching `poni_core::script::wrap`'s word index).
pub fn slice_from_word(text: &str, word: usize) -> &str {
    if word == 0 {
        return text;
    }
    let mut count = 0usize;
    let mut in_word = false;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            in_word = false;
        } else if !in_word {
            if count == word {
                return &text[idx..];
            }
            count += 1;
            in_word = true;
        }
    }
    ""
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpm_maps_into_sapi_rate_bounds() {
        assert_eq!(wpm_to_rate(140), 0);
        assert_eq!(wpm_to_rate(60), -5);
        assert_eq!(wpm_to_rate(260), 8);
        assert_eq!(wpm_to_rate(0), -9);
        assert_eq!(wpm_to_rate(1000), 10);
    }

    #[test]
    fn slice_from_word_starts_at_requested_word() {
        let s = "Hello   world\nfrom here";
        assert_eq!(slice_from_word(s, 0), s);
        assert_eq!(slice_from_word(s, 1), "world\nfrom here");
        assert_eq!(slice_from_word(s, 2), "from here");
        assert_eq!(slice_from_word(s, 3), "here");
        assert_eq!(slice_from_word(s, 4), "");
    }
}
