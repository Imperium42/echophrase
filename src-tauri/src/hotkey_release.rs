// SPDX-FileCopyrightText: 2025-2026 Imperium42 LLC
//
// SPDX-License-Identifier: MPL-2.0

//! Fast key-release detection for hold-to-talk (Windows only).
//!
//! `RegisterHotKey` reports key presses only, so `global-hotkey` (under
//! `tauri-plugin-global-shortcut`) finds the release by polling the key every
//! 50 ms. A hold-to-talk stop therefore reached us 0-50 ms late. [`watch`] runs
//! on every shortcut press and polls the held key every millisecond instead,
//! then emits [`RELEASED_EVENT`] with the shortcut id. The frontend treats it
//! like the plugin's `Released` event; whichever arrives first wins and the
//! other is a no-op. See KNOWN_ISSUES.md ("Windows: key release arrives up to
//! 50 ms late").
//!
//! The plugin does not expose the virtual key it registered, so the key is
//! found by looking at what is held down at press time: when exactly one
//! non-modifier key is down, that is the hotkey's main key. Anything else
//! (already released, or another key held too) starts no watcher and the
//! plugin's slower event is the only one.

/// Emitted to the frontend with the shortcut id (`u32`) when the held key goes up.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const RELEASED_EVENT: &str = "hotkey-released";

/// Start watching for the release of the key that just triggered `shortcut_id`.
#[cfg(not(target_os = "windows"))]
pub fn watch<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _shortcut_id: u32) {}

/// Start watching for the release of the key that just triggered `shortcut_id`.
#[cfg(target_os = "windows")]
pub fn watch<R: tauri::Runtime>(app: &tauri::AppHandle<R>, shortcut_id: u32) {
    use std::time::{Duration, Instant};
    use tauri::Emitter;

    const POLL_INTERVAL: Duration = Duration::from_millis(1);
    /// Longer than any recording (hard cap 180 s); stops a watcher whose key never reads as up.
    const MAX_WATCH: Duration = Duration::from_secs(600);

    let Some(key) = single_held_key(key_is_down) else {
        return;
    };
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("hotkey-release".into())
        .spawn(move || {
            let started = Instant::now();
            while key_is_down(key) {
                if started.elapsed() > MAX_WATCH {
                    return;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            if let Err(e) = app.emit(RELEASED_EVENT, shortcut_id) {
                log::warn!("hotkey release: emit failed: {e}");
            }
        });
    if let Err(e) = spawned {
        log::warn!("hotkey release: could not start the watcher thread: {e}");
    }
}

#[cfg(target_os = "windows")]
fn key_is_down(virtual_key: u16) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    // The sign bit is set while the key is down.
    // SAFETY: GetAsyncKeyState takes any integer and has no preconditions.
    unsafe { GetAsyncKeyState(i32::from(virtual_key)) < 0 }
}

/// Virtual keys below this are mouse buttons and `VK_CANCEL`.
#[cfg(any(target_os = "windows", test))]
const FIRST_KEYBOARD_KEY: u16 = 0x08;
#[cfg(any(target_os = "windows", test))]
const LAST_KEYBOARD_KEY: u16 = 0xFE;

/// Shift, Control, Alt (generic and left/right) and the Windows keys.
#[cfg(any(target_os = "windows", test))]
fn is_modifier(virtual_key: u16) -> bool {
    matches!(virtual_key, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// The one non-modifier key that is down, or `None` when there are zero or several.
#[cfg(any(target_os = "windows", test))]
fn single_held_key(is_down: impl Fn(u16) -> bool) -> Option<u16> {
    let mut held =
        (FIRST_KEYBOARD_KEY..=LAST_KEYBOARD_KEY).filter(|&key| !is_modifier(key) && is_down(key));
    let first = held.next()?;
    held.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::single_held_key;

    const VK_SHIFT: u16 = 0x10;
    const VK_LCONTROL: u16 = 0xA2;
    const VK_A: u16 = 0x41;
    const VK_F15: u16 = 0x7E;
    const VK_LBUTTON: u16 = 0x01;

    fn held(keys: &[u16]) -> impl Fn(u16) -> bool + '_ {
        move |key| keys.contains(&key)
    }

    #[test]
    fn finds_the_main_key_of_a_plain_or_modified_hotkey() {
        assert_eq!(single_held_key(held(&[VK_F15])), Some(VK_F15));
        assert_eq!(
            single_held_key(held(&[VK_SHIFT, VK_LCONTROL, VK_A])),
            Some(VK_A)
        );
    }

    #[test]
    fn ignores_mouse_buttons() {
        assert_eq!(single_held_key(held(&[VK_LBUTTON, VK_F15])), Some(VK_F15));
    }

    #[test]
    fn gives_up_when_the_main_key_is_not_certain() {
        // already released by the time we looked
        assert_eq!(single_held_key(held(&[])), None);
        assert_eq!(single_held_key(held(&[VK_SHIFT])), None);
        // a second key is held too: either could be the hotkey
        assert_eq!(single_held_key(held(&[VK_A, VK_F15])), None);
    }
}
