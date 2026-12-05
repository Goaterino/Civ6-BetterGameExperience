//! Les règles de `creation_sur_place.rs` qui ne dépendent pas du jeu : les types pris en charge, les
//! clés, l'ordre des retraits et des créations, les compteurs de numéros et le suivi des contrôles
//! ([`Historique`]).

use std::collections::{HashMap, HashSet, VecDeque};

/// Au-delà, le rechargement complet est plus sûr. Les modificateurs comptent à part.
pub(super) const MAX_OBJETS: usize = 64;
/// Modificateurs d'un seul côté ou à refaire en un instantané, au plus : une ville prise en a souvent
/// des dizaines.
pub(super) const MAX_REMPLACES: usize = 256;
/// Réparations de suite d'un même objet avant de laisser le rechargement se faire.
pub(super) const MAX_SUITE: u32 = 3;
/// Contrôles récents qui ont demandé une réparation sur place, au plus, sur les `FENETRE` derniers (un
/// par tour, propres compris) : au-delà, la partie du client ne revient pas à celle de l'hôte (d'autres
/// objets d'un seul côté à chaque fois, que `MAX_SUITE` ne voit pas) et le rechargement complet se fait.
/// Des désynchronisations séparées, même tous les deux tours, restent en deçà.
pub(super) const MAX_RECENTS: usize = 7;
pub(super) const FENETRE: usize = 10;
/// Contrôles de suite qui diffèrent encore après une réparation sur place, au plus : au dernier, le
/// rechargement complet se fait. Les parties qui reviennent à celle de l'hôte le font en trois au plus.
pub(super) const MAX_APRES: u32 = 5;
/// Archives notées comme différant déjà avant une réparation sur place, au plus.
const MAX_DEJA: usize = 4096;

/// Types pris en charge, dans l'ordre des créations.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Genre {
    Unite,
    Formation,
    Ville,
    IaVille,
    Loyaute,
    Quartier,
    Route,
    Contrat,
    Operation,
    Arbre,
    Modificateur,
}

pub(super) const GENRES: [Genre; 11] = [
    Genre::Unite,
    Genre::Formation,
    Genre::Ville,
    Genre::IaVille,
    Genre::Loyaute,
    Genre::Quartier,
    Genre::Route,
    Genre::Contrat,
    Genre::Operation,
    Genre::Arbre,
    Genre::Modificateur,
];

impl Genre {
    /// Nom du type d'archive, celui de l'en-tête des données de création.
    pub(super) fn nom(self) -> &'static str {
        match self {
            Genre::Unite => "Unit",
            Genre::Formation => "Formation",
            Genre::Ville => "City",
            Genre::IaVille => "AI::CityBuild",
            Genre::Loyaute => "City::CulturalIdentity",
            Genre::Quartier => "District::Instance",
            Genre::Route => "Trade::Edge",
            Genre::Contrat => "Control::Contract",
            Genre::Operation => "AI::Operation",
            Genre::Arbre => "BehaviorTree",
            Genre::Modificateur => "DynamicModifier",
        }
    }

    /// Son nom dans la fabrique ; la loyauté n'y est pas (voir `loyaute`).
    pub(super) fn nom_fabrique(self) -> Option<&'static str> {
        match self {
            Genre::Ville => Some("City::Instance"),
            Genre::Loyaute => None,
            g => Some(g.nom()),
        }
    }

    /// Une archive de ce type, d'après son nom.
    pub fn est(self, nom: &str) -> bool {
        self.nom() == nom
    }

    pub(super) fn de(nom: &str) -> Option<Genre> {
        GENRES.into_iter().find(|g| g.nom() == nom)
    }

    /// Rang parmi les retraits.
    /// Une ville emporte ses quartiers, son `AI::CityBuild` et sa loyauté : la retirer avant eux le fait
    /// comme le jeu.
    fn rang_retrait(self) -> u32 {
        match self {
            Genre::Arbre => 0,
            Genre::Operation => 1,
            Genre::Contrat => 2,
            Genre::Unite => 3,
            Genre::Formation => 4,
            Genre::Ville => 5,
            Genre::IaVille => 6,
            Genre::Loyaute => 7,
            Genre::Quartier => 8,
            Genre::Route => 9,
            Genre::Modificateur => 10,
        }
    }
}

