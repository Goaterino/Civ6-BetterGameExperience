//! Hôte seulement : un humain sans BGE rejoint une partie en cours dont les correctifs POL sont
//! actifs. Sa machine calcule sans eux : sa partie se désynchroniserait à chaque tour. Les couper pour
//! tous demande de le faire au même point de la simulation sur chaque machine : ce point est un
//! rechargement de tout le monde (`reload_all`).
//!
//! `partie.lua` met le verdict de la partie à 0, et celui de la protection des départs, le diffuse,
//! puis appelle `Civ6Proxy_CouperPol("pol")`. Même chemin pour un humain de cette version à qui
//! manquent des bits des correctifs POL (un Mac qui ne les pose pas tous) : `partie.lua` baisse le
//! verdict des bits et appelle `Civ6Proxy_CouperPol("bits")` ; les correctifs POL restent actifs.
//! L'hôte fait recharger tout le monde au prochain contrôle de fin de tour qu'il traite
//! (`sync_notes`). Chaque machine de cette version relit les verdicts à l'écran de chargement
//! (`chargement.lua`) et coupe ses correctifs POL et sa protection des départs (ou baisse ses bits)
//! avant que la partie soit lue : toutes repartent de la même copie, comme le nouveau venu.
//!
//! Pas pour un joueur d'une autre version de BGE, ni tant qu'un tel joueur est connecté : le
//! rechargement de tout le monde de la 0.15.0 peut oublier la vérification de la partie chargée (la
//! fin de la manche de synchro due à la réception de la copie efface la demande de la garder), et
//! l'hôte l'attendrait jusqu'au départ de ce joueur. Ce chemin n'envoie pas `.bgd_reload`, qui la lui
//! ferait garder. `partie.lua` prévient seulement, comme avant.
//!
//! Le rechargement qui coupe est le premier de tout le monde lancé après la décision, quel que soit
//! son chemin (objets d'un seul côté, volume, ou celui-ci). Tant qu'il ne peut pas partir (hors du
//! tour de synchro, d'autres joueurs encore en chargement, rechargements du tour épuisés), chaque
//! contrôle suivant réessaie. Sans `reload_all` sur l'hôte, rien n'est demandé : `partie.lua` laisse
//! le verdict tel quel et prévient seulement. Une partie chargée oublie la demande.

use crate::log;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

static EN_ATTENTE: AtomicBool = AtomicBool::new(false);
/// La demande en attente ne fait que baisser les bits des correctifs POL.
static BITS_SEULS: AtomicBool = AtomicBool::new(false);
/// Dernier (tour, état) journalisé pour un rechargement impossible : une ligne par tour et par état.
static DIT: AtomicI64 = AtomicI64::new(-1);

/// L'hôte peut-il couper les correctifs POL par un rechargement de tout le monde ?
fn possible(cfg: &str) -> bool {
    crate::reload_all::host_ready(cfg) && crate::salon::pol_actifs()
}

/// Début des lignes du journal pour la demande en attente.
fn sujet() -> &'static str {
    if BITS_SEULS.load(Ordering::Relaxed) {
        "POL bits lowered"
    } else {
        "POL off"
    }
}

/// Note une demande possible (`bits` : ne baisser que les bits des correctifs POL) ; rend la ligne à
/// journaliser. Une coupure demandée pendant une baisse en attente la remplace.
fn demander(bits: bool) -> Option<&'static str> {
    if !EN_ATTENTE.swap(true, Ordering::Relaxed) {
        BITS_SEULS.store(bits, Ordering::Relaxed);
        DIT.store(-1, Ordering::Relaxed);
        Some(if bits {
            "POL bits lowered: the host reloads everyone at the next turn-end check; every machine takes the lowered bits at that load"
        } else {
            "POL off: the host reloads everyone at the next turn-end check; every machine turns its POL fixes off at that load"
        })
    } else if !bits && BITS_SEULS.swap(false, Ordering::Relaxed) {
        Some("POL off: the pending reload of everyone now turns the POL fixes off on every machine")
    } else {
        None
    }
}

/// `Civ6Proxy_CouperPol(quoi)` → 1 si l'hôte fera recharger tout le monde pour couper les correctifs
/// POL (`"pol"`, ou sans argument) ou baisser leurs bits (`"bits"`), 0 s'il ne le peut pas
/// (`reload_all` coupé ou non posé, correctifs déjà coupés).
pub(crate) unsafe extern "C-unwind" fn lua_couper(l: *mut c_void) -> i32 {
    let Some(h) = crate::options::hks() else { return 0 };
    let mut len = 0usize;
    let p = (h.to_lstring)(l, 1, &mut len);
    let bits = !p.is_null() && std::slice::from_raw_parts(p as *const u8, len) == b"bits";
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    let oui = possible(&cfg);
    if oui {
        if let Some(ligne) = demander(bits) {
            log(ligne);
        }
    }
    (h.push_integer)(l, oui as i32);
    1
}

