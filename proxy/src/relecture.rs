//! Une variable relue sur place redevient ce que l'hôte a écrit (`relecture_fidele=on`, par défaut ;
//! adresses du GameCore_XP2 1.0.12.72, les mêmes en 1.0.12.58, traduites pour la 1.0.12.74 par `patch`).
//!
//! Le client relit une variable d'AutoArchive dans l'objet qu'il a déjà : lecture complète
//! (vtable `+0x08`) quand l'hôte renvoie l'archive en données de création (`reparation_synchro`,
//! « already exists on client »), et application d'un delta (vtable `+0x10`, qui saute à la même
//! lecture complète). Ces lectures sont écrites pour un objet neuf. Sur un objet en service, quatre
//! d'entre elles ne rendent pas ce que l'hôte a écrit : le delta qui devait réparer la variable la
//! laisse différente, ou la casse, et l'IA du client agit ensuite autrement que celle de l'hôte.
//! Mesuré en renvoyant chaque archive en données de création, sans divergence, puis en comparant
//! octet par octet l'écriture de l'hôte et celle du client après relecture : les 68 autres types
//! d'archive se relisent exactement. Ce module corrige trois de ces lectures ; la quatrième, celle
//! des arbres de comportement, a déjà sa réparation dans le jeu, que seule la relecture sur place
//! ne lance pas (`relecture_sur_place`, proxy de démarrage). Deux autres rendent bien ce que l'hôte a
//! écrit, mais perdent ce que l'archive ne contient pas et que seul un chargement refait : les cases
//! de la carte et les sites de colonisation de l'IA.
//!
//! - **Opérations d'une unité** (`Unit.m_kOperations`, lecture `180041c30`). La lecture ajoute
//!   chaque opération lue à celles de l'unité sans les vider : après une relecture, l'unité suit
//!   ses opérations en double. Les opérations en place sont désormais libérées (`180372fc0`, ce que
//!   fait la comparaison de la variable pour sa copie temporaire) avant la lecture.
//! - **Gestionnaires de boosts** (`AI::Research` et `AI::CultureAi`, `m_boostManager`, lecture
//!   `1803d51b0`). Même ajout, sur une liste de paires d'entiers, vidée désormais avant la lecture.
//!   La mise en place qui suit la lecture (`1803d6080`) reconstruit sa table de boosts depuis zéro
//!   (`1803d7e20`) : la refaire ne double rien.
//! - **Analyseurs de résolutions** (`AI::CultureAi.m_resolutionAnalyzers`, vecteur lu par
//!   `180405940`, chaque analyseur par `180411630`). La lecture d'un analyseur lit ses quatre derniers
//!   champs (`+0x10` à `+0x1c`, son score compris) puis les remet à 0, -1, 0 et 0 (`180411781`) :
//!   l'analyseur relu perd ses valeurs, que l'hôte garde. La remise à zéro est sautée pendant la
//!   relecture d'un vecteur en service.
//! - **Arbres de comportement** (`BehaviorTree.m_definitions`, lecture `180546fe0`), pas corrigés
//!   ici. Chaque paramètre d'un nœud est {table partagée, numéro de la table, indice}. La lecture
//!   d'un nœud met tout le nœud à zéro (`180566f60`) puis relit numéro et indice, mais pas le
//!   pointeur de table, que pose l'édition de liens de l'arbre (`180543f50`, depuis les tables
//!   partagées de son propriétaire). Le constructeur de l'arbre (`18053e4d0`) inscrit sur
//!   `m_definitions` une DeltaDesyncCallback (`180543fd0`) qui refait cette édition de liens : le
//!   chemin de delta la lance après avoir appliqué la variable, la relecture sur place d'origine
//!   non, et l'arbre y restait sans liens (son écriture donne -1 pour chaque indice).
//!
//! - **Cases de la carte** (`Map.m_aPlots`, lecture de la variable `180055300`, des cases
//!   `180051b70`). Une case possédée garde ses données (propriétaire, ville, quartier, merveille)
//!   dans une fiche d'une réserve commune, désignée par son numéro (`+0x4e`). La lecture d'une case
//!   (`180060950`) met ce numéro à zéro et relit la fiche dans une neuve. L'ancienne n'est jamais
//!   rendue, et la neuve n'a ni son masque des domaines admis (`+0x14`), qui laisse entrer les
//!   navires dans une ville côtière ou un canal, ni son numéro de territoire (`+0x18`) ; un
//!   chargement refait le masque à la fin (`18004c4e0`), un delta non. Après une réparation de la
//!   carte, plus aucun navire du client n'entrait dans une ville, et son IA ne jugeait plus aucune
//!   ville bonne pour une galère (`AI::CityBuild`, `AI::Research`), jusqu'au rechargement suivant.
//!   L'ancienne fiche est désormais gardée : elle reçoit les données relues, et la neuve est rendue.
//!   Son masque n'est recalculé (`18004c850`, le calcul du jeu à un changement de propriétaire) que
//!   si la case n'avait pas de fiche ou si son joueur, son quartier ou sa merveille ont changé. Un
//!   canal que seul l'hôte avait ne s'ouvre donc aux navires du client qu'au chargement suivant.
//! - **Sites de colonisation** (`AI::GrandStrategic.m_settleCities`, lecture de la variable
//!   `1804b9b50`, de la liste `1804ab9c0`). Chaque région de la liste note ses cases par une fonction
//!   (`+0x48`, `std::function`) que pose la création de la région ou la fin d'un chargement
//!   (`1804b5560`), pas un delta : après une réparation de la liste, l'IA de ce joueur ne notait plus
//!   aucun site chez le client et renonçait à ses colons, que l'hôte envoyait. La fonction des
//!   régions en place est désormais rendue aux régions relues.
//!
//! Chaque correction ne s'applique qu'à un objet en service (liste non vide avant la lecture) : le
//! chargement d'une partie, qui lit dans des objets neufs, reste celui du jeu d'origine, et l'hôte ne
//! relit rien. Ce n'est donc pas un correctif POL : un client qui a ce proxy converge vers l'hôte,
//! que les autres joueurs l'aient ou non.
//!
//! Réglage : `relecture_fidele=on|off` (on par défaut). Les sites sont vérifiés avant d'en poser un
//! seul.

