//! Passer les logos au démarrage sous macOS (`sauter_logos`), le pendant de logos.rs.
//!
//! Sous macOS, l'exe lie `libBink2MacArm64.dylib` / `libBink2Macx64.dylib` et ouvre ses vidéos par
//! les imports `_BinkOpen` et `_BinkOpenWithOptions`. Leurs cases d'import sont remplacées (comme
//! `_dlopen`, macos.rs) : pour les deux logos, l'ouverture échoue comme pour un fichier absent, et
//! l'exe passe à la suite.
//!
//! Relevé dans Civ6_Exe_Child (Civ6 Aspyr, dépôt Steam 26407122), x86_64 `0x10097e150`, arm64 un
//! seul appel de chaque import (`0x1008da318`, `0x1008da548`) : la routine d'ouverture du lecteur
//! (CivTech `Movie_API_Bink.cpp`) résout le chemin demandé en UTF-32 (0x104 caractères), le convertit
//! en UTF-8 dans un tampon de pile et le passe en premier argument de `BinkOpen(nom, drapeaux | 0x4000)`
//! ou de `BinkOpenWithOptions(nom, options, drapeaux)`. Un retour nul libère la case du lecteur et
//! rend un échec, sans autre effet.
//!
//! Les vidéos de démarrage sont listées dans l'exe : `Bink2_Aspyr_Logo_Black_White_1080P_30FPS.bk2`,
//! `LOGO_2KFiraxis.bk2`, puis les introductions (`XP2_Opening.bk2`, `Expansion1Intro.bk2`,
//! `civ6_cinematic.bk2`), qui gardent leur réglage `PlayIntroVideo`. Pas de `logos.bk2` sous macOS :
//! le logo d'Aspyr en tient lieu.

use super::journal::log;
use super::macho;
use super::options::lire;
use super::salon_texte::actif_off;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};

type OpenFn = unsafe extern "C" fn(*const c_char, u32) -> *mut c_void;
type OpenOptionsFn = unsafe extern "C" fn(*const c_char, *const c_void, u32) -> *mut c_void;

static OPEN: AtomicUsize = AtomicUsize::new(0);
static OPEN_OPTIONS: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Un des deux logos de démarrage, d'après le nom du fichier.
fn nom_logo(chemin: &[u8]) -> bool {
    let nom = chemin.rsplit(|&c| c == b'/').next().unwrap_or(chemin);
    nom.eq_ignore_ascii_case(b"Bink2_Aspyr_Logo_Black_White_1080P_30FPS.bk2") || nom.eq_ignore_ascii_case(b"LOGO_2KFiraxis.bk2")
}

unsafe fn logo(nom: *const c_char) -> bool {
    !nom.is_null() && nom_logo(CStr::from_ptr(nom).to_bytes())
}

unsafe extern "C" fn ouvrir(nom: *const c_char, drapeaux: u32) -> *mut c_void {
    if logo(nom) {
        return std::ptr::null_mut();
    }
    let original: OpenFn = std::mem::transmute(OPEN.load(Ordering::Relaxed));
    original(nom, drapeaux)
}

unsafe extern "C" fn ouvrir_options(nom: *const c_char, options: *const c_void, drapeaux: u32) -> *mut c_void {
    if logo(nom) {
        return std::ptr::null_mut();
    }
    let original: OpenOptionsFn = std::mem::transmute(OPEN_OPTIONS.load(Ordering::Relaxed));
    original(nom, options, drapeaux)
}

/// Coupé par défaut sous macOS : essayé en jeu le 2026-12-09 (Apple Silicon, arm64), le démarrage
/// restait bloqué à 95 % avec les deux ouvertures en échec, et passait avec `sauter_logos=off`.
/// Seulement `sauter_logos=on`, le temps de trouver ce que l'exe attend après un échec. L'onglet
/// d'options montre ce défaut (`defauts_macos`, macos_options.rs).
fn active(cfg: &str) -> bool {
    !actif_off(cfg) && cfg.lines().filter_map(|l| l.trim().strip_prefix("sauter_logos=")).last().map(str::trim) == Some("on")
}

/// Remplace les deux imports, au chargement, avant toute vidéo.
pub unsafe fn installer(mh: *const macho::MachHeader64, slide: isize) -> Result<(), String> {
    if !active(&lire().unwrap_or_default()) {
        return Ok(());
    }
    // La bibliothèque Bink est une dépendance de l'exe : déjà chargée quand ce constructeur tourne.
    const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
    let open = dlsym(RTLD_DEFAULT, c"BinkOpen".as_ptr());
    let open_options = dlsym(RTLD_DEFAULT, c"BinkOpenWithOptions".as_ptr());
    if open.is_null() || open_options.is_null() {
        return Err("BinkOpen ou BinkOpenWithOptions introuvable, logos joués".into());
    }
    OPEN.store(open as usize, Ordering::Relaxed);
    OPEN_OPTIONS.store(open_options as usize, Ordering::Relaxed);
    let mut cases = 0;
    for (nom, accroche) in [("_BinkOpen", ouvrir as OpenFn as usize), ("_BinkOpenWithOptions", ouvrir_options as OpenOptionsFn as usize)] {
        let n = macho::hook_import(mh, slide, nom, accroche).map_err(|e| format!("import {nom} non modifiable ({e})"))?;
        if n == 0 {
            log(&format!("logos : import {nom} introuvable dans l'exe"));
        }
        cases += n;
    }
    if cases == 0 {
        return Err("aucun import Bink dans l'exe, logos joués".into());
    }
    log("logos : ouverture des deux vidéos de démarrage détournée (BinkOpen)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_les_deux_logos() {
        assert!(nom_logo(b"/Users/a/Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/Assets/Base/Platforms/MacOS/Movies/LOGO_2KFiraxis.bk2"));
        assert!(nom_logo(b"../../..//Bink2_Aspyr_Logo_Black_White_1080P_30FPS.bk2"));
        assert!(nom_logo(b"logo_2kfiraxis.BK2"));
        for autre in [&b"../../../civ6_cinematic.bk2"[..], b"../../../DLC/Expansion2/Platforms/Windows/Movies/XP2_Opening.bk2", b"TitleBG.bk2", b"logos.bk2", b"LOGO_2KFiraxis.bk2.old", b""] {
            assert!(!nom_logo(autre), "{}", String::from_utf8_lossy(autre));
        }
    }

    #[test]
    fn reglage() {
        assert!(!active(""), "coupé par défaut sous macOS");
        assert!(active("sauter_logos=on\n"));
        assert!(!active("sauter_logos=off\n"));
        assert!(!active("actif=off\n"));
        assert!(active("sauter_logos=off\nsauter_logos=on\n"));
    }
}
