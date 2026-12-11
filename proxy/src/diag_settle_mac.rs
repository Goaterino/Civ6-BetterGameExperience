//! Diagnostic de `AI::GrandStrategic::m_settleCities` sous macOS (rapport BGE-C01B3F) : relève,
//! chez un client Mac, sa valeur et celle de l'hôte quand elles diffèrent. Coupé par défaut ;
//! `diag_settle=on` dans `rollover_proxy.cfg` le pose au lancement suivant. Pas un correctif : il
//! ne change rien au jeu et ne compte pas pour les correctifs POL.
//!
//! **Pourquoi.** Avec un Mac dans la partie, l'archive `AI::GrandStrategic` de plusieurs joueurs
//! diverge chez lui à chaque contrôle de synchro, et seule la variable `m_settleCities` (sites de
//! fondation, `Types::Vector<RegionEvaluator<CitySettleSiteEvaluation, PlotEvaluation>>`) est notée
//! « Variable Out Of Sync ». Le delta de l'hôte répare, et le Mac recalcule autre chose au tour
//! suivant. Les deux valeurs montrent si c'est l'ordre des sites, les sites ou leurs scores.
//!
//! **Où.** Quand un delta de l'hôte porte la variable, le client appelle la comparaison de son
//! `FAutoVariable` (entrée 9 de sa vtable : arm64 `0x720034`, x86_64 `0x72b320`). Elle relit la
//! valeur de l'hôte, sérialise la sienne et celle de l'hôte dans deux flux mémoire, puis les compare
//! par `Platform::memcmp(locale, hôte, taille de l'hôte)`. Cet appel est redirigé vers un relais
//! qui passe aussi la variable (`x22` en arm64, `r14` en x86_64), d'où l'archive (`variable+8`) et
//! son identifiant (`archive+0x60`, `FAutoArchive::SetID`). Les octets sont ceux que le jeu envoie
//! sur le réseau : même format sur PC et Mac.
//!
//! **Variables suivies.** `m_settleCities` d'abord ; puis `m_tertiaryRegions` (et `m_primaryRegions`,
//! du même type `Types::Vector<unsigned int>`, même comparaison : arm64 `0x723cd0`, x86_64
//! `0x72f2d0`), vue diverger seule dans `AI::GrandStrategic` lors d'un essai PC + Mac. Chaque site
//! a son relais, qui passe aussi le numéro de la variable (`VARIABLES`).
//!
//! **Ce qui est écrit.** Pour chaque différence, `diag_settle/<horodatage>_<archive>_<variable>_mac.bin` et
//! `_hote.bin` à côté du journal (`taille de l'hôte` octets chacun : le flux du Mac n'est pas
//! relu au-delà), et une ligne au journal (nombre d'éléments de chaque côté, premier octet
//! différent). Au plus `MAX_PAIRES` paires par lancement.

#![allow(dead_code)]

use super::journal::{self, log};
use super::patch;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Nombre de paires de fichiers au plus, par lancement.
const MAX_PAIRES: usize = 300;

/// Une comparaison de `FAutoVariable` (entrée 9 de sa vtable) et son appel à `Platform::memcmp`,
/// la variable gardée dans `x22` (arm64) ou `r14` (x86_64).
struct Site {
    compare: usize,
    taille: usize,
    empreinte: u64,
    appel: usize,
}

/// Noms des variables suivies, dans l'ordre des sites.
const VARIABLES: [&str; 2] = ["m_settleCities", "m_regions"];

/// arm64 : `Vector<RegionEvaluator<CitySettleSiteEvaluation, PlotEvaluation>>`, puis `Vector<unsigned int>`.
const SITES: [Site; 2] = [
    Site { compare: 0x720034, taille: 0x7f0, empreinte: 0x9757_4579_f0b2_1d79, appel: 0x7201a8 },
    Site { compare: 0x723cd0, taille: 0x7dc, empreinte: 0xbf61_0ee8_7be6_054e, appel: 0x723e54 },
];
const MEMCMP: usize = 0xfc9fd8;

/// x86_64 : les mêmes, compilation à part.
mod x86 {
    pub const SITES: [super::Site; 2] = [
        super::Site { compare: 0x72b320, taille: 0x8d0, empreinte: 0xda8e_7838_a42b_5962, appel: 0x72b483 },
        super::Site { compare: 0x72f2d0, taille: 0x8b0, empreinte: 0xe15d_1c8f_f2ee_0956, appel: 0x72f433 },
    ];
    pub const MEMCMP: usize = 0x101a4cb;
}

/// `FAutoVariableBase` : son archive. `FAutoArchive` : son identifiant.
const V_ARCHIVE: usize = 0x8;
const A_ID: usize = 0x60;

