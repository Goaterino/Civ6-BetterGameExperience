//! Multiplayer Helper : le correctif de data/MP_helper.lua (script de gameplay exécuté par chaque
//! machine), commun à Windows (ui.rs, proxy de GameCore) et macOS (startup_proxy/src/macos_mph.rs,
//! chargeur).

pub(crate) const MPH_PM_BLOCK: &str = include_str!("ui_mph_pm.lua");

/// data/MP_helper.lua de Multiplayer Helper (script de gameplay) suivi de `ui_mph_pm.lua` : quand
/// le slot d'un joueur parti reste humain (POL), OnDrop n'immobilise plus ses unités et OnConnect ne
/// leur ajoute plus rien. Correctif de bug, sans réglage (BGE-804165, BGE-407E6F).
pub fn patch_mph_pm(src: &[u8]) -> Result<Vec<u8>, String> {
    let has = |pat: &str| src.windows(pat.len()).any(|w| w == pat.as_bytes());
    if has("Civ6RolloverProxy (src/ui_mph_pm.lua)") {
        return Err("déjà corrigé".into());
    }
    for pat in [
        "CPL Helper Gameplay Script",
        "function OnDrop(",
        "function OnConnect(",
        "LuaEvents.UICPLPlayerDrop.Add( OnDrop )",
        "LuaEvents.UICPLPlayerConnect.Add( OnConnect )",
    ] {
        if !has(pat) {
            return Err(format!("{pat} introuvable"));
        }
    }
    let mut out = src.to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(MPH_PM_BLOCK.as_bytes());
    Ok(out)
}