use crate::exe::rd;
use crate::patch::{self, Site};
use crate::{log, win};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

// ------------------------------------------------------------------ sites (GameCore_XP2 1.0.12.72)

/// Lecture des opérations d'une unité (flux, objet) : version, nombre, puis chaque opération,
/// ajoutée au vecteur `+0xd0` (nombre en `+0xe0`).
const OPS_READ: Site = Site {
    name: "unit operations read",
    address: 0x1_8004_1c30,
    // push rbp ; push rsi ; push rdi ; push r14 ; push r15 ; lea rbp,[rsp-0x37] ; sub rsp,0xd0
    expected: &[
        0x40, 0x55, 0x56, 0x57, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8D, 0x6C, 0x24, 0xC9, 0x48, 0x81, 0xEC, 0xD0, 0x00, 0x00, 0x00,
    ],
    copy: (0, 20),
    resume: 20,
};
/// Lecture d'un gestionnaire de boosts (flux, gestionnaire) : joueur, `+0x38`, puis les paires
/// ajoutées au vecteur `+0x08` (nombre en `+0x18`), puis la mise en place `1803d6080`.
const BOOSTS_READ: Site = Site {
    name: "boost manager read",
    address: 0x1_803d_51b0,
    // push rbp ; push rbx ; push rsi ; push rdi ; push r12 ; push r14 ; push r15 ; mov rbp,rsp
    expected: &[0x40, 0x55, 0x53, 0x56, 0x57, 0x41, 0x54, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8B, 0xEC],
    copy: (0, 14),
    resume: 14,
};
/// Lecture d'un vecteur d'analyseurs de résolutions (flux, vecteur : nombre en `+0x10`, remis à 0
/// d'entrée), chaque analyseur par `180411630`.
const ANALYZERS_READ: Site = Site {
    name: "resolution analyzers read",
    address: 0x1_8040_5940,
    // mov r11,rsp ; mov [r11+0x18],rbx ; mov [r11+0x20],rbp ; push rsi ; sub rsp,0x50
    expected: &[0x4C, 0x8B, 0xDC, 0x49, 0x89, 0x5B, 0x18, 0x49, 0x89, 0x6B, 0x20, 0x56, 0x48, 0x83, 0xEC, 0x50],
    copy: (0, 16),
    resume: 16,
};
/// Fin de la lecture d'un analyseur (`rsi` l'analyseur, `rax` nul) : remise à zéro des champs lus.
const ANALYZER_RESET: Site = Site {
    name: "resolution analyzer reset",
    address: 0x1_8041_1781,
    // mov [rsi+0x10],eax ; mov dword [rsi+0x14],-1 ; mov [rsi+0x18],rax
    expected: &[0x89, 0x46, 0x10, 0xC7, 0x46, 0x14, 0xFF, 0xFF, 0xFF, 0xFF, 0x48, 0x89, 0x46, 0x18],
    copy: (0, 14),
    resume: 14,
};
/// Lecture de `Map.m_aPlots` (variable, flux) : un saut vers celle du vecteur (flux, variable
/// `+0x10`), que le chargement d'une carte appelle sans passer par ici.
const PLOTS_READ: Site = Site {
    name: "map plots read",
    address: 0x1_8005_5300,
    // mov rax,rdx ; lea rdx,[rcx+0x10] ; mov rcx,rax ; jmp 180051b70
    expected: &[0x48, 0x8B, 0xC2, 0x48, 0x8D, 0x51, 0x10, 0x48, 0x8B, 0xC8, 0xE9, 0x61, 0xC8, 0xFF, 0xFF],
    copy: (0, 10),
    resume: 10,
};
/// Lecture de `AI::GrandStrategic.m_settleCities` (variable, flux) : le même saut.
const SETTLE_READ: Site = Site {
    name: "settle regions read",
    address: 0x1_804b_9b50,
    // mov rax,rdx ; lea rdx,[rcx+0x10] ; mov rcx,rax ; jmp 1804ab9c0
    expected: &[0x48, 0x8B, 0xC2, 0x48, 0x8D, 0x51, 0x10, 0x48, 0x8B, 0xC8, 0xE9, 0x61, 0x1E, 0xFF, 0xFF],
    copy: (0, 10),
    resume: 10,
};
const SITES: [Site; 6] = [OPS_READ, BOOSTS_READ, ANALYZERS_READ, PLOTS_READ, SETTLE_READ, ANALYZER_RESET];
/// Sites détournés par une fonction d'ici : tous sauf la remise à zéro, qui a un relais.
const HOOKED: usize = 5;

