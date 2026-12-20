//! Presets de Multiplayer Helper (MPH, Workshop 3307282026) : correctifs et équipes automatiques.
//! Voir analyses/lobby/README.md, L2 et L2b.
//!
//! - `hostgame.lua` (celui de MPH) : `CheckPreset` écrit en dur `CITY_STATE_COUNT = 12` pour
//!   « PPL Team » (preset 9). Hors de l'intervalle de la taille de carte (Duel 0-6, Tiny 0-10), le
//!   nombre retombe à 0 au rafraîchissement suivant ; sinon il écrase le choix de l'hôte, et chez un
//!   client qui rejoint il diverge en silence. La ligne est retirée : le nombre suit le défaut de la
//!   taille de carte (Small depuis option_partie.lua). Le même fichier reçoit `presets_equipes.lua` :
//!   équipes des emplacements posées par l'hôte pour les presets d'équipe (réglage
//!   `equipes_presets`).
//! - `gamesetuplogic.lua` (du jeu ou de MPH) : `MapSize_ValueChanged` remet le nombre de
//!   cités-États au défaut de la taille à chaque appel, y compris quand la taille n'a pas changé et
//!   que seuls les bornes de `MapConfiguration` sont à resynchroniser (ouverture du salon). Le
//!   nombre choisi par l'hôte est alors perdu. `presets_taille.lua` le garde dans ce cas.
//!
//! Les lignes des presets PPL (taille, niveau de la mer, carte, Goody Huts) sont corrigées dans la
//! base de configuration par option_partie.lua.

use crate::log;
use std::ffi::c_void;

pub(crate) const SCRIPT_HOTE: &str = "hostgame.lua";
pub(crate) const SCRIPT_LOGIQUE: &str = "gamesetuplogic.lua";

/// L'écriture en dur du preset 9 dans `CheckPreset`.
const CS_EN_DUR: &[u8] = br#"GameConfiguration.SetValue("CITY_STATE_COUNT",12)"#;
const CS_RETIRE: &[u8] = br#"--[[ BetterGameExperience : CITY_STATE_COUNT=12 removed (presets_mph.rs) ]]"#;

const BLOC_EQUIPES: &str = include_str!("presets_equipes.lua");
const BLOC_TAILLE: &str = include_str!("presets_taille.lua");

const NATIVES: crate::options::Natives = &[
    (lua_equipes, b"Civ6Proxy_EquipesPresets\0"),
    (crate::salon::lua_log, b"Civ6Proxy_Journal\0"),
];
const NATIVES_TAILLE: crate::options::Natives = &[(crate::salon::lua_log, b"Civ6Proxy_Journal\0")];

/// Le réglage `equipes_presets` (dernière occurrence ; `on` par défaut).
pub fn equipes_actives(cfg: &str) -> bool {
    !crate::salon::actif_off(cfg)
        && cfg.lines().filter_map(|l| l.trim().strip_prefix("equipes_presets=")).last().map(str::trim) != Some("off")
}

/// `Civ6Proxy_EquipesPresets()` → 1 si l'hôte pose les équipes des presets d'équipe, 0 sinon. Relu
/// à chaque appel : le réglage prend effet sans redémarrer.
unsafe extern "C-unwind" fn lua_equipes(l: *mut c_void) -> i32 {
    let Some(h) = crate::options::hks() else { return 0 };
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    (h.push_integer)(l, equipes_actives(&cfg) as i32);
    1
}

/// Le réglage `choix_equipe` (dernière occurrence ; `on` par défaut) : choix de sa place à l'arrivée
/// dans le salon d'un preset d'équipe (salon_placement.lua), et spectateurs permis sur tous les
/// emplacements (option_partie.lua).
pub fn choix_equipe_actif(cfg: &str) -> bool {
    !crate::salon::actif_off(cfg)
        && cfg.lines().filter_map(|l| l.trim().strip_prefix("choix_equipe=")).last().map(str::trim) != Some("off")
}

/// `Civ6Proxy_ChoixEquipe()` → 1 si le choix de sa place à l'arrivée est actif sur cette machine, 0
/// sinon. Relu à chaque appel.
pub(crate) unsafe extern "C-unwind" fn lua_choix_equipe(l: *mut c_void) -> i32 {
    let Some(h) = crate::options::hks() else { return 0 };
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    (h.push_integer)(l, choix_equipe_actif(&cfg) as i32);
    1
}

/// `CheckPreset` sans le 12 en dur, ou None si la ligne n'y est pas exactement une fois (hostgame.lua
/// du jeu, autre version de MPH).
pub(crate) fn retirer_cs_en_dur(src: &[u8]) -> Option<Vec<u8>> {
    let mut trouves = src.windows(CS_EN_DUR.len()).enumerate().filter(|(_, w)| *w == CS_EN_DUR).map(|(i, _)| i);
    let i = trouves.next()?;
    if trouves.next().is_some() {
        return None;
    }
    let mut out = src[..i].to_vec();
    out.extend_from_slice(CS_RETIRE);
    out.extend_from_slice(&src[i + CS_EN_DUR.len()..]);
    Some(out)
}

