//! État des correctifs POL et de la protection des départs sous macOS, le pendant des parties POL et
//! départs de salon.rs : le proxy de GameCore (proxy/src/pol_mac.rs) lit les exports `BgdPolActifs`
//! (avant chaque correctif POL) et `BgdDepartsActifs` (avant `drop_slot` et `absent_reactivation`)
//! de ce chargeur. `priorites` y lit aussi `BgdPrioritesTour`, l'option de partie `BGD_PRIORITES_TOUR`,
//! et `duree_guerre` l'export `BgdDureeGuerre`, l'option `BGD_DUREE_GUERRE` (un entier) : mises à 0 à
//! l'ouverture du salon et posées par `chargement.lua` à chaque écran de chargement. La durée de guerre est
//! aussi remise à 0 quand LoadScreen.lua est compilé (`chargement_lua`).
//!
//! Comme sous Windows : le salon (macos_salon.rs) les met à 0 à chaque ouverture puis au verdict de
//! l'hôte ; une partie locale (solo, hotseat) active les correctifs POL au chargement, par
//! `chargement.lua` ajouté à la fin de `LoadScreen.lua`, qui rattrape aussi un verdict arrivé après
//! le compte à rebours. La protection des départs a son propre niveau (`NIVEAU_DEPARTS`), annoncé
//! par le Mac comme par le PC : entre un PC et un Mac de même niveau, elle est active partout, bien
//! que les versions diffèrent (`-macos-partiel`, `macos_pol=off`) et que les correctifs POL soient
//! coupés.

use super::journal::log;
use super::options::{argument_n, publier, rendre, LuaCFn};
use super::version::NIVEAU_DEPARTS;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

pub(crate) use super::salon_texte::SCRIPT_CHARGEMENT;
use super::salon_texte::CHARGEMENT_BLOCK;

static POL: AtomicBool = AtomicBool::new(false);
/// Protection des départs active pour la partie en cours (salon.lua, `BGD_DepartsActifs`).
/// Désactivée tant que l'interface n'a rien dit.
static DEPARTS: AtomicBool = AtomicBool::new(false);

/// Lu par le proxy de GameCore avant chaque correctif POL : 1 s'ils sont actifs pour la partie en
/// cours.
#[no_mangle]
pub extern "C" fn BgdPolActifs() -> u32 {
    POL.load(Ordering::Relaxed) as u32
}

/// Lu par le proxy de GameCore avant `drop_slot` et `absent_reactivation` : 1 si la protection des
/// départs est active pour la partie en cours (`pol::departs` y ajoute les correctifs POL).
#[no_mangle]
pub extern "C" fn BgdDepartsActifs() -> u32 {
    DEPARTS.load(Ordering::Relaxed) as u32
}

/// Option de partie « Fair Wonders & Great People (BGE) » (`BGD_PRIORITES_TOUR`) cochée pour la partie
/// chargée. Décochée tant que l'interface n'a rien dit.
static PRIORITES: AtomicBool = AtomicBool::new(false);

/// Lu par le proxy de GameCore (proxy/src/priorites_mac.rs) : 1 si l'option est cochée.
#[no_mangle]
pub extern "C" fn BgdPrioritesTour() -> u32 {
    PRIORITES.load(Ordering::Relaxed) as u32
}

/// Option de partie « Minimum War Duration (BGE) » (`BGD_DUREE_GUERRE`) pour la partie chargée : une
/// valeur du menu, ou 0 pour ne rien changer.
static GUERRE: AtomicI32 = AtomicI32::new(0);

/// Lu par le proxy de GameCore (proxy/src/duree_guerre_mac.rs).
#[no_mangle]
pub extern "C" fn BgdDureeGuerre() -> i32 {
    GUERRE.load(Ordering::Relaxed)
}

/// Un booléen Lua passé en nombre : `1`, que HavokScript peut rendre `1.0` en chaîne.
fn vaut_un(v: &str) -> bool {
    v.trim().parse::<f64>().is_ok_and(|x| x == 1.0)
}

/// `Civ6Proxy_FixerPol(actif, raison)`, actif 1 ou 0. Journalisé quand il change (le salon
/// l'appelle à chaque publication).
pub(crate) unsafe extern "C-unwind" fn fixer_pol(l: *mut c_void) -> c_int {
    let actif = vaut_un(&argument_n(l, 1));
    if POL.swap(actif, Ordering::Relaxed) != actif {
        let raison = argument_n(l, 2);
        log(&format!("pol : correctifs POL {} ({raison})", if actif { "actifs" } else { "désactivés" }));
    }
    // Gros morceaux réseau : jamais sans les correctifs POL (macos_debit.rs).
    if !actif {
        super::debit::pol_off();
    }
    0
}

/// `Civ6Proxy_FixerDeparts(actif, raison)`, actif 1 ou 0 : l'état de la protection des départs lu
/// par le proxy de GameCore. Journalisé quand il change.
pub(crate) unsafe extern "C-unwind" fn fixer_departs(l: *mut c_void) -> c_int {
    let actif = vaut_un(&argument_n(l, 1));
    if DEPARTS.swap(actif, Ordering::Relaxed) != actif {
        let raison = argument_n(l, 2);
        log(&format!("départs : protection des départs (niveau {NIVEAU_DEPARTS}) {} ({raison})", if actif { "active" } else { "coupée" }));
    }
    0
}