/// Ce que l'hôte fait d'une demande en attente, selon l'état de `reload_all` pour ce contrôle.
#[derive(Debug, PartialEq, Eq)]
pub enum Suite {
    /// Lancer le rechargement de tout le monde.
    Recharger,
    /// Correctifs déjà coupés sur l'hôte : plus rien à couper.
    Oublier,
    /// Pas maintenant : un prochain contrôle réessaie.
    Attendre,
}

pub fn suite(etat: i32) -> Suite {
    match etat {
        crate::reload_all::CAN_START => Suite::Recharger,
        crate::reload_all::MIXED_VERSIONS => Suite::Oublier,
        _ => Suite::Attendre,
    }
}

/// Fin d'un contrôle de fin de tour traité par l'hôte (`sync_notes`), pour `joueur`.
pub fn apres_controle(joueur: i32) {
    if !EN_ATTENTE.load(Ordering::Relaxed) {
        return;
    }
    let tour = crate::resynchro_volume::tour();
    if tour < 0 {
        return;
    }
    let etat = unsafe { crate::reload_all::state_for(tour, joueur) };
    match suite(etat) {
        Suite::Recharger => {
            // `reload_all::start` appelle `rechargement_lance`, qui retire la demande.
            let r = unsafe { crate::reload_all::start_for(tour, joueur) };
            if r != crate::reload_all::CAN_START {
                log(&format!("{}: turn {tour}: the reload of everyone did not start (state {r}), the next check tries again", sujet()));
            }
        }
        Suite::Oublier => {
            log(&format!("{}: the POL fixes are already off on the host, no reload needed", sujet()));
            EN_ATTENTE.store(false, Ordering::Relaxed);
        }
        Suite::Attendre => {
            let cle = (i64::from(tour) << 8) | i64::from(etat & 0xff);
            if DIT.swap(cle, Ordering::Relaxed) != cle {
                log(&format!("{}: turn {tour}: no reload of everyone now (state {etat}), the next check tries again", sujet()));
            }
        }
    }
}

/// Un rechargement de tout le monde vient de partir (`reload_all::start`) : le verdict coupé est déjà
/// posé, chaque machine le lit à ce chargement.
pub fn rechargement_lance() {
    if EN_ATTENTE.swap(false, Ordering::Relaxed) {
        log(if BITS_SEULS.load(Ordering::Relaxed) {
            "POL bits lowered: this reload of everyone lowers the POL bits on every machine"
        } else {
            "POL off: this reload of everyone turns the POL fixes off on every machine"
        });
    }
}

/// Une partie se charge (l'interface de la partie est chargée).
pub fn nouvelle_partie() {
    EN_ATTENTE.store(false, Ordering::Relaxed);
    BITS_SEULS.store(false, Ordering::Relaxed);
    DIT.store(-1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reload_all::*;
    use std::sync::Mutex;

    /// Les tests qui changent la demande en attente passent l'un après l'autre.
    static DEMANDE: Mutex<()> = Mutex::new(());

    #[test]
    fn only_a_reload_that_can_start_is_started() {
        assert_eq!(suite(CAN_START), Suite::Recharger);
        for etat in [NOT_POSSIBLE, RUNNING, GAVE_UP, OTHERS_RELOADING] {
            assert_eq!(suite(etat), Suite::Attendre, "state {etat}");
        }
        assert_eq!(suite(MIXED_VERSIONS), Suite::Oublier);
    }

    #[test]
    fn a_started_reload_ends_the_request() {
        let _g = DEMANDE.lock().unwrap_or_else(|e| e.into_inner());
        EN_ATTENTE.store(true, Ordering::Relaxed);
        rechargement_lance();
        assert!(!EN_ATTENTE.load(Ordering::Relaxed));
        EN_ATTENTE.store(true, Ordering::Relaxed);
        nouvelle_partie();
        assert!(!EN_ATTENTE.load(Ordering::Relaxed));
    }

    #[test]
    fn une_coupure_remplace_une_baisse_des_bits() {
        let _g = DEMANDE.lock().unwrap_or_else(|e| e.into_inner());
        nouvelle_partie();
        assert!(demander(true).unwrap().starts_with("POL bits lowered"));
        assert_eq!(sujet(), "POL bits lowered");
        assert_eq!(demander(true), None, "une seule ligne par demande");
        assert!(demander(false).unwrap().starts_with("POL off"));
        assert_eq!(sujet(), "POL off");
        assert_eq!(demander(true), None, "une baisse ne remplace pas une coupure");
        assert_eq!(sujet(), "POL off");
        rechargement_lance();
        assert!(!EN_ATTENTE.load(Ordering::Relaxed));
        nouvelle_partie();
        assert_eq!(demander(false).map(|l| l.starts_with("POL off")), Some(true));
        nouvelle_partie();
    }
}