/// Libère les opérations [début, début + n) (objet, début, n) : la référence partagée de chacune.
/// Appelée, pas détournée : ses octets sont seulement vérifiés avec les sites.
const OPS_RELEASE: Site = Site {
    name: "unit operations release",
    address: 0x1_8037_2fc0,
    // sub rsp,0x28 ; test r8d,r8d ; je +0x63 ; mov [rsp+0x30],rbx
    expected: &[0x48, 0x83, 0xEC, 0x28, 0x45, 0x85, 0xC0, 0x74, 0x63, 0x48, 0x89, 0x5C, 0x24, 0x30],
    copy: (0, 0),
    resume: 0,
};
/// Masque des domaines admis d'une case (inutilisé, case), recalculé depuis son terrain et sa ville.
const PLOT_DOMAINS: Site = Site {
    name: "plot domain mask",
    address: 0x1_8004_c850,
    // mov [rsp+8],rbx ; push rdi ; sub rsp,0x20 ; mov rax,[rdx] ; mov rcx,rdx ; mov rbx,rdx ; call [rax+0x38]
    expected: &[
        0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x02, 0x48, 0x8B, 0xCA, 0x48, 0x8B, 0xDA, 0xFF, 0x50, 0x38,
    ],
    copy: (0, 0),
    resume: 0,
};
const CALLED: [Site; 2] = [OPS_RELEASE, PLOT_DOMAINS];
const OPS_DATA: usize = 0xd0;
const OPS_COUNT: usize = 0xe0;
const BOOSTS_COUNT: usize = 0x18;
const ANALYZERS_COUNT: usize = 0x10;
/// Valeur d'une variable d'AutoArchive, et longueur de sa lecture (le saut qui la finit compris).
const VAR_VALUE: usize = 0x10;
const VAR_READ_LEN: usize = 15;
// Case : taille, numéro de sa fiche (u16, 0 sans fiche), vtable (fiche, rendre la fiche).
const PLOT_SIZE: usize = 0x50;
const PLOT_RECORD: usize = 0x4e;
const PLOT_VT_RECORD: usize = 0x30;
const PLOT_VT_RELEASE: usize = 0x80;
// Fiche : champs archivés (ville et propriétaire d'amélioration, quartier ; joueur ; merveille).
const RECORD_IDS: usize = 0x08;
const RECORD_DISTRICT: usize = 0x10;
const RECORD_PLAYER: usize = 0x1c;
const RECORD_WONDER: usize = 0x1e;
// Région de colonisation : taille, `std::function` (place, fonction) ; vtable de la fonction.
const REGION_SIZE: usize = 0x168;
const REGION_COUNT: usize = 0x10;
const REGION_PLACE: usize = 0x48;
const REGION_SCORER: usize = 0x80;
const SCORER_VT_COPY: usize = 0x00;
const SCORER_VT_DELETE: usize = 0x20;

// ------------------------------------------------------------------ état

static ON: AtomicBool = AtomicBool::new(true);
static BASE: AtomicUsize = AtomicUsize::new(0);
static TRAMPS: [AtomicUsize; HOOKED] = [const { AtomicUsize::new(0) }; HOOKED];
/// Octet de décision du relais de la remise à zéro : non nul pendant la relecture d'un vecteur
/// d'analyseurs en service.
static KEEP: AtomicUsize = AtomicUsize::new(0);
/// Lignes de journal écrites (plafond `MAX_LINES`).
static LINES: AtomicU32 = AtomicU32::new(0);
const MAX_LINES: u32 = 200;

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

fn say(msg: String) {
    let n = LINES.fetch_add(1, Ordering::Relaxed);
    if n < MAX_LINES {
        log(&msg);
    } else if n == MAX_LINES {
        log("re-read: log limit reached, further corrections not logged");
    }
}

fn tramp(i: usize) -> usize {
    TRAMPS[i].load(Ordering::Relaxed)
}

fn global(address: u64) -> usize {
    BASE.load(Ordering::Relaxed) + patch::rva(address)
}

// ------------------------------------------------------------------ détours