// ------------------------------------------------------------------ clés et données

/// Clé d'archive : joueur (16 bits), type (16 bits), numéro de l'objet (32 bits).
pub(super) fn joueur(cle: u64) -> i32 {
    cle as u16 as i16 as i32
}

pub(super) fn numero(cle: u64) -> u32 {
    (cle >> 32) as u32
}

/// Numéro d'un contrat dans sa clé, suivi de son sous-type.
pub(super) fn numero_contrat(cle: u64) -> u32 {
    numero(cle) & 0xffff
}

/// Nom du type dans l'en-tête de données de création : clé, priorité (un octet), longueur (u32), nom.
pub(super) fn type_des_donnees(d: &[u8], cle: u64) -> Option<&str> {
    if u64::from_le_bytes(d.get(..8)?.try_into().ok()?) != cle {
        return None;
    }
    let n = u32::from_le_bytes(d.get(9..13)?.try_into().ok()?) as usize;
    if n > 128 {
        return None;
    }
    std::str::from_utf8(d.get(13..13 + n)?).ok().map(|s| s.trim_end_matches('\0'))
}

/// Compteur des modificateurs, qui donne le prochain numéro : créer l'un d'eux le pousse au-delà.
pub(super) fn compteur_apres_creation(compteur: u32, id: u32) -> u32 {
    compteur.max(id.saturating_add(1))
}

