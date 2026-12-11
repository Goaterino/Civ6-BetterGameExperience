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
//! **Ce qui est écrit.** Pour chaque différence, `diag_settle/<horodatage>_<archive>_mac.bin` et
//! `_hote.bin` à côté du journal (`taille de l'hôte` octets chacun : le flux du Mac n'est pas
//! relu au-delà), et une ligne au journal (nombre d'éléments de chaque côté, premier octet
//! différent). Au plus `MAX_PAIRES` paires par lancement.

#![allow(dead_code)]

use super::journal::{self, log};
use super::patch;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Nombre de paires de fichiers au plus, par lancement.
const MAX_PAIRES: usize = 300;

/// arm64 : la comparaison de `m_settleCities` et son appel à `Platform::memcmp`.
const COMPARE: usize = 0x720034;
const COMPARE_TAILLE: usize = 0x7f0;
const COMPARE_EMPREINTE: u64 = 0x9757_4579_f0b2_1d79;
const SITE: usize = 0x7201a8;
const MEMCMP: usize = 0xfc9fd8;

/// x86_64 : la même, compilation à part.
mod x86 {
    pub const COMPARE: usize = 0x72b320;
    pub const COMPARE_TAILLE: usize = 0x8d0;
    pub const COMPARE_EMPREINTE: u64 = 0xda8e_7838_a42b_5962;
    pub const SITE: usize = 0x72b483;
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
unsafe extern "C" fn comparer(locale: *const u8, hote: *const u8, taille: usize, variable: usize) -> i32 {
    if locale.is_null() || hote.is_null() {
        return if taille == 0 { 0 } else { 1 };
    }
    let (l, h) = (std::slice::from_raw_parts(locale, taille), std::slice::from_raw_parts(hote, taille));
    let Some(premier) = l.iter().zip(h).position(|(a, b)| a != b) else { return 0 };
    if PAIRES.fetch_add(1, Ordering::Relaxed) < MAX_PAIRES {
        let archive: usize = if variable == 0 { 0 } else { std::ptr::read_unaligned((variable + V_ARCHIVE) as *const usize) };
        let id: u64 = if archive == 0 { 0 } else { std::ptr::read_unaligned((archive + A_ID) as *const u64) };
        let quand = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        let ecrit = journal::data_dir().map(|d| d.join("diag_settle")).and_then(|d| {
            std::fs::create_dir_all(&d).ok()?;
            std::fs::write(d.join(format!("{quand}_{id}_mac.bin")), l).ok()?;
            std::fs::write(d.join(format!("{quand}_{id}_hote.bin")), h).ok()?;
            Some(())
        });
        log(&format!(
            "diag settle : archive {id} : m_settleCities diffère, {} élément(s) ici, {} chez l'hôte, {taille} octets, premier écart à l'octet {premier}{}",
            nombre(l).map_or("?".into(), |n| n.to_string()),
            nombre(h).map_or("?".into(), |n| n.to_string()),
            if ecrit.is_some() { format!(", relevé {quand}_{id}") } else { ", fichiers non écrits".into() }
        ));
    }
    1
}

/// Relais arm64 : `mov x3, x22` (la variable), puis saut vers `comparer`.
fn relais() -> Vec<u8> {
    patch::relais(&[0xaa16_03e3], comparer as *const () as usize)
}

/// Relais x86_64 : `mov rcx, r14` (la variable), puis `jmp [rip+0]` vers `cible`.
fn relais_x86(cible: usize) -> Vec<u8> {
    let mut v = vec![0x4c, 0x89, 0xf1, 0xff, 0x25, 0, 0, 0, 0];
    v.extend_from_slice(&(cible as u64).to_le_bytes());
    v
}

#[cfg(target_arch = "aarch64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    BASE.store(base, Ordering::Relaxed);
    let at = base + SITE;
    let mot = u32::from_le_bytes(octets(at, 4).try_into().unwrap());
    if fnv(octets(base + COMPARE, COMPARE_TAILLE)) != COMPARE_EMPREINTE || patch::cible_branche(at, mot) != Some(base + MEMCMP) {
        return Err(format!("version inattendue en {COMPARE:#x}, rien de posé"));
    }
    let page = patch::executable_near(&relais(), at, 120 << 20)?;
    let mut bl = patch::branche(at, page).ok_or("relais hors de portée, rien de posé")?;
    bl[3] |= 0x80; // b → bl
    let methode = patch::write_code(at, &bl)?;
    Ok(format!("m_settleCities de l'hôte et du Mac relevés quand ils diffèrent, dans diag_settle (appel redirigé en {SITE:#x}, {methode})"))
}