type ReadFn = unsafe extern "system-unwind" fn(usize, usize) -> usize;
type ReleaseFn = unsafe extern "system-unwind" fn(usize, usize, u32);
type Fn1 = unsafe extern "system-unwind" fn(usize) -> usize;
type DomainsFn = unsafe extern "system-unwind" fn(usize, usize);
type CopyFn = unsafe extern "system-unwind" fn(usize, usize) -> usize;
type DeleteFn = unsafe extern "system-unwind" fn(usize, u8);

unsafe extern "system-unwind" fn ops_read_hook(stream: usize, ops: usize) -> usize {
    let orig: ReadFn = std::mem::transmute(tramp(0));
    if ON.load(Ordering::Relaxed) && ops != 0 {
        let n: u32 = rd(ops + OPS_COUNT);
        let data: usize = rd(ops + OPS_DATA);
        if n != 0 && data != 0 {
            let release: ReleaseFn = std::mem::transmute(global(OPS_RELEASE.address));
            release(ops, data, n);
            *((ops + OPS_COUNT) as *mut u32) = 0;
            say(format!("re-read: {n} unit operation(s) released before reading them again"));
        }
    }
    orig(stream, ops)
}

unsafe extern "system-unwind" fn boosts_read_hook(stream: usize, mgr: usize) -> usize {
    let orig: ReadFn = std::mem::transmute(tramp(1));
    if ON.load(Ordering::Relaxed) && mgr != 0 {
        let n: u32 = rd(mgr + BOOSTS_COUNT);
        if n != 0 {
            *((mgr + BOOSTS_COUNT) as *mut u32) = 0;
            say(format!("re-read: boost list of {n} pair(s) emptied before reading it again"));
        }
    }
    orig(stream, mgr)
}

unsafe extern "system-unwind" fn analyzers_read_hook(stream: usize, vec: usize) -> usize {
    let orig: ReadFn = std::mem::transmute(tramp(2));
    let n: u32 = if vec != 0 { rd(vec + ANALYZERS_COUNT) } else { 0 };
    let keep = ON.load(Ordering::Relaxed) && n != 0;
    let flag = KEEP.load(Ordering::Relaxed) as *mut u8;
    *flag = keep as u8;
    let r = orig(stream, vec);
    *flag = 0;
    if keep {
        say(format!("re-read: {} resolution analyzer(s) kept the values they read", rd::<u32>(vec + ANALYZERS_COUNT)));
    }
    r
}

/// Fonction où saute une lecture de variable (`jmp rel32` à la fin du site).
fn read_behind(site: &Site) -> usize {
    let code = patch::as_loaded(site.address, site.expected);
    let rel = i32::from_le_bytes(code[VAR_READ_LEN - 4..VAR_READ_LEN].try_into().unwrap());
    (global(site.address) + VAR_READ_LEN).wrapping_add_signed(rel as isize)
}

unsafe fn vcall(obj: usize, slot: usize) -> usize {
    let vt: usize = rd(obj);
    let f: Fn1 = std::mem::transmute(rd::<usize>(vt + slot));
    f(obj)
}

unsafe fn wr<T>(at: usize, v: T) {
    (at as *mut T).write_unaligned(v)
}

/// Vecteur de cases {début, fin, capacité} : (début, nombre).
unsafe fn plots_of(vec: usize) -> (usize, usize) {
    let (begin, end): (usize, usize) = (rd(vec), rd(vec + 8));
    (begin, if begin == 0 { 0 } else { (end - begin) / PLOT_SIZE })
}

/// Numéros des fiches des cases, vide si aucune n'en a (carte neuve).
unsafe fn records_before(vec: usize) -> Vec<u16> {
    let (begin, n) = plots_of(vec);
    let v: Vec<u16> = (0..n).map(|i| rd(begin + i * PLOT_SIZE + PLOT_RECORD)).collect();
    if v.iter().all(|&r| r == 0) {
        Vec::new()
    } else {
        v
    }
}

/// Ce qu'a donné `keep_records` : fiches gardées, masques recalculés, fiches rendues sans remplacement.
#[derive(Debug, Default, PartialEq)]
struct Records {
    kept: usize,
    masks: usize,
    released: usize,
}

