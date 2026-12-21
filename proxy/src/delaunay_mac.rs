//! Triangulation de Delaunay de `TerrainBuilder.AnalyzeChokepoints` sous macOS (réglage
//! `delaunay_rapide=off|on|verifier`, `on` par défaut, comme sous Windows).
//!
//! La « fermeture éclair » du Mac (`0x839ec4` arm64, `0x8168f0` x86_64, pendant de `1805c9bb0`)
//! n'est pas celle de Windows : pour chercher les voisins de la base, elle ne parcourt pas toutes les
//! arêtes pour chaque point (le coût que `delaunay.rs` supprime), elle remplit une matrice
//! d'adjacence n × n (`calloc(4·n², 1)`, `matrice[a·n + b] = 1` pour chaque arête `(a, b)` de la
//! moitié, index sur 32 bits), lit deux cases par candidat, puis la libère. À chaque passe de chaque
//! côté : un bloc neuf de 4·n² octets (13 Mo pour n = 1 800), pages remises à zéro à chaque accès,
//! rendues au système à la libération.
//!
//! Ici, seuls ces appels sont détournés (deux `calloc`, deux `free` par tranche) : le `calloc` rend
//! une matrice déjà nulle, gardée par fil d'exécution, et le `free` remet à zéro les seules cases que
//! le remplissage a écrites, en reprenant les arêtes de la moitié (inchangées entre les deux : aucun
//! appel ni écriture dans la matrice entre eux, hors le remplissage). Calculs, tests du cercle,
//! suppressions et ajouts restent ceux de l'originale : le résultat est le même par construction,
//! la seule propriété utilisée étant qu'un `calloc` rend une mémoire nulle.
//!
//! Sites (adresses relatives à l'image) :
//! - arm64 : `calloc` en `0x839fc0` (côté droit, moitié en `x20`) et `0x83a490` (gauche, `x21`),
//!   `free` en `0x83a14c` et `0x83a624` ;
//! - x86_64 : `calloc` en `0x816a10` et `0x816fb2` (moitié en `r14` dans les deux cas), `free` en
//!   `0x816c73` et `0x817233`.
//!
//! Le relais du `calloc` passe la moitié en troisième argument (`mov x2, x20|x21`,
//! `mov rdx, r14`). Matrice déjà prise (appel réentrant) ou plus grande que 256 Mo : le vrai
//! `calloc`. `verifier` : après la remise à zéro, les 4·n² octets sont relus ; une case non nulle
//! compte un écart et la matrice est remise à zéro entièrement.

// Les relevés de l'autre architecture ne servent qu'aux tests qui lisent le jeu installé.
#![allow(dead_code)]

use super::journal::log;
use super::patch;
use std::cell::Cell;
use std::sync::atomic::{AtomicI64, AtomicU64, AtomicU8, Ordering};

struct Jeu {
    fermeture: (usize, usize, u64),
    /// (site, moitié : instruction du relais)
    callocs: [(usize, &'static [u8]); 2],
    frees: [usize; 2],
    calloc: usize,
    free: usize,
}

const ARM: Jeu = Jeu {
    fermeture: (0x839ec4, 0xef8, 0xc25f_27d9_90b7_d18b),
    // mov x2, x20 ; mov x2, x21
    callocs: [(0x839fc0, &[0xe2, 0x03, 0x14, 0xaa]), (0x83a490, &[0xe2, 0x03, 0x15, 0xaa])],
    frees: [0x83a14c, 0x83a624],
    calloc: 0xfca674,
    free: 0xfca6a4,
};

const X86: Jeu = Jeu {
    fermeture: (0x8168f0, 0x1130, 0x8f07_f0d6_0d83_fda6),
    // mov rdx, r14
    callocs: [(0x816a10, &[0x4c, 0x89, 0xf2]), (0x816fb2, &[0x4c, 0x89, 0xf2])],
    frees: [0x816c73, 0x817233],
    calloc: 0x101a81f,
    free: 0x101a843,
};

const EST_X86: bool = cfg!(target_arch = "x86_64");
const JEU: Jeu = if EST_X86 { X86 } else { ARM };

/// Moitié : vecteurs des index de points (`u32`) et des arêtes (paires `u32`).
const IDX: usize = 0x08;
const ARETES: usize = 0x28;
/// Au-delà, le vrai `calloc`.
const MAX_OCTETS: u64 = 256 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    On = 1,
    Verifier = 2,
}

static MODE: AtomicU8 = AtomicU8::new(Mode::On as u8);

fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::On,
        2 => Mode::Verifier,
        _ => Mode::Off,
    }
}

