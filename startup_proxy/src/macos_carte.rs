//! Minimap et caméra sur la carte entière dès le début, sous macOS : le pendant de
//! proxy/src/carte.rs (voir son en-tête et minimap/README.md). Même réglage
//! `ui_carte_entiere=on|off` (on par défaut), mêmes lignes de journal.
//!
//! Relevé dans Civ6_Exe_Child (Civ6 Aspyr 1.4.6), adresses de l'exe (base `0x100000000`). Le
//! calcul des bornes de la vue (Windows `14007c1b0`) finit par la même comparaison :
//! `(largeur de la carte − largeur calculée) × 1/64 < 10.0`, l'AABB de la carte étant en
//! `vue + 0x4d0` / `vue + 0x4dc` (Windows `+0x2c0` / `+0x2cc`). Le compilateur du Mac en fait un
//! drapeau, combiné à « rien n'est révélé » ; on le force à vrai :
//!
//! | | arm64 | x86_64 |
//! |---|---|---|
//! | fonction | `0x10138dffc` (`0x618` octets) | `0x1014349a0` (`0x730`) |
//! | site | `0x10138e550` : `cset w8, mi` → `mov w8, #1` | `0x101435015` : `cmovbe ebx, eax` → `nop` (`ebx` vaut 1) |
//!
//! Empreinte de la fonction entière vérifiée avant d'écrire. Local, sans effet sur les autres.

use super::journal::log;
use super::options::lire;
use super::{macho, patch};

struct Exe {
    fonction: usize,
    taille: usize,
    empreinte: u64,
    site: usize,
    original: &'static [u8],
    corrige: &'static [u8],
}

const ARM: Exe = Exe {
    fonction: 0x1_0138_dffc,
    taille: 0x618,
    empreinte: 0xc4ff_17a5_6520_9c6f,
    site: 0x1_0138_e550,
    // cset w8, mi → mov w8, #1
    original: &[0xe8, 0x57, 0x9f, 0x1a],
    corrige: &[0x28, 0x00, 0x80, 0x52],
};

const X86: Exe = Exe {
    fonction: 0x1_0143_49a0,
    taille: 0x730,
    empreinte: 0xcfa2_90db_72ed_c0d1,
    site: 0x1_0143_5015,
    // cmovbe ebx, eax → nop dword [rax]
    original: &[0x0f, 0x46, 0xd8],
    corrige: &[0x0f, 0x1f, 0x00],
};

const EXE: Exe = if cfg!(target_arch = "x86_64") { X86 } else { ARM };

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// `ui_carte_entiere=on|off` (dernière occurrence), on par défaut.
pub fn demande(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("ui_carte_entiere=")).last().map_or(true, |v| v.trim() != "off")
}

pub unsafe fn installer(_mh: *const macho::MachHeader64, slide: isize) -> Result<(), String> {
    let cfg = lire().unwrap_or_default();
    if !demande(&cfg) {
        log("carte : réglage coupé (ui_carte_entiere=off), bornes d'origine");
        return Ok(());
    }
    let image = |a: usize| (a as isize + slide) as usize;
    let e = &EXE;
    let site = std::slice::from_raw_parts(image(e.site) as *const u8, e.original.len());
    if site == e.corrige {
        log(&format!("carte : minimap et caméra sur la carte entière (exe+{:#x}, déjà posé)", e.site - 0x1_0000_0000));
        return Ok(());
    }
    if fnv(std::slice::from_raw_parts(image(e.fonction) as *const u8, e.taille)) != e.empreinte {
        return Err("minimap et caméra laissées telles quelles : exe inconnu".into());
    }
    let methode = patch::write_code(image(e.site), e.corrige)?;
    log(&format!("carte : minimap et caméra sur la carte entière (exe+{:#x}, {methode})", e.site - 0x1_0000_0000));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home).join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/MacOS/Civ6_Exe_Child");
        std::fs::read(p).ok()
    }

    /// Le fichier de la tranche `cpu` et l'adresse d'exe → décalage dans la tranche.
    fn octets(b: &[u8], cpu: u32, a: usize, n: usize) -> Vec<u8> {
        let be = |o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
        let t = (0..be(4)).find_map(|i| (be(8 + 20 * i) as u32 == cpu).then(|| &b[be(16 + 20 * i)..be(16 + 20 * i) + be(20 + 20 * i)])).unwrap();
        let u32_ = |o: usize| u32::from_le_bytes(t[o..o + 4].try_into().unwrap()) as usize;
        let u64_ = |o: usize| u64::from_le_bytes(t[o..o + 8].try_into().unwrap()) as usize;
        let mut o = 32;
        for _ in 0..u32_(16) {
            if u32_(o) == 0x19 {
                let (vm, fo, fs) = (u64_(o + 24), u64_(o + 40), u64_(o + 48));
                if (vm..vm + fs).contains(&a) {
                    return t[fo + a - vm..fo + a - vm + n].to_vec();
                }
            }
            o += u32_(o + 4);
        }
        panic!("{a:#x} hors des segments");
    }

    #[test]
    fn reglage() {
        assert!(demande(""));
        assert!(!demande("ui_carte_entiere=off"));
    }

    #[test]
    fn exe_des_deux_architectures() {
        let Some(b) = exe() else { return };
        for (cpu, e) in [(0x0100_000c, &ARM), (0x0100_0007, &X86)] {
            assert_eq!(fnv(&octets(&b, cpu, e.fonction, e.taille)), e.empreinte, "{cpu:#x}");
            assert!((e.fonction..e.fonction + e.taille).contains(&e.site));
            assert_eq!(octets(&b, cpu, e.site, e.original.len()), e.original, "{cpu:#x}");
            assert_eq!(e.original.len(), e.corrige.len());
        }
        // La comparaison qui précède : × 1/64 puis 10.0 ; AABB en +0x4dc / +0x4d0.
        assert_eq!(octets(&b, 0x0100_000c, 0x1_0138_e53c, 4), 0x52a7_9008u32.to_le_bytes(), "mov w8, #0x3c800000");
        assert_eq!(octets(&b, 0x0100_000c, 0x1_0138_e548, 4), 0x1e24_9001u32.to_le_bytes(), "fmov s1, #10.0");
        assert_eq!(octets(&b, 0x0100_0007, 0x1_0143_4fd4, 9), [0xf3, 0x41, 0x0f, 0x10, 0x86, 0xdc, 0x04, 0, 0]);
    }
}