static BASE: AtomicUsize = AtomicUsize::new(0);
static PAIRES: AtomicUsize = AtomicUsize::new(0);

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

unsafe fn octets(addr: usize, n: usize) -> &'static [u8] {
    std::slice::from_raw_parts(addr as *const u8, n)
}

/// `diag_settle=on` dans le fichier de réglages (dernière occurrence).
pub fn demande(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("diag_settle=")).last().map(str::trim) == Some("on")
}

/// Nombre d'éléments en tête du flux (u32, écrit avant les éléments).
fn nombre(o: &[u8]) -> Option<u32> {
    o.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

/// Remplace l'appel à `Platform::memcmp` : même résultat (seule l'égalité compte pour l'appelante),
/// et relevé des deux valeurs quand elles diffèrent.
unsafe extern "C" fn comparer(locale: *const u8, hote: *const u8, taille: usize, variable: usize, quelle: usize) -> i32 {
    if locale.is_null() || hote.is_null() {
        return if taille == 0 { 0 } else { 1 };
    }
    let (l, h) = (std::slice::from_raw_parts(locale, taille), std::slice::from_raw_parts(hote, taille));
    let Some(premier) = l.iter().zip(h).position(|(a, b)| a != b) else { return 0 };
    if PAIRES.fetch_add(1, Ordering::Relaxed) < MAX_PAIRES {
        let archive: usize = if variable == 0 { 0 } else { std::ptr::read_unaligned((variable + V_ARCHIVE) as *const usize) };
        let id: u64 = if archive == 0 { 0 } else { std::ptr::read_unaligned((archive + A_ID) as *const u64) };
        // Deux variables du même type passent par la même comparaison : leur place dans l'archive
        // (`AI::GrandStrategic`, l'archive elle-même) les distingue (`m_tertiaryRegions` : +0x210).
        let place = if archive != 0 && variable > archive { variable - archive } else { 0 };
        let nom = match (quelle, place) {
            (1, 0x210) => "m_tertiaryRegions".to_string(),
            (q, p) => format!("{}_{p:x}", VARIABLES.get(q).copied().unwrap_or("?")),
        };
        let quand = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let ecrit = journal::data_dir().map(|d| d.join("diag_settle")).and_then(|d| {
            std::fs::create_dir_all(&d).ok()?;
            std::fs::write(d.join(format!("{quand}_{id}_{nom}_mac.bin")), l).ok()?;
            std::fs::write(d.join(format!("{quand}_{id}_{nom}_hote.bin")), h).ok()?;
            Some(())
        });
        log(&format!(
            "diag settle : archive {id} : {nom} diffère, {} élément(s) ici, {} chez l'hôte, {taille} octets, premier écart à l'octet {premier}{}",
            nombre(l).map_or("?".into(), |n| n.to_string()),
            nombre(h).map_or("?".into(), |n| n.to_string()),
            if ecrit.is_some() { format!(", relevé {quand}_{id}_{nom}") } else { ", fichiers non écrits".into() }
        ));
    }
    1
}

/// Relais arm64 : `mov x3, x22` (la variable), `mov x4, #quelle`, puis saut vers `comparer`.
fn relais(quelle: usize) -> Vec<u8> {
    patch::relais(&[0xaa16_03e3, 0xd280_0004 | ((quelle as u32 & 0xffff) << 5)], comparer as *const () as usize)
}

/// Relais x86_64 : `mov rcx, r14` (la variable), `mov r8d, quelle`, puis `jmp [rip+0]` vers `cible`.
fn relais_x86(quelle: usize, cible: usize) -> Vec<u8> {
    let mut v = vec![0x4c, 0x89, 0xf1, 0x41, 0xb8];
    v.extend_from_slice(&(quelle as u32).to_le_bytes());
    v.extend_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    v.extend_from_slice(&(cible as u64).to_le_bytes());
    v
}

/// Pose les sites dont la comparaison est celle attendue ; rend ce qui est posé.
unsafe fn poser(base: usize, sites: &[Site], memcmp: usize) -> Result<String, String> {
    let mut poses = Vec::new();
    for (quelle, site) in sites.iter().enumerate() {
        let at = base + site.appel;
        let nom = VARIABLES[quelle];
        if fnv(octets(base + site.compare, site.taille)) != site.empreinte {
            log(&format!("diagnostic : {nom} : version inattendue en {:#x}, pas suivie", site.compare));
            continue;
        }
        #[cfg(target_arch = "aarch64")]
        let methode = {
            let mot = u32::from_le_bytes(octets(at, 4).try_into().unwrap());
            if patch::cible_branche(at, mot) != Some(base + memcmp) {
                log(&format!("diagnostic : {nom} : appel inattendu en {:#x}, pas suivie", site.appel));
                continue;
            }
            let page = patch::executable_near(&relais(quelle), at, 120 << 20)?;
            let mut bl = patch::branche(at, page).ok_or("relais hors de portée")?;
            bl[3] |= 0x80; // b → bl
            patch::write_code(at, &bl)?
        };
        #[cfg(target_arch = "x86_64")]
        let methode = {
            if patch::cible_rel32_x86(at, octets(at, 5)) != Some(base + memcmp) {
                log(&format!("diagnostic : {nom} : appel inattendu en {:#x}, pas suivie", site.appel));
                continue;
            }
            let page = patch::executable_near(&relais_x86(quelle, comparer as *const () as usize), at, 1 << 30)?;
            let call = patch::rel32_x86(0xe8, at, page).ok_or("relais hors de portée")?;
            patch::write_code(at, &call)?
        };
        poses.push(format!("{nom} ({:#x}, {methode})", site.appel));
    }
    if poses.is_empty() {
        return Err("version inattendue, rien de posé".into());
    }
    Ok(format!("valeurs de l'hôte et du Mac relevées quand elles diffèrent, dans diag_settle : {}", poses.join(", ")))
}

#[cfg(target_arch = "aarch64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    BASE.store(base, Ordering::Relaxed);
    poser(base, &SITES, MEMCMP)
}

