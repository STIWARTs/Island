//! Linux Script reader TTS adapter using `spd-say` (speech-dispatcher).
//!
//! Runs strictly on demand when the user presses Read on the Script page.

use std::process::{Child, Command, Stdio};

/// Active `spd-say` speech handle.
pub struct ActiveSpeech {
    child: Option<Child>,
}

impl ActiveSpeech {
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = Command::new("spd-say")
            .arg("-C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    pub fn is_finished(&mut self) -> bool {
        match &mut self.child {
            None => true,
            Some(c) => matches!(c.try_wait(), Ok(Some(_)) | Err(_)),
        }
    }
}

impl Drop for ActiveSpeech {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Check if `spd-say` is installed on PATH.
pub fn available() -> bool {
    Command::new("which")
        .arg("spd-say")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Map words-per-minute (100..300) into `spd-say` rate (-100..100).
pub fn wpm_to_rate(wpm: u32) -> i32 {
    let clamped = wpm.clamp(100, 300) as i32;
    ((clamped - 175) * 100 / 125).clamp(-100, 100)
}

/// Start speaking `text` asynchronously using `spd-say -w`.
pub fn speak(text: &str, wpm: u32) -> Result<ActiveSpeech, String> {
    let clean = text.trim();
    if clean.is_empty() {
        return Err("Enter some text to read aloud.".to_string());
    }
    let rate = wpm_to_rate(wpm);
    let child = Command::new("spd-say")
        .args(["-w", "-r", &rate.to_string(), "--", clean])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not run spd-say (install speech-dispatcher): {e}"))?;
    Ok(ActiveSpeech { child: Some(child) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_maps_within_spd_say_bounds() {
        assert_eq!(wpm_to_rate(175), 0);
        assert!(wpm_to_rate(100) >= -100 && wpm_to_rate(100) < 0);
        assert!(wpm_to_rate(300) == 100);
    }
}
