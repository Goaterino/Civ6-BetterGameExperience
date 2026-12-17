//! Team pings text shared by Windows (pings.rs) and macOS (startup_proxy/src/macos_signaux.rs):
//! the Lua blocks, the GenVFX.xml controls, the `ping_*` preferences and the WAV gain.
pub(crate) const SUPPORT: &str = concat!(
    include_str!("mods/pings/catalog.lua"),
    "\n",
    include_str!("mods/pings/common.lua")
);
pub(crate) const TEXT: &str = concat!(
    include_str!("../../textes/bgd_textes.lua"),
    "\n",
    include_str!("../../textes/bgd_texte.lua")
);
pub(crate) const MAP: &str = concat!(
    include_str!("mods/pings/bindings.lua"), "\n",
    include_str!("mods/pings/prefs.lua"), "\n",
    include_str!("mods/pings/limits.lua"),
    "\n",
    include_str!("mods/pings/map.lua")
);
pub(crate) const FILTER: &str = include_str!("mods/pings/filter.lua");
pub(crate) const CHAT: &str = concat!(
    include_str!("mods/pings/bindings.lua"), "\n",
    include_str!("mods/pings/prefs.lua"), "\n",
    include_str!("mods/pings/chat.lua")
);

// ---------------------------------------------------------------------------------------------
// Ping volume and keyboard chords kept in rollover_proxy.cfg (prefs.lua): Civ's
// UserConfiguration is emptied by every game load. Only `ping_*` keys with integer values.

pub(crate) const CFG_NAME: &str = "rollover_proxy.cfg";

pub(crate) fn pref_key(key: &str) -> bool {
    key.len() > 5 && key.starts_with("ping_") && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The value of `key` in the settings text, last occurrence winning as in `read_config`.
pub fn pref(cfg: &str, key: &str) -> Option<i32> {
    if !pref_key(key) {
        return None;
    }
    cfg.lines()
        .filter_map(|l| l.split_once('='))
        .filter(|(k, _)| k.trim() == key)
        .last()
        .and_then(|(_, v)| v.trim().parse().ok())
}

/// The settings text with `changes` (`ping_key=integer`, one per line): each key takes its
/// first line and loses the later ones, other lines stay, missing keys go at the end.
pub fn merge_prefs(existing: &str, changes: &str) -> Result<String, String> {
    let mut pending: Vec<(String, i32)> = Vec::new();
    for line in changes.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (k, v) = line.split_once('=').ok_or_else(|| format!("line without '=': {line}"))?;
        let k = k.trim();
        if !pref_key(k) {
            return Err(format!("not a ping setting: {k}"));
        }
        let v: i32 = v.trim().parse().ok().filter(|v| *v >= 0).ok_or_else(|| format!("invalid value for {k}"))?;
        pending.retain(|(pk, _)| pk != k);
        pending.push((k.to_string(), v));
    }
    let mut done: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for line in existing.lines() {
        let key = line.split_once('=').map(|(k, _)| k.trim());
        if key.is_some_and(|k| done.iter().any(|d| d == k)) {
            continue;
        }
        match key.and_then(|k| pending.iter().position(|(pk, _)| pk == k)) {
            Some(i) => {
                let (k, v) = pending.remove(i);
                out.push(format!("{k}={v}"));
                done.push(k);
            }
            None => out.push(line.to_string()),
        }
    }
    out.extend(pending.into_iter().map(|(k, v)| format!("{k}={v}")));
    let mut text = out.join("\r\n");
    text.push_str("\r\n");
    Ok(text)
}

// Keep the mod's locals out of the host script, including its limit on locals per chunk.
pub(crate) fn block(out: &mut Vec<u8>, body: &str) {
    for part in ["\ndo\nlocal function BGD_InstallPings()\n", SUPPORT, "\n", body,
        "\nend\nlocal ok, err = pcall(BGD_InstallPings)\nif not ok then print('BGE team pings: ' .. tostring(err)) end\nend\n"] {
        out.extend_from_slice(part.as_bytes());
    }
}

pub(crate) fn compose(map: bool, chat: bool, src: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // ChatLogic subscribes during include(), before ChatPanel.Initialize. Keep a UTF-8 BOM first.
    let src = if let Some(rest) = src.strip_prefix(b"\xef\xbb\xbf") {
        out.extend_from_slice(b"\xef\xbb\xbf");
        rest
    } else {
        src
    };
    if !map {
        block(&mut out, FILTER);
    }
    out.extend_from_slice(src);
    if map || chat {
        out.push(b'\n');
        out.extend_from_slice(TEXT.as_bytes());
        block(&mut out, if map { MAP } else { CHAT });
    }
    out
}

pub fn xml(src: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(src).map_err(|e| e.to_string())?;
    if text.contains("BGD_PingMap") {
        return Err("contrôles déjà présents".into());
    }
    let end = text
        .rfind("</Context>")
        .ok_or("balise </Context> introuvable")?;
    Ok([
        &text[..end],
        include_str!("mods/pings/map.xml"),
        &text[end..],
    ]
    .concat()
    .into_bytes())
}

// WAVs are standard PCM16. Locate RIFF chunks so editors can add metadata or stereo.
pub(crate) fn with_gain(wav: &[u8], percent: i32) -> Option<Vec<u8>> {
    if wav.get(..4)? != b"RIFF" || wav.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut pos = 12;
    let mut pcm = false;
    while pos + 8 <= wav.len() {
        let tag = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().ok()?) as usize;
        let start = pos + 8;
        let body = wav.get(start..start.checked_add(size)?)?;
        if tag == b"fmt " {
            pcm = body.get(..2)? == [1, 0] && body.get(14..16)? == [16, 0];
        } else if tag == b"data" && pcm && size > 0 && size % 2 == 0 {
            let mut out = wav.to_vec();
            for s in out[start..start + size].chunks_exact_mut(2) {
                let value = i16::from_le_bytes([s[0], s[1]]) as i32 * percent / 100;
                s.copy_from_slice(&(value as i16).to_le_bytes());
            }
            return Some(out);
        }
        pos = start + size + size % 2;
    }
    None
}
