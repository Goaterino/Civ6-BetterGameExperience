//! La règle de l'attente des écouteurs, commune à Windows (attente_ecouteurs.rs, voir son en-tête) et
//! à macOS (macos_attente_ecouteurs.rs) : les comptes des événements suivis, rangés dans la file par
//! le fil de la partie et distribués par celui de l'application, la réponse à GameCore avant chaque
//! message, et le bilan des retenues que chaque portage journalise.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Le nombre d'événements suivis (`EVENEMENTS`, attente_ecouteurs.rs).
pub const N: usize = 3;
/// Au-delà sans distribution, l'application ne vide plus la file : la partie repart.
pub const DELAI_MS: u64 = 2000;
/// Un bilan des retenues toutes les `BILAN_TOUS` retenues (et à la première).
const BILAN_TOUS: u64 = 200;

/// Les comptes des événements : rangés dans la file par le fil de la partie, distribués par celui
/// de l'application.
struct Comptes {
    ranges: [u64; N],
    distribues: [u64; N],
    /// Pas de retenue : aucune distribution vue, ou délai dépassé depuis la dernière.
    pause: bool,
    /// Début de la retenue en cours, et dernière distribution pendant celle-ci.
    debut: Option<Instant>,
    progres: Option<Instant>,
}

impl Comptes {
    /// Au lancement et au début de chaque chargement : rien de rangé, aucune distribution vue.
    const NEUFS: Comptes = Comptes { ranges: [0; N], distribues: [0; N], pause: true, debut: None, progres: None };
}

/// La réponse à GameCore avant un message.
#[derive(Debug, PartialEq)]
pub enum Issue {
    /// Rien n'attend.
    Libre,
    /// Des événements attendent leurs écouteurs : le message attend.
    Retenue,
    /// Les derniers événements sont distribués : fin d'une retenue de cette durée.
    Fin(Duration),
    /// Délai dépassé : les messages repartent, plus de retenue jusqu'à la prochaine distribution.
    Delai,
}

pub struct Attente {
    comptes: Mutex<Comptes>,
    delai: Duration,
}

impl Attente {
    pub const fn new(delai: Duration) -> Self {
        Attente { comptes: Mutex::new(Comptes::NEUFS), delai }
    }

    fn comptes(&self) -> std::sync::MutexGuard<'_, Comptes> {
        self.comptes.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Début d'un chargement : ce qu'une partie précédente a laissé en file n'est plus attendu,
    /// et rien n'est retenu avant la première distribution de celle-ci.
    pub fn remettre(&self) {
        *self.comptes() = Comptes::NEUFS;
    }

    /// Fil de la partie : l'événement `e` est rangé.
    pub fn range(&self, e: usize) {
        self.comptes().ranges[e] += 1;
    }

    /// Fil de l'application : l'événement `e` est distribué (ses écouteurs ont tourné).
    pub fn distribue(&self, e: usize, maintenant: Instant) {
        let mut c = self.comptes();
        // Un appel direct du relais ne vient pas de la file : le compte ne dépasse pas ce qui a été rangé.
        if c.distribues[e] < c.ranges[e] {
            c.distribues[e] += 1;
        }
        c.pause = false;
        if c.debut.is_some() {
            c.progres = Some(maintenant);
        }
    }

    /// GameCore, avant chaque message : faut-il le retenir ? `actif` : correctifs POL en partie réseau.
    pub fn retenir(&self, actif: bool, maintenant: Instant) -> Issue {
        let mut c = self.comptes();
        if !actif {
            // Rien de ce qui a été rangé jusqu'ici ne sera attendu.
            c.distribues = c.ranges;
        }
        let attend = !c.pause && (0..N).any(|e| c.ranges[e] > c.distribues[e]);
        if !attend {
            c.progres = None;
            return c.debut.take().map_or(Issue::Libre, |d| Issue::Fin(maintenant.saturating_duration_since(d)));
        }
        let debut = *c.debut.get_or_insert(maintenant);
        let progres = *c.progres.get_or_insert(debut);
        if maintenant.saturating_duration_since(progres) >= self.delai {
            c.distribues = c.ranges;
            c.pause = true;
            c.debut = None;
            c.progres = None;
            return Issue::Delai;
        }
        Issue::Retenue
    }
}

/// Bilan des retenues, journalisé de temps en temps.
pub struct Bilan {
    retenues: u64,
    total: Duration,
    max: Duration,
    delais: u64,
}

/// Ce qu'une issue donne à journaliser.
#[derive(Debug, PartialEq)]
pub enum Note {
    /// Le bilan : retenues finies, leur durée moyenne et la plus longue (ms), délais dépassés.
    Bilan { retenues: u64, moyenne_ms: f64, max_ms: f64, delais: u64 },
    /// Un délai dépassé.
    Delai,
}

impl Bilan {
    pub const NEUF: Bilan = Bilan { retenues: 0, total: Duration::ZERO, max: Duration::ZERO, delais: 0 };