/// Le réglage `delaunay_rapide` de `rollover_proxy.cfg` (dernière occurrence ; `on` par défaut).
pub fn mode_du_reglage(cfg: &str) -> Mode {
    match cfg.lines().filter_map(|l| l.trim().strip_prefix("delaunay_rapide=")).last().map(str::trim) {
        Some("off") => Mode::Off,
        Some("verifier") => Mode::Verifier,
        _ => Mode::On,
    }
}

extern "C" {
    #[link_name = "calloc"]
    fn c_calloc(n: usize, taille: usize) -> *mut std::ffi::c_void;
    #[link_name = "free"]
    fn c_free(p: *mut std::ffi::c_void);
}

unsafe fn rd<T: Copy>(addr: usize) -> T {
    std::ptr::read_unaligned(addr as *const T)
}

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// La matrice du fil : adresse, capacité en cases `u32`, prise, moitié et n de la passe en cours.
#[derive(Clone, Copy)]
struct Matrice {
    p: *mut u32,
    cases: usize,
    prise: bool,
    moitie: usize,
    n: u32,
}

thread_local! {
    static MATRICE: Cell<Matrice> =
        const { Cell::new(Matrice { p: std::ptr::null_mut(), cases: 0, prise: false, moitie: 0, n: 0 }) };
}

/// Les cases que le remplissage de l'originale écrit : pour chaque arête `(a, b)`,
/// `a·n + b` sur 32 bits ; le nombre d'arêtes est lui aussi tronqué à 32 bits.
fn cases_ecrites(aretes: &[[u32; 2]], n: u32) -> impl Iterator<Item = usize> + '_ {
    aretes.iter().map(move |&[a, b]| a.wrapping_mul(n).wrapping_add(b) as usize)
}

/// Les arêtes de la moitié, telles que l'originale les lit.
unsafe fn aretes<'a>(moitie: usize) -> &'a [[u32; 2]] {
    let (debut, fin): (usize, usize) = (rd(moitie + ARETES), rd(moitie + ARETES + 8));
    let nombre = ((fin.wrapping_sub(debut) >> 3) & 0xffff_ffff) as usize;
    if nombre == 0 || debut == 0 {
        return &[];
    }
    std::slice::from_raw_parts(debut as *const [u32; 2], nombre)
}

/// Remet à zéro les cases écrites ; `verifier` relit les n² premières. Rend vrai si une case
/// restait non nulle (la matrice est alors remise à zéro entièrement).
unsafe fn effacer(m: &Matrice, aretes: &[[u32; 2]], verifier: bool) -> bool {
    let cases = std::slice::from_raw_parts_mut(m.p, m.cases);
    for i in cases_ecrites(aretes, m.n) {
        if let Some(c) = cases.get_mut(i) {
            *c = 0;
        }
    }
    if !verifier {
        return false;
    }
    let utiles = ((m.n as u64 * m.n as u64) as usize).min(m.cases);
    if cases[..utiles].iter().any(|&c| c != 0) {
        cases.fill(0);
        return true;
    }
    false
}

static APPELS: AtomicU64 = AtomicU64::new(0);
static RECUS: AtomicU64 = AtomicU64::new(0);
static ECARTS: AtomicU64 = AtomicU64::new(0);
static DERNIER: AtomicI64 = AtomicI64::new(0);

fn maintenant() -> i64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_nanos() as i64 + 1
}

/// Une ligne par triangulation : les passes arrivent en rafale, la ligne part après une seconde
/// sans passe.
fn compter() {
    let t = maintenant();
    let d = DERNIER.swap(t, Ordering::Relaxed);
    if d != 0 && t - d > 1_000_000_000 {
        let appels = APPELS.swap(0, Ordering::Relaxed);
        let recus = RECUS.swap(0, Ordering::Relaxed);
        let ecarts = ECARTS.swap(0, Ordering::Relaxed);
        if appels > 0 {
            log(&format!("delaunay mode={:?} passes={appels} matrice_reprise={recus} ecarts={ecarts}", mode()));
        }
    }
    APPELS.fetch_add(1, Ordering::Relaxed);
}