#[cfg(target_arch = "x86_64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    BASE.store(base, Ordering::Relaxed);
    let at = base + x86::SITE;
    if fnv(octets(base + x86::COMPARE, x86::COMPARE_TAILLE)) != x86::COMPARE_EMPREINTE
        || patch::cible_rel32_x86(at, octets(at, 5)) != Some(base + x86::MEMCMP)
    {
        return Err(format!("version inattendue en {:#x}, rien de posé", x86::COMPARE));
    }
    let page = patch::executable_near(&relais_x86(comparer as *const () as usize), at, 1 << 30)?;
    let call = patch::rel32_x86(0xe8, at, page).ok_or("relais hors de portée, rien de posé")?;
    let methode = patch::write_code(at, &call)?;
    Ok(format!("m_settleCities de l'hôte et du Mac relevés quand ils diffèrent, dans diag_settle (appel redirigé en {:#x}, {methode})", x86::SITE))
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
        let r = relais();
        assert_eq!(&r[..4], &[0xe3, 0x03, 0x16, 0xaa], "mov x3, x22");
        assert_eq!(&relais_x86(0x1122_3344_5566_7788)[..9], &[0x4c, 0x89, 0xf1, 0xff, 0x25, 0, 0, 0, 0], "mov rcx, r14 ; jmp [rip+0]");
    }

    #[test]
    fn comparaison_inchangee() {
        unsafe {
            let (a, b) = ([3u8, 0, 0, 0, 1, 2], [3u8, 0, 0, 0, 1, 2]);
            assert_eq!(comparer(a.as_ptr(), b.as_ptr(), a.len(), 0), 0);
            PAIRES.store(MAX_PAIRES, Ordering::Relaxed); // pas de fichier écrit par le test
            let c = [3u8, 0, 0, 0, 2, 1];
            assert_ne!(comparer(a.as_ptr(), c.as_ptr(), a.len(), 0), 0);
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
        assert_eq!(fnv(&t[COMPARE..COMPARE + COMPARE_TAILLE]), COMPARE_EMPREINTE);
        let mot = |a: usize| u32::from_le_bytes(t[a..a + 4].try_into().unwrap());
        assert_eq!(patch::cible_branche(SITE, mot(SITE)), Some(MEMCMP));
        assert_eq!(mot(SITE - 8), 0xaa17_03e0, "mov x0, x23 : octets du Mac");
        assert_eq!(mot(SITE - 4), 0xaa18_03e1, "mov x1, x24 : octets de l'hôte");
        assert_eq!(mot(COMPARE + 0x40), 0xaa00_03f6, "mov x22, x0 : la variable, gardée");
        let t = super::super::fin_tour::tranche_x86_64(&b).expect("tranche x86_64");
        assert_eq!(fnv(&t[x86::COMPARE..x86::COMPARE + x86::COMPARE_TAILLE]), x86::COMPARE_EMPREINTE);
        assert_eq!(patch::cible_rel32_x86(x86::SITE, &t[x86::SITE..x86::SITE + 5]), Some(x86::MEMCMP));
        assert_eq!(&t[x86::COMPARE + 0x30..x86::COMPARE + 0x33], &[0x49, 0x89, 0xfe], "mov r14, rdi : la variable, gardée");
    }
}
