//! Correctifs d'interface sous macOS, le pendant de `ui` (proxy/src/ui.rs) sous Windows : mêmes
//! textes (proxy/src/ui_texte.rs), posés par l'accroche de `luaL_loadbuffer` (macos_lua.rs) et de
//! la lecture XML (macos_xml.rs). Les natives macOS ne rendent qu'une chaîne (macos_options.rs dit
//! pourquoi) : une cale Lua devant chaque bloc rend les fonctions qu'il attend.
//!
//! Réglages lus dans `rollover_proxy.cfg`, comme sous Windows (dernière occurrence) :
//! - `ui_avancement=on|off` (on) : « x/y (+z) » à droite de la technologie et du dogme en cours
//!   (WorldTracker.lua, WorldTrackerResearch.xml, WorldTrackerCivic.xml). L'excédent « (+z) » est
//!   lu dans GameCore par l'export `BgdExcedent` du proxy (proxy/src/avancement_mac.rs), par la
//!   native `Civ6Proxy_MacExcedent(joueur, quoi)` ; sans lui, « x/y » seul.

use super::journal::log;
use super::options::{argument_n, lire, publier, rendre, LuaCFn};
use super::salon::PROXY;
use super::ui_texte;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::Ordering;

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Réglage `cle=on|off` de rollover_proxy.cfg (dernière occurrence), `defaut` sans lui.
pub(crate) fn reglage(cfg: &str, cle: &str, defaut: bool) -> bool {
    cfg.lines()
        .filter_map(|l| l.trim().split_once('='))
        .filter(|(k, _)| k.trim() == cle)
        .last()
        .map_or(defaut, |(_, v)| match v.trim() {
            "on" => true,
            "off" => false,
            _ => defaut,
        })
}

fn active(cle: &str, defaut: bool) -> bool {
    lire().map_or(defaut, |cfg| reglage(&cfg, cle, defaut))
}

/// Une fonction exportée par le proxy de GameCore, None sans lui.
unsafe fn export(nom: &str) -> Option<usize> {
    let h = PROXY.load(Ordering::Relaxed) as *mut c_void;
    if h.is_null() {
        return None;
    }
    let c = CString::new(nom).ok()?;
    let p = dlsym(h, c.as_ptr());
    (!p.is_null()).then_some(p as usize)
}

// ---------------------------------------------------------------------------------------------
// Avancement de la technologie et du dogme en cours.

const SCRIPT_AVANCEMENT: &str = "worldtracker.lua";

const CALE_AVANCEMENT: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_ui.rs).
if Civ6Proxy_MacExcedent ~= nil and BGD_Excedent == nil then
	BGD_Excedent = function(joueur, quoi)
		local s = Civ6Proxy_MacExcedent(string.format("%.0f", tonumber(joueur) or -1), string.format("%.0f", tonumber(quoi) or 0));
		if s == nil or s == "" then return nil; end
		return tonumber(s);
	end
end
"#;

/// `Civ6Proxy_MacExcedent(joueur, quoi)` : l'excédent en points, ou "" si rien n'est lisible.
unsafe extern "C-unwind" fn mac_excedent(l: *mut c_void) -> c_int {
    let (joueur, quoi) = (argument_n(l, 1), argument_n(l, 2));
    let (joueur, quoi) = (joueur.trim().parse::<i32>().unwrap_or(-1), quoi.trim().parse::<i32>().unwrap_or(0));
    let mut v = 0f64;
    let lu = export("BgdExcedent")
        .map(|f| std::mem::transmute::<usize, unsafe extern "C" fn(i32, i32, *mut f64) -> i32>(f)(joueur, quoi, &mut v) == 1)
        .unwrap_or(false);
    rendre(l, &if lu && v.is_finite() { format!("{v}") } else { String::new() })
}

const NATIVES_AVANCEMENT: [(LuaCFn, &str); 1] = [(mac_excedent, "Civ6Proxy_MacExcedent\0")];

/// WorldTracker.lua suivi de la cale et de `ui_avancement.lua`.
unsafe fn avancement(l: *mut c_void, src: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    let texte = ui_texte::patch_avancement(src)?;
    let excedent = export("BgdExcedent").is_some() && publier(l, &NATIVES_AVANCEMENT);
    if !excedent {
        log("ui : excédent de science et de culture non lu (proxy de GameCore ou native absents) : « x/y » seul");
    }
    // La cale avant le bloc, après l'original.
    let n = src.len();
    let mut out = texte[..n].to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(CALE_AVANCEMENT.as_bytes());
    out.extend_from_slice(&texte[n..]);
    Ok((out, "ui : avancement de la technologie et du dogme en cours"))
}

// ---------------------------------------------------------------------------------------------
// Aiguillage.

/// Script Lua de l'interface (nom en minuscules) : le texte corrigé, une erreur, ou None.
pub unsafe fn lua(l: *mut c_void, nom: &str, src: &[u8]) -> Option<Result<(Vec<u8>, &'static str), String>> {
    match nom {
        SCRIPT_AVANCEMENT if active("ui_avancement", true) => Some(avancement(l, src)),
        _ => None,
    }
}

/// Fichier XML de l'interface (nom en minuscules) : le texte corrigé et ce qui est fait, ou None.
pub fn xml(nom: &str, texte: &[u8]) -> Option<(Result<Vec<u8>, String>, &'static str)> {
    match nom {
        "worldtrackerresearch.xml" | "worldtrackercivic.xml" if active("ui_avancement", true) => {
            Some((ui_texte::patch_avancement_xml(texte), "ui"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reglages() {
        assert!(reglage("", "ui_avancement", true));
        assert!(!reglage("ui_avancement=off\n", "ui_avancement", true));
        assert!(reglage("ui_avancement=off\r\nui_avancement = on \r\n", "ui_avancement", false));
        assert!(!reglage("ui_avancement_x=on\n", "ui_avancement", false));
        assert!(reglage("ui_avancement=peut-être\n", "ui_avancement", true));
    }

    #[test]
    fn cale_et_bloc() {
        let src = b"function UpdateResearchPanel() end\nfunction UpdateCivicsPanel() end\nm_researchInstance = 1 m_civicsInstance = 2";
        let texte = ui_texte::patch_avancement(src).unwrap();
        assert!(texte.starts_with(src));
        assert!(CALE_AVANCEMENT.contains("BGD_Excedent = function"));
    }
}