/// Le `calloc(4·n², 1)` de la fermeture, la moitié en troisième argument.
unsafe extern "C" fn hook_calloc(taille: usize, unite: usize, moitie: usize) -> *mut u8 {
    compter();
    let octets = taille as u64 * unite as u64;
    let mut m = MATRICE.with(|c| c.get());
    if m.prise || octets > MAX_OCTETS || moitie == 0 {
        return c_calloc(taille, unite) as *mut u8;
    }
    let besoin = (octets as usize).div_ceil(4).max(1);
    if besoin > m.cases {
        if !m.p.is_null() {
            c_free(m.p as *mut std::ffi::c_void);
        }
        let p = c_calloc(besoin, 4) as *mut u32;
        if p.is_null() {
            m.p = std::ptr::null_mut();
            m.cases = 0;
            MATRICE.with(|c| c.set(m));
            return c_calloc(taille, unite) as *mut u8;
        }
        m.p = p;
        m.cases = besoin;
    } else {
        RECUS.fetch_add(1, Ordering::Relaxed);
    }
    let (debut, fin): (usize, usize) = (rd(moitie + IDX), rd(moitie + IDX + 8));
    m.n = (fin.wrapping_sub(debut) >> 2) as u32;
    m.moitie = moitie;
    m.prise = true;
    MATRICE.with(|c| c.set(m));
    m.p as *mut u8
}

/// Le `free` de la matrice.
unsafe extern "C" fn hook_free(p: *mut u8) {
    let mut m = MATRICE.with(|c| c.get());
    if !m.prise || p != m.p as *mut u8 {
        return c_free(p as *mut std::ffi::c_void);
    }
    if effacer(&m, aretes(m.moitie), mode() == Mode::Verifier) {
        ECARTS.fetch_add(1, Ordering::Relaxed);
    }
    m.prise = false;
    MATRICE.with(|c| c.set(m));
}

/// Les sites sont-ils ceux attendus ?
unsafe fn sites_attendus(base: usize) -> Result<(), String> {
    let (a, n, e) = JEU.fermeture;
    if fnv(std::slice::from_raw_parts((base + a) as *const u8, n)) != e {
        return Err(format!("version inattendue ({a:#x}), aucun relais"));
    }
    let appel = |at: usize| -> Option<usize> {
        if EST_X86 {
            patch::cible_rel32_x86(at, std::slice::from_raw_parts(at as *const u8, 5))
        } else {
            patch::cible_branche(at, rd::<u32>(at))
        }
    };
    for (site, _) in JEU.callocs {
        if appel(base + site) != Some(base + JEU.calloc) {
            return Err(format!("appel inattendu en {site:#x}, aucun relais"));
        }
    }
    for site in JEU.frees {
        if appel(base + site) != Some(base + JEU.free) {
            return Err(format!("appel inattendu en {site:#x}, aucun relais"));
        }
    }
    Ok(())
}

/// Un relais : `avant`, puis saut absolu vers `cible`.
fn relais(avant: &[u8], cible: usize) -> Vec<u8> {
    let mut v = avant.to_vec();
    if EST_X86 {
        v.extend_from_slice(&patch::jump(cible));
    } else {
        let mots: Vec<u32> = avant.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        return patch::relais(&mots, cible);
    }
    v
}

/// Remplace l'appel en `at` par un appel au relais.
unsafe fn rediriger(at: usize, relais: &[u8]) -> Result<&'static str, String> {
    if EST_X86 {
        let page = patch::executable_near(relais, at, 1 << 30)?;
        let call = patch::rel32_x86(0xe8, at, page).ok_or("relais hors de portée")?;
        patch::write_code(at, &call)
    } else {
        let page = patch::executable_near(relais, at, 120 << 20)?;
        let mut bl = patch::branche(at, page).ok_or("relais hors de portée")?;
        bl[3] |= 0x80; // b → bl
        patch::write_code(at, &bl)
    }
}