/// Après la relecture des cases : chaque case reprend la fiche qu'elle avait, avec les données
/// relues dans la neuve, qui est rendue.
unsafe fn keep_records(vec: usize, before: &[u16], domains: DomainsFn) -> Records {
    let mut r = Records::default();
    let (begin, n) = plots_of(vec);
    if n != before.len() {
        return r;
    }
    for (i, &old) in before.iter().enumerate() {
        let plot = begin + i * PLOT_SIZE;
        let new: u16 = rd(plot + PLOT_RECORD);
        match (old, new) {
            (0, 0) => {}
            (0, _) => {
                domains(0, plot);
                r.masks += 1;
            }
            (_, 0) => {
                wr(plot + PLOT_RECORD, old);
                vcall(plot, PLOT_VT_RELEASE);
                r.released += 1;
            }
            _ => {
                let fresh = vcall(plot, PLOT_VT_RECORD);
                let ids: [u32; 3] = rd(fresh + RECORD_IDS);
                let (player, wonder): (u8, u16) = (rd(fresh + RECORD_PLAYER), rd(fresh + RECORD_WONDER));
                // Sans fiche, une case donne la fiche commune : une ancienne fiche qui n'existe plus
                // la donne aussi, et la neuve reste alors.
                wr(plot + PLOT_RECORD, 0u16);
                let shared = vcall(plot, PLOT_VT_RECORD);
                wr(plot + PLOT_RECORD, old);
                let record = vcall(plot, PLOT_VT_RECORD);
                wr(plot + PLOT_RECORD, new);
                if record == shared || record == fresh {
                    domains(0, plot);
                    r.masks += 1;
                    continue;
                }
                let same = rd::<u32>(record + RECORD_DISTRICT) == ids[2]
                    && rd::<u8>(record + RECORD_PLAYER) == player
                    && rd::<u16>(record + RECORD_WONDER) == wonder;
                wr(record + RECORD_IDS, ids);
                wr(record + RECORD_PLAYER, player);
                wr(record + RECORD_WONDER, wonder);
                vcall(plot, PLOT_VT_RELEASE);
                wr(plot + PLOT_RECORD, old);
                r.kept += 1;
                if !same {
                    domains(0, plot);
                    r.masks += 1;
                }
            }
        }
    }
    r
}

unsafe extern "system-unwind" fn plots_read_hook(var: usize, stream: usize) -> usize {
    let read: ReadFn = std::mem::transmute(read_behind(&PLOTS_READ));
    let vec = var + VAR_VALUE;
    let before = if ON.load(Ordering::Relaxed) { records_before(vec) } else { Vec::new() };
    let r = read(stream, vec);
    if !before.is_empty() {
        let domains: DomainsFn = std::mem::transmute(global(PLOT_DOMAINS.address));
        let k = keep_records(vec, &before, domains);
        say(format!(
            "re-read: map plots: {} record(s) kept, {} domain mask(s) computed again, {} record(s) released",
            k.kept, k.masks, k.released
        ));
    }
    r
}

/// Place d'une `std::function`, pour en garder une copie pendant une relecture.
#[repr(align(16))]
struct Place([usize; 7]);

/// Une région après l'autre : (début, nombre).
unsafe fn regions_of(vec: usize) -> (usize, usize) {
    let (begin, n): (usize, u32) = (rd(vec), rd(vec + REGION_COUNT));
    (begin, if begin == 0 { 0 } else { n as usize })
}

/// Copie, dans `place`, de la fonction d'une région en place ; 0 s'il n'y en a pas.
unsafe fn scorer_of(vec: usize, place: &mut Place) -> usize {
    let (begin, n) = regions_of(vec);
    let scorer = (0..n).map(|i| rd::<usize>(begin + i * REGION_SIZE + REGION_SCORER)).find(|&f| f != 0);
    scorer.map_or(0, |f| copy_scorer(f, place.0.as_mut_ptr() as usize))
}

unsafe fn copy_scorer(scorer: usize, place: usize) -> usize {
    let vt: usize = rd(scorer);
    let f: CopyFn = std::mem::transmute(rd::<usize>(vt + SCORER_VT_COPY));
    f(scorer, place)
}

/// Donne `scorer` à chaque région qui n'a pas de fonction, puis la détruit ; nombre de régions.
unsafe fn give_scorer(vec: usize, scorer: usize, place: &Place) -> usize {
    let (begin, n) = regions_of(vec);
    let mut given = 0;
    for i in 0..n {
        let region = begin + i * REGION_SIZE;
        if rd::<usize>(region + REGION_SCORER) == 0 {
            wr(region + REGION_SCORER, copy_scorer(scorer, region + REGION_PLACE));
            given += 1;
        }
    }
    let vt: usize = rd(scorer);
    let delete: DeleteFn = std::mem::transmute(rd::<usize>(vt + SCORER_VT_DELETE));
    delete(scorer, (scorer != place.0.as_ptr() as usize) as u8);
    given
}

unsafe extern "system-unwind" fn settle_read_hook(var: usize, stream: usize) -> usize {
    let read: ReadFn = std::mem::transmute(read_behind(&SETTLE_READ));
    let vec = var + VAR_VALUE;
    let mut place = Place([0; 7]);
    let scorer = if ON.load(Ordering::Relaxed) { scorer_of(vec, &mut place) } else { 0 };
    let r = read(stream, vec);
    if scorer != 0 {
        let n = give_scorer(vec, scorer, &place);
        say(format!("re-read: {n} settle region(s) given their scoring function again"));
    }
    r
}