#[cfg(target_arch = "x86_64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    BASE.store(base, Ordering::Relaxed);
    poser(base, &x86::SITES, x86::MEMCMP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reglage() {
        assert!(!demande(""));
        assert!(demande("diag_settle=on\n"));
        assert!(!demande("diag_settle=on\ndiag_settle=off\n"));
    }

    #[test]
    fn relais_encodes() {
        let r = relais(1);
        assert_eq!(&r[..8], &[0xe3, 0x03, 0x16, 0xaa, 0x24, 0x00, 0x80, 0xd2], "mov x3, x22 ; mov x4, #1");
        assert_eq!(&relais_x86(1, 0x1122_3344_5566_7788)[..15], &[0x4c, 0x89, 0xf1, 0x41, 0xb8, 1, 0, 0, 0, 0xff, 0x25, 0, 0, 0, 0], "mov rcx, r14 ; mov r8d, 1 ; jmp [rip+0]");
    }

    #[test]
    fn comparaison_inchangee() {
        unsafe {
            let (a, b) = ([3u8, 0, 0, 0, 1, 2], [3u8, 0, 0, 0, 1, 2]);
            assert_eq!(comparer(a.as_ptr(), b.as_ptr(), a.len(), 0, 0), 0);
            PAIRES.store(MAX_PAIRES, Ordering::Relaxed); // pas de fichier écrit par le test
            let c = [3u8, 0, 0, 0, 2, 1];
            assert_ne!(comparer(a.as_ptr(), c.as_ptr(), a.len(), 0, 1), 0);
        }
    }

    fn gamecore() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home)
            .join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/MacOS/GameCore_XP2.dll");
        std::fs::read(p).ok()
    }

    /// Le jeu installé : empreintes, appel à `memcmp`, et registres relus par les relais.
    #[test]
    fn site_du_jeu() {
        let Some(b) = gamecore() else { return };
        let t = super::super::macho::tranche_arm64(&b).expect("tranche arm64");
        let mot = |a: usize| u32::from_le_bytes(t[a..a + 4].try_into().unwrap());
        for s in &SITES {
            assert_eq!(fnv(&t[s.compare..s.compare + s.taille]), s.empreinte, "{:#x}", s.compare);
            assert_eq!(patch::cible_branche(s.appel, mot(s.appel)), Some(MEMCMP));
            assert_eq!(mot(s.appel - 8), 0xaa17_03e0, "mov x0, x23 : octets du Mac");
            assert_eq!(mot(s.appel - 4), 0xaa18_03e1, "mov x1, x24 : octets de l'hôte");
            assert_eq!(mot(s.compare + 0x40), 0xaa00_03f6, "mov x22, x0 : la variable, gardée");
        }
        let t = super::super::fin_tour::tranche_x86_64(&b).expect("tranche x86_64");
        for s in &x86::SITES {
            assert_eq!(fnv(&t[s.compare..s.compare + s.taille]), s.empreinte, "{:#x}", s.compare);
            assert_eq!(patch::cible_rel32_x86(s.appel, &t[s.appel..s.appel + 5]), Some(x86::MEMCMP));
            assert_eq!(&t[s.compare + 0x30..s.compare + 0x33], &[0x49, 0x89, 0xfe], "mov r14, rdi : la variable, gardée");
        }
    }
}
