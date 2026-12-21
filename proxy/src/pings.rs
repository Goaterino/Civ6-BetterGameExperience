//! Team pings reuse the negotiated lobby verdict and the game's private chat transport.
//! GenVFX lives under WorldViewControls and owns no input or update handler in the stock game.
use crate::exe::is_file;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
pub use crate::pings_texte::{merge_prefs, pref, xml};
use crate::pings_texte::{compose, with_gain, CFG_NAME};

fn cfg_path() -> Option<std::path::PathBuf> {
    crate::self_dir().map(|d| d.join(CFG_NAME))
}

pub fn read_pref(key: &str) -> Option<i32> {
    pref(&std::fs::read_to_string(cfg_path()?).ok()?, key)
}

pub fn save_prefs(changes: &str) -> Result<(), String> {
    let path = cfg_path().ok_or("game folder not found")?;
    let existing = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("cannot read {CFG_NAME}: {e}")),
    };
    let text = merge_prefs(&existing, changes)?;
    if text != existing {
        std::fs::write(&path, text).map_err(|e| format!("cannot write {CFG_NAME}: {e}"))?;
        crate::log(&format!("pings : {CFG_NAME} saved ({})", changes.lines().collect::<Vec<_>>().join(", ")));
    }
    Ok(())
}

pub fn lua(chunk: &str, src: &[u8]) -> Option<Vec<u8>> {
    let map = is_file(chunk, "GenVFX.lua");
    let chat = is_file(chunk, "ChatPanel.lua");
    if !(map || chat || is_file(chunk, "WorldTracker.lua")) || !crate::pol::actifs() {
        return None;
    }
    Some(compose(map, chat, src))
}

const SOUNDS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/ping_audio.rs"));

#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(sound: *const u8, module: *mut c_void, flags: u32) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn GetWindowThreadProcessId(window: *mut c_void, pid: *mut u32) -> u32;
}

type Cache = Mutex<HashMap<(usize, i32), Vec<u8>>>;
static CACHE: OnceLock<Cache> = OnceLock::new();

pub fn stop() {
    if let Some(cache) = CACHE.get() {
        if let Ok(mut sounds) = cache.lock() {
            if !sounds.is_empty() {
                unsafe {
                    PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
                }
                sounds.clear();
            }
        }
    }
}

pub fn play(name: &[u8], percent: i32, mute_unfocused: bool) {
    if !(1..=100).contains(&percent) {
        return;
    }
    let Some((index, (_, wav))) = SOUNDS
        .iter()
        .enumerate()
        .find(|(_, (id, _))| id.as_bytes() == name)
    else {
        return;
    };
    if mute_unfocused {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
        if owner != std::process::id() {
            return;
        }
    }
    // SND_MEMORY | SND_ASYNC needs immutable storage until playback ends. At most 100
    // gain variants per shipped cue, created only for levels actually used.
    let Ok(mut cache) = CACHE.get_or_init(Default::default).lock() else {
        return;
    };
    let data = match cache.entry((index, percent)) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => {
            let Some(bytes) = with_gain(wav, percent) else {
                return;
            };
            entry.insert(bytes)
        }
    };
    unsafe {
        PlaySoundW(
            data.as_ptr(),
            std::ptr::null_mut(),
            0x0004 | 0x0001 | 0x0002,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_cues_are_valid_pcm_and_match_the_catalog() {
        let catalog = include_str!("mods/pings/catalog.lua");
        for name in catalog
            .split("sound=\"")
            .skip(1)
            .map(|s| s.split('"').next().unwrap())
        {
            let (_, wav) = SOUNDS
                .iter()
                .find(|(id, _)| *id == name)
                .expect("missing ping WAV");
            assert_eq!(with_gain(wav, 100).as_deref(), Some(*wav));
            assert_ne!(with_gain(wav, 25).unwrap(), *wav);
        }
    }
    #[test]
    fn saved_ping_preferences() {
        let cfg = "actif=on\r\nping_volume=50\r\n# note\r\nping_volume=75\r\n";
        assert_eq!(pref(cfg, "ping_volume"), Some(75), "last occurrence wins");
        assert_eq!(pref(cfg, "ping_key_TeamPingWheel_0"), None);
        assert_eq!(pref(cfg, "actif"), None, "only ping_* keys");
        let merged = merge_prefs(cfg, "ping_volume=25\nping_key_TeamPingWheel_1=267").unwrap();
        assert_eq!(merged, "actif=on\r\nping_volume=25\r\n# note\r\nping_key_TeamPingWheel_1=267\r\n");
        assert_eq!(merge_prefs("", "ping_volume=0").unwrap(), "ping_volume=0\r\n");
        assert!(merge_prefs(cfg, "actif=off").is_err(), "other settings are not the pings' to change");
        assert!(merge_prefs(cfg, "ping_volume=-1").is_err());
        assert!(merge_prefs(cfg, "ping_volume=1\r\nping_x=y").is_err());
    }

    #[test]
    fn preserves_context_and_installs_filters_before_subscribers() {
        let xml = xml(b"<Context><Container ID=\"Stock\"/></Context>").unwrap();
        assert!(
            xml.ends_with(b"</Context>") && xml.starts_with(b"<Context><Container ID=\"Stock\"/>")
        );
        assert!(super::xml(&xml).is_err());
        let chat = String::from_utf8(compose(false, true, b"\xef\xbb\xbf--StockChat")).unwrap();
        assert!(chat.starts_with('\u{feff}'));
        assert!(chat.find("function chat.Add").unwrap() < chat.find("--StockChat").unwrap());
        assert!(
            chat.find("--StockChat").unwrap()
                < chat.find("RegisterCommitCallback(submit)").unwrap()
        );
    }
}
