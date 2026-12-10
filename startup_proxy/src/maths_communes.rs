//! Un seul chemin de calcul en virgule flottante pour tous les CPU (`maths_communes=on`, par défaut),
//! dans toutes les parties, quel que soit le verdict du salon : ce n'est pas un correctif POL.
//!
//! GameCore importe `exp`, `expf`, `logf`, `pow` et `powf` du `ucrtbase.dll` du système (par
//! `api-ms-win-crt-math-l1-1-0.dll` ; jeux 1.0.12.72 et 1.0.12.74). Au démarrage, l'UCRT choisit
//! pour elles l'un de deux chemins : les instructions FMA3 si le CPU les a, sinon du SSE2 simple.
//! Les deux n'arrondissent pas toujours de la même façon (`exp` diffère sur environ 0,14 % des
//! entrées) : deux joueurs aux CPU différents peuvent obtenir des résultats différents dans la même
//! partie.
//!
//! Le module fait passer l'UCRT sur son chemin sans FMA par `_set_FMA3_enable(0)` : chaque machine
//! calcule alors comme un CPU sans FMA3. Il n'attend pas le verdict du salon : ces écarts existent
//! déjà dans le jeu d'origine, entre PC aux CPU différents comme entre PC et Mac (bibliothèque
//! mathématique propre), sans désynchroniser les parties en pratique ; un joueur sans BGE ou sur Mac
//! ne justifie donc pas de rendre la valeur de l'UCRT. Le drapeau vaut pour tout le processus et il
//! est lu à chaque appel. Il est posé au premier `Civ6Proxy_FixerPol` (ouverture du salon, écran de
//! chargement d'une partie locale), avant toute simulation, hors de DllMain.
//!
//! Non couvert : des joueurs avec des versions différentes de `ucrtbase.dll` (autre piste : nos
//! propres implémentations de ces fonctions).
//!
//! Pas de réglage joueur. Les builds de diagnostic (feature `diag`) lisent `maths_communes=on|off`
//! dans `rollover_proxy.cfg` (`on` par défaut) : `off` rend à l'UCRT sa valeur de départ.

use crate::{log, win};
use std::sync::atomic::{AtomicI32, Ordering};

/// Valeur de l'UCRT au démarrage, lue avant le premier changement : -1 pas encore lue, -2 UCRT
/// indisponible.
static STARTUP: AtomicI32 = AtomicI32::new(-1);

type SetFma3 = unsafe extern "C" fn(i32) -> i32;
type GetFma3 = unsafe extern "C" fn() -> i32;

/// Le réglage `maths_communes` dans le texte des réglages (dernière occurrence ; `on` par défaut).
pub fn enabled(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("maths_communes=")).last().map_or(true, |v| v.trim() != "off")
}

/// La valeur à poser : 0 (sans FMA3) si le module est actif, sinon celle de l'UCRT au démarrage.
pub fn target(on: bool, startup: i32) -> i32 {
    if on {
        0
    } else {
        startup
    }
}

/// Les deux exports de l'UCRT. Hors de DllMain : charger `ucrtbase.dll` ici est sans risque, et
/// c'est l'instance à laquelle GameCore est lié (une par processus).
unsafe fn ucrt() -> Option<(SetFma3, GetFma3)> {
    let name: Vec<u16> = "ucrtbase.dll\0".encode_utf16().collect();
    let mut m = win::GetModuleHandleW(name.as_ptr());
    if m.is_null() {
        m = win::LoadLibraryW(name.as_ptr());
    }
    if m.is_null() {
        return None;
    }
    let set = win::GetProcAddress(m, b"_set_FMA3_enable\0".as_ptr());
    let get = win::GetProcAddress(m, b"_get_FMA3_enable\0".as_ptr());
    if set.is_null() || get.is_null() {
        return None;
    }
    Some((std::mem::transmute::<_, SetFma3>(set), std::mem::transmute::<_, GetFma3>(get)))
}

/// Appelé par `salon` à chaque `Civ6Proxy_FixerPol` (ouverture du salon, verdict, partie locale) :
/// pose la valeur voulue si elle n'y est pas déjà. Indépendant de l'état POL.
pub fn appliquer() {
    let switched = STARTUP.load(Ordering::Relaxed) >= 0;
    // Pas de réglage joueur : `maths_communes=off` n'est lu que par les builds de diagnostic.
    let on = !cfg!(feature = "diag") || enabled(&crate::options::read_config().map(|(t, _)| t).unwrap_or_default());
    // Rien à défaire, rien à faire ; UCRT déjà introuvable.
    if (!switched && !on) || STARTUP.load(Ordering::Relaxed) == -2 {
        return;
    }
    unsafe {
        let Some((set, get)) = ucrt() else {
            if STARTUP.swap(-2, Ordering::Relaxed) != -2 {
                log("math: ucrtbase.dll or _set_FMA3_enable not found, math path left alone");
            }
            return;
        };
        if !switched {
            STARTUP.store(get(), Ordering::Relaxed);
        }
        let startup = STARTUP.load(Ordering::Relaxed);
        let want = target(on, startup);
        let before = get();
        if before != want {
            set(want);
            log(&format!("math: UCRT FMA3 path {before} -> {} (startup value {startup})", get()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting() {
        assert!(enabled(""));
        assert!(enabled("maths_communes=on\n"));
        assert!(!enabled("maths_communes=off\r\n"));
        assert!(enabled("maths_communes=off\nmaths_communes=on\n"), "the last occurrence counts");
    }

    #[test]
    fn targets() {
        assert_eq!(target(true, 1), 0);
        assert_eq!(target(true, 0), 0);
        assert_eq!(target(false, 1), 1, "off: the UCRT startup value comes back");
        assert_eq!(target(false, 0), 0);
    }
}
