//! Better Spectator Mod sous macOS : les deux retouches de proxy/src/mods_ui.rs (texte commun,
//! proxy/src/bsm_texte.rs), par l'accroche de `luaL_loadbuffer` (macos_lua.rs), par laquelle passent
//! aussi les scripts de gameplay (voir macos_mph.rs).
//!
//! Correctifs POL, comme sous Windows : `Data/Spectator.lua` n'écrit plus `SPEC_LAST_ID` (sinon la
//! propriété de partie diverge entre la machine du spectateur et les autres), et `Spectator_UI.lua`
//! garde le dernier joueur observé de son côté. Seulement quand les correctifs POL sont actifs
//! (`BgdPolActifs`, fixé par le verdict de l'hôte avant le chargement) : les mêmes sur chaque machine.

use super::bsm_texte::{dans_bsm, patch_spectateur_data, patch_spectateur_ui};

const DATA: &str = "spectator.lua";
const UI: &str = "spectator_ui.lua";

/// Script de BSM à retoucher : `nom` est le nom de fichier en minuscules (`script_name`).
pub fn concerne(chunk: &str, nom: &str) -> bool {
    (nom == DATA || nom == UI) && dans_bsm(chunk) && super::pol::BgdPolActifs() != 0
}

pub fn lua(_chunk: &str, nom: &str, src: &[u8]) -> Result<(Vec<u8>, &'static str), String> {
    if nom == DATA {
        patch_spectateur_data(src).map(|t| (t, "bsm : SPEC_LAST_ID plus écrit par Spectator.lua"))
    } else {
        patch_spectateur_ui(src).map(|t| (t, "bsm : dernier joueur observé gardé dans l'interface, tour repassé après une pause"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins_mac() {
        let bsm = "/Users/x/Library/Application Support/Steam/steamapps/workshop/content/289070/1916397407";
        assert!(dans_bsm(&format!("{bsm}/Data/Spectator.lua")));
        assert!(!dans_bsm("/x/Base/Assets/UI/Spectator.lua"));
        assert_eq!(super::super::options_texte::script_name(&format!(r"\Users\x\{bsm}\UI\Spectator_UI.lua")), UI);
    }

    /// Le mod installé, s'il l'est : les deux retouches s'appliquent.
    #[test]
    fn mod_installe() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let d = std::path::Path::new(&home).join("Library/Application Support/Steam/steamapps/workshop/content/289070/1916397407");
        let lire = |rel: &str| std::fs::read(d.join(rel)).ok();
        if let Some(src) = lire("Data/Spectator.lua") {
            assert!(lua("", DATA, &src).is_ok());
        }
        if let Some(src) = lire("UI/Spectator_UI.lua") {
            assert!(lua("", UI, &src).is_ok());
        }
    }
}