pub unsafe fn installer(base: usize, cfg: &str) -> Result<String, String> {
    let m = mode_du_reglage(cfg);
    MODE.store(m as u8, Ordering::Relaxed);
    if m == Mode::Off {
        return Ok("delaunay_rapide=off, rien n'est posé".into());
    }
    sites_attendus(base)?;
    // Les `free` d'abord : un `calloc` relayé sans son `free` garderait la matrice prise (le vrai
    // `free` la rendrait au système et la suivante repartirait du vrai `calloc`).
    let mut methode = "";
    for site in JEU.frees {
        methode = rediriger(base + site, &relais(&[], hook_free as *const () as usize))?;
    }
    for (site, avant) in JEU.callocs {
        rediriger(base + site, &relais(avant, hook_calloc as *const () as usize))?;
    }
    Ok(format!("matrice d'adjacence réemployée ({:#x}), mode {m:?} ({methode})", JEU.fermeture.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gamecore() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home)
            .join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/MacOS/GameCore_XP2.dll");
        std::fs::read(p).ok()
    }

    #[test]
    fn reglage() {
        assert_eq!(mode_du_reglage(""), Mode::On);
        assert_eq!(mode_du_reglage("delaunay_rapide=verifier"), Mode::Verifier);
        assert_eq!(mode_du_reglage("delaunay_rapide=verifier\ndelaunay_rapide=off\n"), Mode::Off);
    }

    /// La remise à zéro par les arêtes rend la matrice nulle, comme un `calloc` neuf, sur des
    /// moitiés tirées au hasard (doublons, boucles, index hors de la moitié).
    #[test]
    fn effacer_par_les_aretes() {
        let mut graine = 0x9e37_79b9_7f4a_7c15u64;
        let mut hasard = move |n: u32| {
            graine ^= graine << 13;
            graine ^= graine >> 7;
            graine ^= graine << 17;
            (graine % n as u64) as u32
        };
        let mut tampon = vec![0u32; 64 * 64 + 100];
        for _ in 0..3000 {
            let n = hasard(64);
            let aretes: Vec<[u32; 2]> = (0..hasard(200)).map(|_| [hasard(n + 3), hasard(n + 3)]).collect();
            // Le remplissage de l'originale.
            for i in cases_ecrites(&aretes, n) {
                if let Some(c) = tampon.get_mut(i) {
                    *c = 1;
                }
            }
            let m = Matrice { p: tampon.as_mut_ptr(), cases: tampon.len(), prise: true, moitie: 0, n };
            assert!(!unsafe { effacer(&m, &aretes, true) }, "n {n}, arêtes {aretes:?}");
            assert!(tampon.iter().all(|&c| c == 0));
        }
        // Une case écrite hors des arêtes : vue par `verifier`, et effacée.
        tampon[5] = 1;
        let m = Matrice { p: tampon.as_mut_ptr(), cases: tampon.len(), prise: true, moitie: 0, n: 10 };
        assert!(unsafe { effacer(&m, &[], true) });
        assert!(tampon.iter().all(|&c| c == 0));
    }

    #[test]
    fn index_sur_32_bits() {
        let i: Vec<usize> = cases_ecrites(&[[0x1_0000, 0x10], [3, 4]], 0x1_0000).collect();
        assert_eq!(i, vec![0x10, 3 * 0x1_0000 + 4], "a·n + b tronqué à 32 bits, comme madd w / imul r32");
    }

    #[test]
    fn sites_arm64() {
        let Some(b) = gamecore() else { return };
        let t = super::super::macho::tranche_arm64(&b).expect("tranche arm64");
        let (a, n, e) = ARM.fermeture;
        assert_eq!(fnv(&t[a..a + n]), e);
        let mot = |a: usize| u32::from_le_bytes(t[a..a + 4].try_into().unwrap());
        for (site, _) in ARM.callocs {
            assert_eq!(patch::cible_branche(site, mot(site)), Some(ARM.calloc));
            assert_eq!(mot(site) >> 26, 0x25, "bl");
        }
        for site in ARM.frees {
            assert_eq!(patch::cible_branche(site, mot(site)), Some(ARM.free));
        }
        let mots = [
            (0x839fa8, 0xa940_a297, "ldp x23, x8, [x20, #0x8] : index de la moitié droite"),
            (0x839fb4, 0x9bb8_7f08, "umull x8, w24, w24"),
            (0x839fc4, 0xa942_a289, "ldp x9, x8, [x20, #0x28] : arêtes"),
            (0x839fe0, 0x1b18_2d4a, "madd w10, w10, w24, w11"),
            (0x839fe4, 0xb82a_5816, "str w22, [x0, w10, uxtw #2]"),
            (0x83a478, 0xa940_a2b8, "ldp x24, x8, [x21, #0x8] : index de la moitié gauche"),
            (0x83a484, 0x9bb9_7f28, "umull x8, w25, w25"),
            (0x83a494, 0xa942_a2a9, "ldp x9, x8, [x21, #0x28] : arêtes"),
            (0x83a4b0, 0x1b19_2d4a, "madd w10, w10, w25, w11"),
            (0x83a4b4, 0xb82a_5816, "str w22, [x0, w10, uxtw #2]"),
        ];
        for (a, m, quoi) in mots {
            assert_eq!(mot(a), m, "{quoi}");
        }
        // Entre chaque calloc et son free : aucun autre appel, une seule écriture dans la matrice.
        for ((c, _), f) in ARM.callocs.iter().zip(ARM.frees) {
            let entre: Vec<u32> = (c + 4..f).step_by(4).map(mot).collect();
            assert!(!entre.iter().any(|m| m >> 26 == 0x25 || m & 0xffff_fc1f == 0xd63f_0000), "appel entre {c:#x} et {f:#x}");
            let ecritures = (c + 4..f).step_by(4).filter(|&a| mot(a) & 0xffe0_0c00 == 0xb820_0800).count();
            assert_eq!(ecritures, 1, "écritures dans la matrice entre {c:#x} et {f:#x}");
        }
        // Les relais.
        assert_eq!(&ARM.callocs[0].1[..], &0xaa14_03e2u32.to_le_bytes(), "mov x2, x20");
        assert_eq!(&ARM.callocs[1].1[..], &0xaa15_03e2u32.to_le_bytes(), "mov x2, x21");
    }

    #[test]
    fn sites_x86_64() {
        let Some(b) = gamecore() else { return };
        let t = super::super::spectateurs::tranche_x86_64(&b).expect("tranche x86_64");
        let (a, n, e) = X86.fermeture;
        assert_eq!(fnv(&t[a..a + n]), e);
        for (site, _) in X86.callocs {
            assert_eq!(patch::cible_rel32_x86(site, &t[site..site + 5]), Some(X86.calloc));
        }
        for site in X86.frees {
            assert_eq!(patch::cible_rel32_x86(site, &t[site..site + 5]), Some(X86.free));
            assert_eq!(&t[site - 3..site], &[0x48, 0x89, 0xc7], "mov rdi, rax : la matrice");
        }
        // r14 : la moitié, chargée avant le calloc (droite [rbp-0x40], gauche [rbp-0x50]).
        assert_eq!(&t[0x8169df..0x8169e3], &[0x4c, 0x8b, 0x75, 0xc0]);
        assert_eq!(&t[0x816f81..0x816f85], &[0x4c, 0x8b, 0x75, 0xb0]);
        // Remplissage : mov edi, [rcx+8*rsi] ; imul edi, n ; add edi, [rcx+8*rsi+4] ; mov [rax+4*rdi], 1.
        assert_eq!(&t[0x816a40..0x816a52], &[0x8b, 0x3c, 0xf1, 0x41, 0x0f, 0xaf, 0xfe, 0x03, 0x7c, 0xf1, 0x04, 0xc7, 0x04, 0xb8, 1, 0, 0, 0]);
        assert_eq!(&t[0x816fe0..0x816ff2], &[0x8b, 0x3c, 0xf1, 0x41, 0x0f, 0xaf, 0xff, 0x03, 0x7c, 0xf1, 0x04, 0xc7, 0x04, 0xb8, 1, 0, 0, 0]);
        // Arêtes en +0x28/+0x30 de la moitié (r14).
        assert_eq!(&t[0x816a15..0x816a1d], &[0x49, 0x8b, 0x4e, 0x28, 0x49, 0x8b, 0x56, 0x30]);
        assert_eq!(&t[0x816fb7..0x816fbf], &[0x49, 0x8b, 0x4e, 0x28, 0x49, 0x8b, 0x56, 0x30]);
        // Entre chaque calloc et son free, relu au désassemblage (816a15..816c70, 816fb7..817230) :
        // aucun `call`, aucune écriture hors de la pile et du remplissage.
        assert_eq!(&X86.callocs[0].1[..], &[0x4c, 0x89, 0xf2], "mov rdx, r14");
    }
}