/// Relais de la remise à zéro, placé au site par un saut (registres de la lecture en cours) :
/// octet de décision non nul -> reprise après la remise à zéro ; sinon le trampoline, qui la fait.
///
/// ```text
/// +0x00 cmp byte [rip+X],0   ; X -> +0x30
/// +0x07 jne +6               ; -> +0x0f
/// +0x09 jmp [rip+X]          ; X -> +0x20 (trampoline)
/// +0x0f jmp [rip+X]          ; X -> +0x28 (reprise)
/// ```
unsafe fn build_relay(page: usize, tramp: usize, resume: usize) {
    let mut code = vec![0x80, 0x3D];
    code.extend_from_slice(&(0x30i32 - 0x07).to_le_bytes());
    code.push(0x00);
    code.extend_from_slice(&[0x75, 0x06]);
    code.extend_from_slice(&[0xFF, 0x25]);
    code.extend_from_slice(&(0x20i32 - 0x0f).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0x25]);
    code.extend_from_slice(&(0x28i32 - 0x15).to_le_bytes());
    code.resize(0x20, 0xCC);
    code.extend_from_slice(&(tramp as u64).to_le_bytes());
    code.extend_from_slice(&(resume as u64).to_le_bytes());
    code.push(0);
    std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
}

// ------------------------------------------------------------------ pose

pub unsafe fn on_gamecore_loaded(base: usize) {
    if !ON.load(Ordering::Relaxed) {
        log("re-read: off (relecture_fidele=off), no hooks");
        return;
    }
    if let Err(e) = patch::check(base, &SITES).and_then(|_| patch::check(base, &CALLED)) {
        log(&format!("re-read: unexpected game version, no hooks: {e}"));
        return;
    }
    let relay = win::VirtualAlloc(std::ptr::null_mut(), 0x1000, win::MEM_COMMIT | win::MEM_RESERVE, win::PAGE_EXECUTE_READWRITE) as usize;
    if relay == 0 {
        log("re-read: VirtualAlloc failed, no hooks");
        return;
    }
    BASE.store(base, Ordering::Relaxed);
    KEEP.store(relay + 0x30, Ordering::Relaxed);
    // La remise à zéro d'abord : son relais doit être prêt avant que la lecture du vecteur le règle.
    let reset_at = base + patch::rva(ANALYZER_RESET.address);
    let resume = reset_at + ANALYZER_RESET.resume;
    match patch::install_at(ANALYZER_RESET.name, reset_at, &patch::as_loaded(ANALYZER_RESET.address, ANALYZER_RESET.expected), resume, relay) {
        Ok(t) => build_relay(relay, t, resume),
        Err(e) => {
            log(&format!("re-read: failed to hook {}: {e}; no hooks", ANALYZER_RESET.name));
            BASE.store(0, Ordering::Relaxed);
            return;
        }
    }
    let hooks: [usize; HOOKED] = [
        ops_read_hook as *const () as usize,
        boosts_read_hook as *const () as usize,
        analyzers_read_hook as *const () as usize,
        plots_read_hook as *const () as usize,
        settle_read_hook as *const () as usize,
    ];
    for (i, s) in SITES[..HOOKED].iter().enumerate() {
        match patch::install(base, s, hooks[i]) {
            Ok(t) => TRAMPS[i].store(t, Ordering::Relaxed),
            Err(e) => {
                log(&format!("re-read: failed to hook {}: {e}; hooks removed", s.name));
                for s in SITES[..i].iter().chain([&ANALYZER_RESET]) {
                    patch::restore(base, s);
                }
                BASE.store(0, Ordering::Relaxed);
                return;
            }
        }
    }
    log("re-read: 6 hooks installed");
}