/// `Civ6Proxy_PrioritesTour(actif)`, actif 1 ou 0 : l'option de partie `BGD_PRIORITES_TOUR`. Journalisé
/// quand elle change.
pub(crate) unsafe extern "C-unwind" fn priorites_tour(l: *mut c_void) -> c_int {
    let actif = vaut_un(&argument_n(l, 1));
    if PRIORITES.swap(actif, Ordering::Relaxed) != actif {
        log(&format!("option : merveilles et personnages au plus méritant {}", if actif { "cochée" } else { "décochée" }));
    }
    0
}

/// `Civ6Proxy_DureeGuerre(valeur)`, un entier en texte : l'option de partie `BGD_DUREE_GUERRE`. Une valeur
/// hors du menu compte pour 0. Journalisé quand elle change.
pub(crate) unsafe extern "C-unwind" fn duree_guerre(l: *mut c_void) -> c_int {
    let texte = argument_n(l, 1);
    let valeur = super::duree_guerre_regle::lire(&texte);
    if GUERRE.swap(valeur, Ordering::Relaxed) != valeur {
        log(&format!("option : durée minimale de guerre {valeur} (0 : celle du jeu ou du mod)"));
    }
    if valeur == 0 && !matches!(texte.trim(), "0" | "0.0") {
        log(&format!("option : durée minimale de guerre {texte:?} refusée, celle du jeu ou du mod"));
    }
    0
}

/// `Civ6Proxy_MacNiveauDeparts()` → `NIVEAU_DEPARTS`, en texte.
pub(crate) unsafe extern "C-unwind" fn niveau_departs(l: *mut c_void) -> c_int {
    rendre(l, &NIVEAU_DEPARTS.to_string())
}

/// `Civ6Proxy_MacDepartsActifs()` → `1` si la protection des départs est active sur cette machine,
/// sinon `0`.
pub(crate) unsafe extern "C-unwind" fn departs_actifs(l: *mut c_void) -> c_int {
    rendre(l, if BgdDepartsActifs() != 0 { "1" } else { "0" })
}

/// Cale placée devant les blocs du salon, du chargement et de la partie : les fonctions à nombre
/// qu'ils attendent, sur les natives macOS à une seule chaîne.
pub(crate) const CALE_DEPARTS: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_pol.rs).
if Civ6Proxy_MacNiveauDeparts ~= nil then
	Civ6Proxy_NiveauDeparts = function() return tonumber(Civ6Proxy_MacNiveauDeparts()) or 0; end
end
if Civ6Proxy_MacDepartsActifs ~= nil then
	Civ6Proxy_DepartsActifs = function() return tonumber(Civ6Proxy_MacDepartsActifs()) or 0; end
end
"#;

const NATIVES: [(LuaCFn, &str); 7] = [
    (super::salon::journal, "Civ6Proxy_Journal\0"),
    (fixer_pol, "Civ6Proxy_FixerPol\0"),
    (fixer_departs, "Civ6Proxy_FixerDeparts\0"),
    (niveau_departs, "Civ6Proxy_MacNiveauDeparts\0"),
    super::absent::NATIVES_CHARGEMENT[0],
    (priorites_tour, "Civ6Proxy_PrioritesTour\0"),
    (duree_guerre, "Civ6Proxy_DureeGuerre\0"),
];

/// LoadScreen.lua suivi de la cale et de `chargement.lua`, si les natives sont posées.
pub unsafe fn chargement_lua(l: *mut c_void, src: &[u8]) -> Vec<u8> {
    // Comme `salon::oublier_duree_guerre` sous Windows : la durée de guerre de la partie précédente ne
    // doit pas être appliquée à celle qui se charge. Même si les natives ne sont pas posées.
    GUERRE.store(0, Ordering::Relaxed);
    let mut out = src.to_vec();
    if !publier(l, &NATIVES) {
        log("chargement : natives non posées, correctifs POL coupés");
        return out;
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(CALE_DEPARTS.as_bytes());
    out.extend_from_slice(CHARGEMENT_BLOCK.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booleen() {
        assert!(vaut_un("1") && vaut_un("1.0") && vaut_un(" 1 "));
        assert!(!vaut_un("0") && !vaut_un("") && !vaut_un("oui"));
    }

    /// Compiler LoadScreen.lua oublie la durée de guerre de la partie précédente.
    #[test]
    fn duree_guerre_oubliee_au_chargement() {
        GUERRE.store(10, Ordering::Relaxed);
        // Hors du jeu, les fonctions de Lua sont inconnues : natives non posées, `l` n'est pas lu.
        unsafe { chargement_lua(std::ptr::null_mut(), b"Initialize();") };
        assert_eq!(BgdDureeGuerre(), 0);
    }

    #[test]
    fn natives_utilisees() {
        for (_, nom) in NATIVES {
            let nom = nom.trim_end_matches('\0');
            assert!(CHARGEMENT_BLOCK.contains(nom) || CALE_DEPARTS.contains(&format!("{nom}()")), "{nom} posée mais pas utilisée");
        }
        // Chaque native qu'attend chargement.lua est posée ou rendue par la cale.
        for (i, _) in CHARGEMENT_BLOCK.match_indices("Civ6Proxy_") {
            let nom: String = CHARGEMENT_BLOCK[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let posee = NATIVES.iter().any(|(_, n)| n.trim_end_matches('\0') == nom);
            assert!(posee || CALE_DEPARTS.contains(&format!("{nom} = function")), "{nom} attendue mais ni posée ni rendue");
        }
        assert_eq!(super::super::options_texte::script_name(r"C:\Emu\AppAssets\Base\Assets\UI\LoadScreen.lua"), SCRIPT_CHARGEMENT);
    }
}
