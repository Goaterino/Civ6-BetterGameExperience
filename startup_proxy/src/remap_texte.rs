//! MPH's remap text shared by Windows (remap.rs) and macOS (macos_remap.rs): VotePanel.lua's
//! patch and the `remap_host_load` setting.

/// MPH's script, as the Lua hook names it (`options::script_name`).
pub const SCRIPT: &str = "votepanel.lua";

/// The host's `.mph_ui_snap`, sent once its restarted game is loaded: exactly once in the file.
pub(crate) const SEND: &str = r#"Network.SendChat(".mph_ui_snap",-2,-1)"#;
/// Only in MPH's remap code.
pub(crate) const MARK: &str = "GAME_HOST_IS_JUST_RELOADING";
pub(crate) const CALL: &str = "BGD_RemapSnap()";
/// MPH's restarts (`OnLocalHostRestart` and `.mph_ui_remap_execute`): armed first, so that the
/// host's first load may skip the terrain (remap_leger.rs).
pub(crate) const RESTART: &str = "Network.RestartGame()";
pub(crate) const RESTART_ARMED: &str = "BGD_RemapLeger(); Network.RestartGame()";
pub(crate) const BLOCK: &str = include_str!("remap.lua");

/// The `remap_host_load` setting (last occurrence wins; `on` by default).
pub fn enabled(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("remap_host_load=")).last().map(str::trim) != Some("off")
}

/// MPH's VotePanel.lua with the host's own load before `.mph_ui_snap`; `None` if it is not the
/// expected file.
pub fn patch_vote_panel(src: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(src).ok()?;
    if !text.contains(MARK) || text.matches(SEND).count() != 1 || text.contains(CALL) {
        return None;
    }
    let mut out = text.replacen(SEND, CALL, 1).replace(RESTART, RESTART_ARMED);
    out.push_str("\r\n");
    out.push_str(BLOCK);
    Some(out.into_bytes())
}