    /// Compte l'issue ; rend le bilan à la première retenue finie puis toutes les `BILAN_TOUS`, et
    /// chaque délai dépassé.
    pub fn noter(&mut self, issue: &Issue) -> Option<Note> {
        match issue {
            Issue::Libre | Issue::Retenue => None,
            Issue::Fin(d) => {
                self.retenues += 1;
                self.total += *d;
                self.max = self.max.max(*d);
                (self.retenues == 1 || self.retenues % BILAN_TOUS == 0).then(|| Note::Bilan {
                    retenues: self.retenues,
                    moyenne_ms: self.total.as_secs_f64() * 1000.0 / self.retenues as f64,
                    max_ms: self.max.as_secs_f64() * 1000.0,
                    delais: self.delais,
                })
            }
            Issue::Delai => {
                self.delais += 1;
                Some(Note::Delai)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rien n'est retenu avant la première distribution ; ensuite, les messages attendent qu'un
    /// événement rangé soit distribué.
    #[test]
    fn messages_wait_for_the_listeners() {
        let a = Attente::new(Duration::from_secs(2));
        let t0 = Instant::now();
        a.range(0);
        assert_eq!(a.retenir(true, t0), Issue::Libre, "aucune distribution vue");
        a.distribue(0, t0);
        a.range(1);
        assert_eq!(a.retenir(true, t0), Issue::Retenue);
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(30)), Issue::Retenue);
        a.distribue(1, t0 + Duration::from_millis(40));
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(50)), Issue::Fin(Duration::from_millis(50)));
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(60)), Issue::Libre);
    }

    /// Correctifs inactifs : rien n'est retenu, et ce qui a été rangé entre-temps n'est pas attendu
    /// ensuite.
    #[test]
    fn nothing_held_while_inactive() {
        let a = Attente::new(Duration::from_secs(2));
        let t0 = Instant::now();
        a.distribue(2, t0);
        a.range(2);
        assert_eq!(a.retenir(false, t0), Issue::Libre);
        assert_eq!(a.retenir(true, t0), Issue::Libre);
    }

    /// Délai sans distribution : ce qui reste en file n'est plus attendu, et plus rien jusqu'à la
    /// prochaine distribution. Une distribution pendant la retenue repousse le délai.
    #[test]
    fn timeout_catches_up_and_pauses() {
        let a = Attente::new(Duration::from_millis(100));
        let t0 = Instant::now();
        a.distribue(2, t0);
        a.range(2);
        a.range(2);
        assert_eq!(a.retenir(true, t0), Issue::Retenue);
        a.distribue(2, t0 + Duration::from_millis(80));
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(150)), Issue::Retenue, "progrès à 80 ms");
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(180)), Issue::Delai);
        a.range(2);
        assert_eq!(a.retenir(true, t0 + Duration::from_millis(190)), Issue::Libre, "en pause");
        a.distribue(2, t0 + Duration::from_millis(200));
        let c = a.comptes();
        assert_eq!(c.distribues, c.ranges);
        assert!(!c.pause);
    }

    /// Un appel direct du relais (hors file) ne compte pas d'avance pour un événement à venir.
    #[test]
    fn direct_calls_do_not_run_ahead() {
        let a = Attente::new(Duration::from_secs(2));
        let t0 = Instant::now();
        a.distribue(0, t0);
        a.distribue(0, t0);
        a.range(0);
        assert_eq!(a.retenir(true, t0), Issue::Retenue, "l'appel direct d'avant n'a pas compté");
    }

    /// Une partie quittée avec des événements en file, puis un nouveau chargement : la partie
    /// suivante ne les attend pas, et rien n'est retenu avant sa première distribution.
    #[test]
    fn each_load_starts_afresh() {
        let a = Attente::new(Duration::from_secs(2));
        let t0 = Instant::now();
        a.distribue(1, t0);
        a.range(1);
        a.range(2);
        assert_eq!(a.retenir(true, t0), Issue::Retenue);
        a.remettre();
        assert_eq!(a.retenir(true, t0), Issue::Libre, "rien de la partie quittée");
        a.range(0);
        assert_eq!(a.retenir(true, t0), Issue::Libre, "aucune distribution vue dans cette partie");
        a.distribue(0, t0);
        a.range(0);
        assert_eq!(a.retenir(true, t0), Issue::Retenue);
    }

    /// Le bilan à la première retenue finie, puis toutes les `BILAN_TOUS` ; chaque délai à part.
    #[test]
    fn summary_now_and_then() {
        let mut b = Bilan::NEUF;
        assert_eq!(b.noter(&Issue::Libre), None);
        assert_eq!(b.noter(&Issue::Retenue), None);
        assert_eq!(b.noter(&Issue::Delai), Some(Note::Delai));
        assert_eq!(b.noter(&Issue::Fin(Duration::from_millis(20))), Some(Note::Bilan { retenues: 1, moyenne_ms: 20.0, max_ms: 20.0, delais: 1 }));
        for _ in 2..BILAN_TOUS {
            assert_eq!(b.noter(&Issue::Fin(Duration::from_millis(10))), None);
        }
        let Some(Note::Bilan { retenues, moyenne_ms, max_ms, delais }) = b.noter(&Issue::Fin(Duration::from_millis(40))) else {
            panic!("pas de bilan à {BILAN_TOUS}")
        };
        assert_eq!((retenues, max_ms, delais), (BILAN_TOUS, 40.0, 1));
        assert!((moyenne_ms - (20.0 + 10.0 * (BILAN_TOUS - 2) as f64 + 40.0) / BILAN_TOUS as f64).abs() < 1e-9);
    }
}
