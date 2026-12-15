//! Multiplayer Helper sous macOS : data/MP_helper.lua (script de gameplay du mod, exécuté par chaque
//! machine) suivi de `ui_mph_pm.lua`, comme le fait le proxy de GameCore Windows (proxy/src/ui.rs),
//! avec le texte commun (proxy/src/mph_texte.rs).
//!
//! Les scripts de gameplay passent par l'accroche de `luaL_loadbuffer` (macos_lua.rs) comme ceux de
//! l'interface : GameCore ne compile pas de Lua (HavokScript est lié dans l'exe, GameCore n'en
//! importe ni `luaL_loadbuffer` ni `hks_load`), et le chargeur de scripts du moteur (`LuaSystem`) est
//! le seul appelant de `luaL_loadbuffer` ; les autres chemins vers le compilateur sont les fonctions
//! Lua `load*` et `dofile` et les chaînes de l'exe (`luaL_loadstring`). `WorldCongress.lua` y passe
//! déjà (macos_congres.rs).
//!
//! La décision vient du proxy de GameCore, export `BgdSlotGarde` (proxy/src/macos.rs) : bit 0,
//! détours de `drop_slot` posés (sinon le script reste tel quel, comme sous Windows) ; bit 1,
//! `drop_slot::garde()`, détours posés et protection des départs active (`pol::departs`), la
//! décision de Windows, relue à chaque départ. La native ne rend qu'une chaîne : la cale rend
//! `Civ6RolloverProxy_SlotGarde()`, un nombre, comme sous Windows.

use super::mph_texte::patch_mph_pm;
use super::options::{publier, rendre, LuaCFn};
use super::salon::PROXY;
use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::Ordering;

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

pub(crate) const SCRIPT: &str = "mp_helper.lua";
pub(crate) const QUOI: &str = "mph : mouvements des absents laissés au jeu quand leur slot reste humain (protection des départs)";

const POSE: u32 = 1;
const GARDE: u32 = 2;

/// Bits de `BgdSlotGarde`, None sans proxy de GameCore ou sans l'export.
fn etat() -> Option<u32> {
    let h = PROXY.load(Ordering::Relaxed) as *mut c_void;
    if h.is_null() {
        return None;
    }
    let p = unsafe { dlsym(h, c"BgdSlotGarde".as_ptr()) };
    (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, extern "C" fn() -> u32>(p)() })
}

/// `Civ6Proxy_MacSlotGarde()` → `1` si le slot d'un joueur parti reste humain, sinon `0`.
unsafe extern "C-unwind" fn slot_garde(l: *mut c_void) -> c_int {
    rendre(l, if etat().unwrap_or(0) & GARDE != 0 { "1" } else { "0" })
}

const NATIVES: [(LuaCFn, &str); 1] = [(slot_garde, "Civ6Proxy_MacSlotGarde\0")];
const CALE: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_mph.rs).
if Civ6Proxy_MacSlotGarde ~= nil then
	Civ6RolloverProxy_SlotGarde = function() return tonumber(Civ6Proxy_MacSlotGarde()) or 0; end
end
"#;

/// Le script corrigé, la cale insérée entre l'original et le bloc ajouté (`corrige` commence par
/// `src`).
fn avec_cale(src: &[u8], mut corrige: Vec<u8>) -> Vec<u8> {
    corrige.splice(src.len()..src.len(), CALE.bytes());
    corrige
}

/// MP_helper.lua complété, None si les détours de `drop_slot` ne sont pas posés. Err : laissé tel
/// quel, MPH immobilise et rend les unités comme avant.
pub unsafe fn lua(l: *mut c_void, src: &[u8]) -> Option<Result<Vec<u8>, String>> {
    if etat().unwrap_or(0) & POSE == 0 {
        return None;
    }
    Some(patch_mph_pm(src).and_then(|corrige| {
        if publier(l, &NATIVES) {
            Ok(avec_cale(src, corrige))
        } else {
            Err("Civ6RolloverProxy_SlotGarde non posée, mouvements des absents laissés à MPH".into())
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::super::mph_texte::MPH_PM_BLOCK;
    use super::*;

    /// MP_helper.lua de MPH installé (Workshop Steam) : la cale entre le script et le bloc.
    #[test]
    fn script_installe() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let chemin = std::path::Path::new(&home).join("Library/Application Support/Steam/steamapps/workshop/content/289070/3307282026/data/MP_helper.lua");
        let Ok(src) = std::fs::read(&chemin) else { return };
        assert_eq!(super::super::options_texte::script_name(&chemin.to_string_lossy()), SCRIPT);
        let t = avec_cale(&src, patch_mph_pm(&src).unwrap());
        assert!(t.starts_with(&src) && t.ends_with(MPH_PM_BLOCK.as_bytes()));
        assert!(t[src.len()..].starts_with(CALE.as_bytes()), "cale entre le script et le bloc");
    }

    /// Les natives qu'attend le bloc sont rendues par la cale.
    #[test]
    fn cale() {
        for (i, _) in MPH_PM_BLOCK.match_indices("Civ6RolloverProxy_") {
            let nom: String = MPH_PM_BLOCK[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            assert!(CALE.contains(&format!("{nom} = function()")), "{nom} attendue mais non rendue");
        }
        assert!(CALE.contains(NATIVES[0].1.trim_end_matches('\0')));
        assert_eq!(etat(), None, "sans proxy de GameCore : rien");
    }
}