fn ajouter(mut out: Vec<u8>, bloc: &str) -> Vec<u8> {
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(bloc.as_bytes());
    out
}

/// HostGame.lua de MPH : sans le 12 en dur, suivi du bloc des équipes. None pour un autre
/// HostGame.lua (celui du jeu n'a pas de presets).
pub(crate) fn patch_hostgame(src: &[u8]) -> Option<Vec<u8>> {
    if !src.windows(b"MPH_PRESET".len()).any(|w| w == b"MPH_PRESET") {
        return None;
    }
    let corrige = retirer_cs_en_dur(src).unwrap_or_else(|| {
        log("presets : CITY_STATE_COUNT=12 introuvable dans CheckPreset (autre version de MPH), laissé tel quel");
        src.to_vec()
    });
    Some(ajouter(corrige, BLOC_EQUIPES))
}

pub(crate) unsafe fn prepare_hostgame(l: *mut c_void, src: &[u8]) -> Option<Vec<u8>> {
    let text = patch_hostgame(src)?;
    crate::options::publish_natives(l, NATIVES, "presets");
    Some(text)
}

/// GameSetupLogic.lua suivi du bloc qui garde le nombre de cités-États quand la taille ne change pas.
pub(crate) fn patch_gamesetuplogic(src: &[u8]) -> Vec<u8> {
    ajouter(src.to_vec(), BLOC_TAILLE)
}

pub(crate) unsafe fn prepare_gamesetuplogic(l: *mut c_void, src: &[u8]) -> Vec<u8> {
    crate::options::publish_natives(l, NATIVES_TAILLE, "presets");
    patch_gamesetuplogic(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MPH: &str = r"C:\Program Files (x86)\Steam\steamapps\workshop\content\289070\3307282026\ui";

    #[test]
    fn reglage() {
        assert!(equipes_actives(""));
        assert!(!equipes_actives("equipes_presets=off\n"));
        assert!(equipes_actives("equipes_presets=off\nequipes_presets=on\n"), "la dernière occurrence compte");
        assert!(!equipes_actives("actif=off\n"), "interrupteur général");
        assert!(choix_equipe_actif(""));
        assert!(!choix_equipe_actif("choix_equipe=off\n"));
        assert!(choix_equipe_actif("choix_equipe=off\nchoix_equipe=on\n"), "la dernière occurrence compte");
        assert!(!choix_equipe_actif("actif=off\n"), "interrupteur général");
        assert!(choix_equipe_actif("equipes_presets=off\n"), "réglage à part des équipes automatiques");
    }

    #[test]
    fn douze_retire() {
        let src = b"if currentPreset == 9 then\r\n\t\t\tGameConfiguration.SetValue(\"CITY_STATE_COUNT\",12)\r\n\t\tend";
        let out = retirer_cs_en_dur(src).unwrap();
        assert!(!out.windows(CS_EN_DUR.len()).any(|w| w == CS_EN_DUR));
        assert!(out.ends_with(b"]]\r\n\t\tend"));
        assert!(retirer_cs_en_dur(b"x = 1").is_none());
        assert!(retirer_cs_en_dur(&[&src[..], &src[..]].concat()).is_none(), "deux fois : autre version, rien");
        assert!(patch_hostgame(b"function OnShow() end").is_none(), "HostGame.lua du jeu : intact");
        // Le HostGame.lua installé de MPH : la ligne y est une seule fois.
        if let Ok(f) = std::fs::read(format!(r"{MPH}\hostgame.lua")) {
            assert!(retirer_cs_en_dur(&f).is_some());
            assert!(patch_hostgame(&f).unwrap().ends_with(BLOC_EQUIPES.as_bytes()));
        }
        if let Ok(f) = std::fs::read(format!(r"{MPH}\gamesetuplogic.lua")) {
            assert!(String::from_utf8_lossy(&f).contains("function MapSize_ValueChanged(p)"));
        }
    }

    #[test]
    fn natives_utilisees() {
        for (natives, bloc) in [(NATIVES, BLOC_EQUIPES), (NATIVES_TAILLE, BLOC_TAILLE)] {
            for &(_, name) in natives {
                let name = std::str::from_utf8(&name[..name.len() - 1]).unwrap();
                assert!(bloc.contains(name), "{name} posée mais pas utilisée");
            }
            for (i, _) in bloc.match_indices("Civ6Proxy_") {
                let nom: String = bloc[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                assert!(natives.iter().any(|&(_, n)| &n[..n.len() - 1] == nom.as_bytes()), "{nom} utilisée mais pas posée");
            }
        }
    }
}