pub unsafe fn on_proxy_unload() {
    let base = BASE.swap(0, Ordering::Relaxed);
    if base != 0 {
        for s in &SITES {
            patch::restore(base, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque site a ses octets attendus dans le GameCore installé, quel que soit son build (test
    /// sauté sans lui).
    #[test]
    fn sites_match_installed_gamecore() {
        let path = r"C:\Program Files (x86)\Steam\steamapps\common\Sid Meier's Civilization VI\DLC\Expansion2\Binaries\Win64\GameCore_XP2_FinalRelease.dll";
        let Ok(file) = std::fs::read(path) else {
            eprintln!("GameCore missing, test skipped");
            return;
        };
        let rd32 = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap()) as usize;
        let rd16 = |o: usize| u16::from_le_bytes(file[o..o + 2].try_into().unwrap()) as usize;
        let nt = rd32(0x3c);
        let sections = nt + 24 + rd16(nt + 20);
        let offset = |rva: usize| {
            (0..rd16(nt + 6)).map(|i| sections + 40 * i).find_map(|h| {
                let (va, size, raw) = (rd32(h + 12), rd32(h + 16), rd32(h + 20));
                (rva >= va && rva < va + size).then(|| rva - va + raw)
            })
        };
        for s in SITES.iter().chain(&CALLED) {
            let o = offset(patch::rva(s.address)).unwrap_or_else(|| panic!("{}: not in the file", s.name));
            assert_eq!(patch::as_known(s.address, &file[o..o + s.expected.len()]), s.expected, "{}", s.name);
            assert!(s.expected.len() >= 14 && s.copy.1 <= s.expected.len() && s.resume >= s.copy.1, "{}", s.name);
        }
    }

    /// Les GameCore de la 1.0.12.58 (2023-11-11 et 2024-06-26, dans `binaires_jeu`) ont le code de
    /// référence aux mêmes adresses : chaque site y a ses octets attendus, sans traduction (test
    /// sauté sans eux).
    #[test]
    fn sites_match_gamecores_58() {
        let mut seen = 0;
        for dir in ["1.0.12.58", "1.0.12.58_gamecore_2024-06-26"] {
            let path = format!(concat!(env!("CARGO_MANIFEST_DIR"), "/../binaires_jeu/{}/GameCore_XP2_FinalRelease.dll"), dir);
            let Ok(file) = std::fs::read(&path) else { continue };
            seen += 1;
            let rd32 = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap()) as usize;
            let rd16 = |o: usize| u16::from_le_bytes(file[o..o + 2].try_into().unwrap()) as usize;
            let nt = rd32(0x3c);
            assert!(matches!(rd32(nt + 8), 0x654e_cd4e | 0x667c_6f5b), "{path}: not a 1.0.12.58 GameCore");
            let sections = nt + 24 + rd16(nt + 20);
            let offset = |rva: usize| {
                (0..rd16(nt + 6)).map(|i| sections + 40 * i).find_map(|h| {
                    let (va, size, raw) = (rd32(h + 12), rd32(h + 16), rd32(h + 20));
                    (rva >= va && rva < va + size).then(|| rva - va + raw)
                })
            };
            for s in SITES.iter().chain(&CALLED) {
                let o = offset((s.address - patch::IMAGE_BASE) as usize).unwrap_or_else(|| panic!("{path}: {}", s.name));
                assert_eq!(&file[o..o + s.expected.len()], s.expected, "{path}: {}", s.name);
            }
        }
        if seen == 0 {
            eprintln!("no 1.0.12.58 GameCore, test skipped");
        }
    }

    // Cases factices : les fiches sont {numéro..., +0x28 chacune}, la vtable donne et rend comme le jeu.
    thread_local! {
        static POOL: std::cell::RefCell<Vec<[u8; 0x20]>> = const { std::cell::RefCell::new(Vec::new()) };
        static FREED: std::cell::RefCell<Vec<u16>> = const { std::cell::RefCell::new(Vec::new()) };
        static MASKS: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    unsafe extern "system-unwind" fn fake_record(plot: usize) -> usize {
        let n: u16 = rd(plot + PLOT_RECORD);
        POOL.with_borrow_mut(|p| {
            let i = if (n as usize) < p.len() { n as usize } else { 0 };
            p[i].as_mut_ptr() as usize
        })
    }
    unsafe extern "system-unwind" fn fake_release(plot: usize) -> usize {
        FREED.with_borrow_mut(|f| f.push(rd(plot + PLOT_RECORD)));
        wr(plot + PLOT_RECORD, 0u16);
        0
    }
    unsafe extern "system-unwind" fn fake_domains(_: usize, plot: usize) {
        MASKS.with_borrow_mut(|m| m.push(plot));
    }
    fn fiche(city: u32, district: u32, player: u8, wonder: u16, mask: u16, territory: u32) -> [u8; 0x20] {
        let mut f = [0u8; 0x20];
        f[0x08..0x0c].copy_from_slice(&city.to_le_bytes());
        f[0x10..0x14].copy_from_slice(&district.to_le_bytes());
        f[0x14..0x16].copy_from_slice(&mask.to_le_bytes());
        f[0x18..0x1c].copy_from_slice(&territory.to_le_bytes());
        f[0x1c] = player;
        f[0x1e..0x20].copy_from_slice(&wonder.to_le_bytes());
        f
    }

    /// Une case relue garde sa fiche, son masque et son territoire ; le masque n'est recalculé que si
    /// son quartier, son joueur ou sa merveille ont changé.
    #[test]
    fn plot_records_are_kept() {
        let mut vt = [0usize; 0x20];
        vt[PLOT_VT_RECORD / 8] = fake_record as *const () as usize;
        vt[PLOT_VT_RELEASE / 8] = fake_release as *const () as usize;
        // 0 : commune ; 1 à 3 : anciennes ; 4 à 7 : neuves.
        POOL.with_borrow_mut(|p| {
            *p = vec![
                fiche(0, 0, 0xff, 0xffff, 0, 0),
                fiche(10, 100, 2, 0xffff, 0x17, 9),
                fiche(10, 101, 2, 0xffff, 0x16, 8),
                fiche(11, 102, 3, 0xffff, 0x16, 7),
                fiche(12, 100, 2, 0xffff, 0, 0),
                fiche(10, 0xffff_ffff, 2, 0xffff, 0, 0),
                fiche(13, 103, 4, 0xffff, 0, 0),
                fiche(14, 104, 5, 0xffff, 0, 0),
            ]
        });
        let mut plots = vec![[0u8; PLOT_SIZE]; 6];
        for p in plots.iter_mut() {
            p[..8].copy_from_slice(&(vt.as_ptr() as usize).to_le_bytes());
        }
        let begin = plots.as_mut_ptr() as usize;
        let vec = [begin, begin + 6 * PLOT_SIZE, begin + 6 * PLOT_SIZE];
        let at = |i: usize| begin + i * PLOT_SIZE + PLOT_RECORD;
        unsafe {
            assert!(records_before(vec.as_ptr() as usize).is_empty(), "carte neuve");
            // Gardée ; quartier retiré ; fiche disparue ; nouvelle ; sans fiche ; ancienne inconnue.
            let before = [1u16, 2, 3, 0, 0, 99];
            for (i, &r) in before.iter().enumerate() {
                wr(at(i), r);
            }
            assert_eq!(records_before(vec.as_ptr() as usize), before);
            for (i, r) in [4u16, 5, 0, 6, 0, 7].into_iter().enumerate() {
                wr(at(i), r);
            }
            let r = keep_records(vec.as_ptr() as usize, &before, fake_domains);
            assert_eq!(r, Records { kept: 2, masks: 3, released: 1 });
            assert_eq!((0..6).map(|i| rd::<u16>(at(i))).collect::<Vec<_>>(), [1, 2, 0, 6, 0, 7]);
        }
        FREED.with_borrow(|f| assert_eq!(*f, [4, 5, 3]));
        MASKS.with_borrow(|m| assert_eq!(*m, [1, 3, 5].map(|i| begin + i * PLOT_SIZE)));
        POOL.with_borrow(|p| {
            assert_eq!(p[1], fiche(12, 100, 2, 0xffff, 0x17, 9), "données relues, masque et territoire gardés");
            assert_eq!(p[2], fiche(10, 0xffff_ffff, 2, 0xffff, 0x16, 8));
            assert_eq!(p[0], fiche(0, 0, 0xff, 0xffff, 0, 0), "fiche commune intacte");
        });
    }

    unsafe extern "system-unwind" fn fake_copy(from: usize, to: usize) -> usize {
        wr(to, rd::<[usize; 2]>(from));
        to
    }
    unsafe extern "system-unwind" fn fake_delete(_: usize, heap: u8) {
        assert_eq!(heap, 0, "copie dans sa place");
        FREED.with_borrow_mut(|f| f.push(0xffff));
    }

    /// Les régions relues reçoivent la fonction de celles qu'elles remplacent.
    #[test]
    fn settle_regions_keep_their_scorer() {
        let mut vt = [0usize; 8];
        vt[SCORER_VT_COPY / 8] = fake_copy as *const () as usize;
        vt[SCORER_VT_DELETE / 8] = fake_delete as *const () as usize;
        let mut regions = vec![[0u8; REGION_SIZE]; 3];
        let begin = regions.as_mut_ptr() as usize;
        let mut vec = [begin, 0, 3];
        vec[2] = 3;
        let list = vec.as_ptr() as usize;
        let mut place = Place([0; 7]);
        unsafe {
            assert_eq!(scorer_of(list, &mut place), 0, "régions sans fonction");
            let region = begin + REGION_SIZE;
            wr(region + REGION_PLACE, [vt.as_ptr() as usize, 0xabcd]);
            wr(region + REGION_SCORER, region + REGION_PLACE);
            let scorer = scorer_of(list, &mut place);
            assert_eq!(scorer, place.0.as_ptr() as usize);
            // La relecture refait les régions, sans fonction.
            wr(region + REGION_PLACE, [0usize; 2]);
            wr(region + REGION_SCORER, 0usize);
            assert_eq!(give_scorer(list, scorer, &place), 3);
            for i in 0..3 {
                let region = begin + i * REGION_SIZE;
                assert_eq!(rd::<usize>(region + REGION_SCORER), region + REGION_PLACE);
                assert_eq!(rd::<[usize; 2]>(region + REGION_PLACE), [vt.as_ptr() as usize, 0xabcd]);
            }
        }
        FREED.with_borrow(|f| assert_eq!(*f, [0xffff]));
    }

    /// Le relais saute au trampoline quand l'octet de décision est nul, à la reprise sinon.
    #[test]
    fn relay_layout() {
        let mut page = vec![0u8; 0x40];
        unsafe { build_relay(page.as_mut_ptr() as usize, 0x1111, 0x2222) };
        // cmp byte [rip+0x29],0 -> +0x30 ; jne +6 -> +0x0f
        assert_eq!(&page[..9], &[0x80, 0x3D, 0x29, 0, 0, 0, 0x00, 0x75, 0x06]);
        assert_eq!(i32::from_le_bytes(page[0x0b..0x0f].try_into().unwrap()) + 0x0f, 0x20);
        assert_eq!(i32::from_le_bytes(page[0x11..0x15].try_into().unwrap()) + 0x15, 0x28);
        assert_eq!(u64::from_le_bytes(page[0x20..0x28].try_into().unwrap()), 0x1111);
        assert_eq!(u64::from_le_bytes(page[0x28..0x30].try_into().unwrap()), 0x2222);
        assert_eq!(page[0x30], 0);
    }
}