/// Retirer les derniers créés défait leurs numéros.
pub(super) fn compteur_apres_retraits(mut compteur: u32, retires: &[u32]) -> u32 {
    while compteur > 0 && retires.contains(&(compteur - 1)) {
        compteur -= 1;
    }
    compteur
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Objet {
    pub(super) genre: Genre,
    pub(super) cle: u64,
    pub(super) donnees: usize,
    pub(super) taille: u32,
}

impl Objet {
    pub(super) fn nom(&self) -> String {
        format!("{} {}-{:x}", self.genre.nom(), joueur(self.cle), numero(self.cle))
    }
}

// ------------------------------------------------------------------ plan

/// Ordre des retraits : par type, derniers numéros d'abord.
pub(super) fn trier_retraits(v: &mut [Objet]) {
    v.sort_by_key(|x| (x.genre.rang_retrait(), std::cmp::Reverse(numero(x.cle)), x.cle));
}

/// Ordre des créations : par type, dans l'ordre des numéros.
pub(super) fn trier_creations(v: &mut [Objet]) {
    v.sort_by_key(|x| (x.genre, numero(x.cle), x.cle));
}

/// Réparations de suite par clé, et les derniers contrôles.
#[derive(Default)]
pub(super) struct Historique {
    pub(super) suites: HashMap<u64, u32>,
    /// Du plus ancien au plus récent, `FENETRE` au plus : vrai si le contrôle a demandé une réparation
    /// sur place.
    recents: VecDeque<bool>,
    /// Depuis une réparation sur place : contrôles de suite qui diffèrent encore.
    pub(super) apres: Option<u32>,
    /// Archives réparées par deltas à un contrôle sans réparation sur place ni attente, depuis le
    /// chargement : ce qui différait déjà avant la réparation n'en dit rien.
    pub(super) deja: HashSet<u64>,
}

/// Ce que [`Historique::suivre`] conclut d'un contrôle.
#[derive(Debug, PartialEq)]
pub(super) enum Apres {
    Rien,
    /// Le contrôle est propre, tant de contrôles après la réparation.
    Revenu(u32),
    /// `MAX_APRES` contrôles de suite diffèrent encore : le rechargement complet.
    Recharger,
}

impl Historique {
    /// Compte les clés de cet instantané (les autres repartent de zéro) et rend la première vue plus de
    /// `MAX_SUITE` fois de suite.
    pub(super) fn compter(&mut self, cles: &[u64]) -> Option<u64> {
        let avant = std::mem::take(&mut self.suites);
        self.suites = cles.iter().map(|&c| (c, avant.get(&c).copied().unwrap_or(0) + 1)).collect();
        cles.iter().copied().find(|c| self.suites[c] > MAX_SUITE)
    }

    /// Note ce contrôle ; vrai s'il demande une réparation sur place et qu'avec lui plus de `MAX_RECENTS`
    /// des `FENETRE` derniers en ont demandé une.
    pub(super) fn noter(&mut self, reparation: bool) -> bool {
        if self.recents.len() == FENETRE {
            self.recents.pop_front();
        }
        self.recents.push_back(reparation);
        reparation && self.recents.iter().filter(|&&r| r).count() > MAX_RECENTS
    }

    /// Suit un contrôle : `deltas`, les clés des archives qu'il répare par deltas ; `objets`, s'il a des
    /// objets d'un seul côté ou des modificateurs à refaire ; `repare`, s'il a fait une réparation sur
    /// place. Rend aussi le nombre d'archives qui différaient déjà, laissées de côté.
    pub(super) fn examiner(&mut self, deltas: &[u64], objets: bool, repare: bool) -> (Apres, usize) {
        let deja = deltas.iter().filter(|c| self.deja.contains(c)).count();
        let differe = objets || deja < deltas.len();
        if self.apres.is_none() && !objets && !repare {
            for &c in deltas {
                if self.deja.len() >= MAX_DEJA {
                    break;
                }
                self.deja.insert(c);
            }
        }
        (self.suivre(differe, repare), deja)
    }

    /// Suit les contrôles après une réparation sur place (`repare` : ce contrôle en a fait une).
    fn suivre(&mut self, differe: bool, repare: bool) -> Apres {
        let r = match self.apres {
            Some(n) if !differe => {
                self.apres = None;
                Apres::Revenu(n + 1)
            }
            Some(n) if n + 1 >= MAX_APRES => {
                self.apres = None;
                return Apres::Recharger;
            }
            Some(n) => {
                self.apres = Some(n + 1);
                Apres::Rien
            }
            None => Apres::Rien,
        };
        if repare && self.apres.is_none() {
            self.apres = Some(0);
        }
        r
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn cle(joueur: u16, genre: u16, numero: u32) -> u64 {
        joueur as u64 | (genre as u64) << 16 | (numero as u64) << 32
    }

    fn objet_de(genre: Genre, joueur: u16, numero: u32) -> Objet {
        Objet { genre, cle: cle(joueur, 0x3f, numero), donnees: 0, taille: 0 }
    }

    #[test]
    fn keys() {
        let c = cle(62, 0x3f, 0x0012_0003);
        assert_eq!((joueur(c), numero(c), numero_contrat(c)), (62, 0x0012_0003, 3));
        assert_eq!(joueur(cle(0xffff, 1, 0)), -1);
    }

    /// Clé, priorité, longueur, nom ; une autre clé ou des octets trop courts : rien.
    #[test]
    fn creation_data_type() {
        let mut d = 0x1234u64.to_le_bytes().to_vec();
        d.push(5);
        d.extend_from_slice(&12u32.to_le_bytes());
        d.extend_from_slice(b"BehaviorTree\x01\x02");
        assert_eq!(type_des_donnees(&d, 0x1234), Some("BehaviorTree"));
        assert_eq!(type_des_donnees(&d, 0x1235), None);
        assert_eq!(type_des_donnees(&d[..20], 0x1234), None);
        assert_eq!(Genre::de("BehaviorTree"), Some(Genre::Arbre));
        assert_eq!(Genre::de("City"), Some(Genre::Ville));
        assert_eq!(Genre::de("City::CulturalIdentity"), Some(Genre::Loyaute));
        assert_eq!(Genre::de("City::Instance"), None);
        assert_eq!(Genre::de("Player"), None);
        // La fabrique appelle une ville autrement, et n'a pas la loyauté.
        assert_eq!(Genre::Ville.nom_fabrique(), Some("City::Instance"));
        assert_eq!(Genre::IaVille.nom_fabrique(), Some("AI::CityBuild"));
        assert_eq!(Genre::Loyaute.nom_fabrique(), None);
    }

    #[test]
    fn order() {
        let (u, f, c, o, a) = (Genre::Unite, Genre::Formation, Genre::Contrat, Genre::Operation, Genre::Arbre);
        let (q, t, m) = (Genre::Quartier, Genre::Route, Genre::Modificateur);
        let (v, i, l) = (Genre::Ville, Genre::IaVille, Genre::Loyaute);
        let x = [
            objet_de(m, 0xffff, 40),
            objet_de(a, 1, 0x2_0000),
            objet_de(l, 1, 0x1_0000),
            objet_de(u, 1, 0x9_0000),
            objet_de(c, 1, 7),
            objet_de(q, 1, 0x1_0000),
            objet_de(i, 1, 0x1_0000),
            objet_de(a, 1, 0x1_0003),
            objet_de(m, 0xffff, 39),
            objet_de(v, 1, 0x1_0000),
            objet_de(f, 1, 1),
            objet_de(t, 0xffff, 5),
            objet_de(o, 1, 2),
        ];
        let genres = |x: &[Objet]| x.iter().map(|x| (x.genre, numero(x.cle))).collect::<Vec<_>>();
        let mut r = x;
        trier_retraits(&mut r);
        assert_eq!(
            genres(&r),
            [
                (a, 0x2_0000),
                (a, 0x1_0003),
                (o, 2),
                (c, 7),
                (u, 0x9_0000),
                (f, 1),
                (v, 0x1_0000),
                (i, 0x1_0000),
                (l, 0x1_0000),
                (q, 0x1_0000),
                (t, 5),
                (m, 40),
                (m, 39)
            ]
        );
        let mut k = x;
        trier_creations(&mut k);
        assert_eq!(
            genres(&k),
            [
                (u, 0x9_0000),
                (f, 1),
                (v, 0x1_0000),
                (i, 0x1_0000),
                (l, 0x1_0000),
                (q, 0x1_0000),
                (t, 5),
                (c, 7),
                (o, 2),
                (a, 0x1_0003),
                (a, 0x2_0000),
                (m, 39),
                (m, 40)
            ]
        );
    }

    /// Le compteur suit les créations et défait les derniers numéros retirés, pas ceux d'avant un numéro
    /// resté en place.
    #[test]
    fn modifier_counter() {
        assert_eq!(compteur_apres_creation(40, 38), 40);
        assert_eq!(compteur_apres_creation(40, 40), 41);
        assert_eq!(compteur_apres_creation(40, 44), 45);
        assert_eq!(compteur_apres_creation(40, u32::MAX), u32::MAX);
        assert_eq!(compteur_apres_retraits(40, &[38, 39]), 38);
        assert_eq!(compteur_apres_retraits(40, &[37, 39]), 39);
        assert_eq!(compteur_apres_retraits(40, &[38]), 40);
        assert_eq!(compteur_apres_retraits(2, &[0, 1]), 0);
    }

    /// `MAX_SUITE` réparations de suite sont permises ; un instantané sans l'objet remet à zéro.
    #[test]
    fn repairs_in_a_row() {
        let mut h = Historique::default();
        for _ in 0..MAX_SUITE {
            assert_eq!(h.compter(&[1, 2]), None);
        }
        assert_eq!(h.compter(&[2]), Some(2));
        assert_eq!(h.compter(&[1]), None);
        assert_eq!(h.compter(&[]), None);
        assert_eq!(h.compter(&[2]), None);
    }

    /// Des réparations qui reviennent sans jamais toucher deux fois le même objet : au-delà de
    /// `MAX_RECENTS` sur les `FENETRE` derniers contrôles, le rechargement se fait. Un contrôle propre ne
    /// le demande jamais, et les anciens sortent de la fenêtre.
    #[test]
    fn recurring_repairs() {
        let mut h = Historique::default();
        // Une réparation tous les deux tours ne passe jamais la limite.
        assert!((0..3 * FENETRE).all(|k| !h.noter(k % 2 == 0)));
        // Trois sur quatre : la huitième, au dixième contrôle, la passe ; un contrôle propre ne demande rien.
        let mut h = Historique::default();
        let vus: Vec<bool> = (0..2 * FENETRE).map(|k| h.noter(k % 4 != 3)).collect();
        assert_eq!(vus.iter().position(|&t| t), Some(9), "{vus:?}");
        assert!(!vus[11]);
        let mut h = Historique::default();
        for _ in 0..MAX_RECENTS {
            assert!(!h.noter(true));
        }
        assert!(h.noter(true));
        // Assez de contrôles propres pour que les réparations sortent de la fenêtre.
        for _ in 0..FENETRE - MAX_RECENTS {
            assert!(!h.noter(false));
        }
        assert!(!h.noter(true));
        assert_eq!(h.recents.len(), FENETRE);
    }

    /// Après une réparation sur place, `MAX_APRES` contrôles de suite qui diffèrent demandent le
    /// rechargement ; un contrôle propre met fin à l'attente, et une réparation pendant l'attente ne la
    /// relance pas.
    #[test]
    fn checks_after_a_repair() {
        let mut h = Historique::default();
        assert_eq!(h.suivre(true, false), Apres::Rien, "deltas without a repair in place");
        assert_eq!(h.apres, None);
        assert_eq!(h.suivre(true, true), Apres::Rien);
        // Trois contrôles qui diffèrent, puis un propre.
        for _ in 0..3 {
            assert_eq!(h.suivre(true, false), Apres::Rien);
        }
        assert_eq!(h.suivre(false, false), Apres::Revenu(4));
        assert_eq!(h.suivre(true, false), Apres::Rien);
        assert_eq!(h.apres, None);
        // Une boucle qui ne finit pas : rechargement au cinquième contrôle après la réparation, même avec
        // une autre réparation entre-temps.
        assert_eq!(h.suivre(true, true), Apres::Rien);
        let vus: Vec<Apres> = (1..=MAX_APRES).map(|k| h.suivre(true, k == 2)).collect();
        assert_eq!(vus.iter().position(|a| *a == Apres::Recharger), Some(MAX_APRES as usize - 1), "{vus:?}");
        assert_eq!(h.apres, None);
        // Une réparation propre (rien d'autre à appliquer) ne laisse rien à attendre au contrôle suivant.
        assert_eq!(h.suivre(true, true), Apres::Rien);
        assert_eq!(h.suivre(false, false), Apres::Revenu(1));
    }

    /// Les archives qui différaient déjà, hors de toute attente, ne retiennent pas l'attente ; une archive
    /// qui ne différait pas avant la réparation, si.
    #[test]
    fn archives_that_already_differed() {
        let (a, b, c) = (0x39_0002u64, 0x34_0002u64, 0x2f_0002u64);
        let mut h = Historique::default();
        // Une boucle de l'IA religieuse avant toute réparation : apprise.
        assert_eq!(h.examiner(&[a], false, false), (Apres::Rien, 0));
        assert_eq!(h.examiner(&[], false, false), (Apres::Rien, 0));
        // La réparation sur place, avec un delta qu'elle entraîne : pas appris.
        assert_eq!(h.examiner(&[a, c], true, true), (Apres::Rien, 1));
        assert!(!h.deja.contains(&c));
        // La boucle religieuse seule ne retient pas l'attente.
        assert_eq!(h.examiner(&[a], false, false), (Apres::Revenu(1), 1));
        // Après l'attente, une autre boucle est apprise ; puis une nouvelle réparation et une archive qui
        // ne différait pas avant : rechargement au cinquième contrôle.
        assert_eq!(h.examiner(&[b], false, false), (Apres::Rien, 0));
        assert!(h.deja.contains(&b));
        assert_eq!(h.examiner(&[], true, true), (Apres::Rien, 0));
        let vus: Vec<Apres> = (0..MAX_APRES).map(|_| h.examiner(&[a, b, c], false, false).0).collect();
        assert_eq!(vus.last(), Some(&Apres::Recharger), "{vus:?}");
        assert!(!h.deja.contains(&c), "not learnt while waiting");
        // Des objets d'un seul côté retiennent l'attente, même sans delta.
        let mut h = Historique::default();
        assert_eq!(h.examiner(&[], true, true).0, Apres::Rien);
        assert_eq!(h.examiner(&[], true, false).0, Apres::Rien);
        assert_eq!(h.apres, Some(1));
        // Pas plus de `MAX_DEJA` archives notées.
        let mut h = Historique::default();
        let beaucoup: Vec<u64> = (0..MAX_DEJA as u64 + 10).collect();
        h.examiner(&beaucoup, false, false);
        assert_eq!(h.deja.len(), MAX_DEJA);
    }

}
