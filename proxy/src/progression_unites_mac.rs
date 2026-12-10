//! Progression négative après la conversion d'une unité en son amélioration (BGE-FB6F10), sous
//! macOS : le pendant de progression_unites.rs (voir son en-tête). Correctif POL. Reconnaissance de
//! la conversion commune avec Windows (progression_unites_regle.rs).
//!
//! Retrouvé dans GameCore_XP2 arm64 (Civ6 Aspyr 1.4.6), adresses relatives à l'image : la conversion
//! (`str` de la progression de la nouvelle unité, puis `sub` sur l'ancienne) n'apparaît qu'une fois
//! dans le binaire, dans `0x2ab988(file, élément, sortie)`, seule appelée par l'aiguillage du tour
//! de production sur le genre de l'élément (`0x2aa438`, genre 0 : unité). Même déroulé que
//! `180105850` : genre en `élément+0x2c` (Windows `+0x30`), index d'unité en `+0xc` (`+0x10`),
//! -1 : saut à `0x2a9700` ; progression relue (`0x2aba00`), unité formable (`0x2acecc`), sinon
//! amélioration (`0xaf3a6c`), formable elle aussi, élément remplacé (`0x2a9700`, `0x2b69bc`), puis :
//!
//! ```text
//! 2abdcc  str w25, [x8, x27, lsl #2]   ; progression[nouvelle] = progression[ancienne] + ajout
//! 2abddc  sub w10, w10, w25            ; progression[ancienne] -= ce total
//! 2abde0  str w10, [x8, x9]
//! ```
//!
//! `sortie[1]` reçoit la progression de la nouvelle (`0x2abe28`) ; chemin ordinaire : `add` en
//! `0x2abc94`, `sortie[1]` relu au même index (`0x2abcb4`). Tableau des progressions en `file+0x230`
//! et ville en `file+0x1e8`, comme sous Windows ; propriétaire en `ville+0xe0` (Windows `+0xd8`).
//!
//! En x86_64 (Rosetta, Mac Intel), compilation à part, même structure : `0x2911f0`, seule appelée
//! par `0x28f9b2`, mêmes offsets ; conversion en `0x2916cc` (`mov [rax+rcx*4], edx`) et `0x2916d9`
//! (`sub [rax+r13*4], edx`), `sortie[1]` en `0x29172c` ; chemin ordinaire `add` en `0x29148a` et
//! `sortie[1]` en `0x2914af`. Le prologue (`push`, puis `sub rsp, 0x88`) fait 20 octets, sans adresse
//! relative : de quoi loger le `jmp [rip+0]`. Les deux empreintes couvrent la fonction entière.

// Les relevés de l'autre architecture ne servent qu'aux tests qui lisent le jeu installé.
#![allow(dead_code)]

use super::journal::log;
use super::progression_unites_regle::{corrigee, lisible};
use super::{patch, pol};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fonction {
    adresse: usize,
    taille: usize,
    /// FNV-1a 64 du corps entier : offsets et appels de cette version du jeu.
    empreinte: u64,
    /// Octets recopiés dans le trampoline, sans adresse relative.
    prologue: usize,
}

/// `sub sp` et trois `stp`.
const AJOUT: Fonction = Fonction { adresse: 0x2ab988, taille: 0x5c0, empreinte: 0xe42e_5436_d01f_a33b, prologue: 16 };
/// `push rbp` / `mov rbp, rsp` / `push r15`…`push rbx` / `sub rsp, 0x88`.
const X86_AJOUT: Fonction = Fonction { adresse: 0x2911f0, taille: 0x690, empreinte: 0x6460_1d11_8f22_ee75, prologue: 20 };

/// File de production : tableau des progressions d'unités (pointeur vers des i32 en 24.8), ville.
const F_PROGRESSIONS: usize = 0x230;
const F_VILLE: usize = 0x1e8;
/// Ville : propriétaire (i32).
const V_PROPRIETAIRE: usize = 0xe0;
/// Élément de file : genre (0 : unité) et index d'unité (-1 : aucun).
const E_GENRE: usize = 0x2c;
const E_UNITE: usize = 0xc;

static TRAMP: AtomicUsize = AtomicUsize::new(0);

unsafe fn rd<T: Copy>(addr: usize) -> T {
    std::ptr::read_unaligned(addr as *const T)
}

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

unsafe fn proprietaire(file: usize) -> i32 {
    let ville: usize = rd(file + F_VILLE);
    if ville == 0 { -1 } else { rd(ville + V_PROPRIETAIRE) }
}

unsafe extern "C" fn hook(file: usize, element: usize, sortie: *mut i32) {
    let original: unsafe extern "C" fn(usize, usize, *mut i32) = std::mem::transmute(TRAMP.load(Ordering::Relaxed));
    if file == 0 || element == 0 || sortie.is_null() || !pol::actifs() {
        return original(file, element, sortie);
    }
    let index: i32 = rd(element + E_UNITE);
    let tableau: usize = rd(file + F_PROGRESSIONS);
    if rd::<i32>(element + E_GENRE) != 0 || index < 0 || tableau == 0 {
        return original(file, element, sortie);
    }
    // L'élément peut être remplacé par l'appel : son index est lu avant.
    let entree = (tableau + 4 * index as usize) as *mut i32;
    let mut avant = *entree;
    if avant < 0 {
        log(&format!(
            "progression des unités : joueur {}, unité {index} : progression négative {:.1} remise à 0 avant la production",
            proprietaire(file),
            lisible(avant)
        ));
        *entree = 0;
        avant = 0;
    }
    original(file, element, sortie);
    let tableau: usize = rd(file + F_PROGRESSIONS);
    if tableau == 0 {
        return;
    }
    let entree = (tableau + 4 * index as usize) as *mut i32;
    let (apres, produite) = (*entree, *sortie.add(1));
    if let Some(v) = corrigee(avant, apres, produite) {
        *entree = v;
        log(&format!(
            "progression des unités : joueur {}, unité {index} améliorée en file : {:.1} laissé dessus remis à 0 (amélioration à {:.1})",
            proprietaire(file),
            lisible(apres),
            lisible(produite)
        ));
    }
}

pub unsafe fn installer(base: usize) -> Result<String, String> {
    #[cfg(target_arch = "aarch64")]
    let f = AJOUT;
    #[cfg(target_arch = "x86_64")]
    let f = X86_AJOUT;
    if fnv(std::slice::from_raw_parts((base + f.adresse) as *const u8, f.taille)) != f.empreinte {
        return Err(format!("version inattendue (ajout de production en {:#x}), aucun détour", f.adresse));
    }
    // Le trampoline est publié avant que le saut ne soit écrit.
    let methode = patch::hook_with_trampoline_publie(base + f.adresse, f.prologue, hook as *const () as usize, &TRAMP)?;
    Ok(format!("pas de progression négative laissée sur une unité améliorée en file ({methode})"))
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

    /// Mots arm64 relus dans la fonction : (adresse, mot, ce qu'il montre).
    const MOTS: &[(usize, u32, &str)] = &[
        (0x2ab9a8, 0xb940_2c28, "ldr w8, [x1, #0x2c] : genre de l'élément"),
        (0x2ab9d8, 0xb980_0c37, "ldrsw x23, [x1, #0xc] : index d'unité"),
        (0x2ab9f0, 0xf940_f668, "ldr x8, [x19, #0x1e8] : ville"),
        (0x2ab9f4, 0xb980_e108, "ldrsw x8, [x8, #0xe0] : propriétaire"),
        (0x2aba00, 0xf941_1a68, "ldr x8, [x19, #0x230] : progressions"),
        (0x2abc94, 0x0b08_0168, "add w8, w11, w8 : chemin ordinaire"),
        (0x2abc98, 0xb82a_6928, "str w8, [x9, x10]"),
        (0x2abcb0, 0xb877_7908, "ldr w8, [x8, x23, lsl #2] : relu au même index"),
        (0x2abcb4, 0xb900_06a8, "str w8, [x21, #0x4] : sortie[1]"),
        (0x2abdcc, 0xb83b_7919, "str w25, [x8, x27, lsl #2] : progression de la nouvelle"),
        (0x2abddc, 0x4b19_014a, "sub w10, w10, w25 : le défaut"),
        (0x2abde0, 0xb829_690a, "str w10, [x8, x9]"),
        (0x2abe24, 0xb87b_7908, "ldr w8, [x8, x27, lsl #2] : progression de la nouvelle"),
        (0x2abe28, 0xb900_06a8, "str w8, [x21, #0x4] : sortie[1]"),
    ];

    /// Octets x86_64 relus dans la fonction.
    const X86_OCTETS: &[(usize, &[u8], &str)] = &[
        (0x291204, &[0x83, 0x7e, 0x2c, 0x00], "cmp dword [rsi+0x2c], 0 : genre de l'élément"),
        (0x291222, &[0x4c, 0x63, 0x6e, 0x0c], "movsxd r13, [rsi+0xc] : index d'unité"),
        (0x291483, &[0x48, 0x8b, 0x83, 0x30, 0x02, 0, 0, 0x42, 0x01, 0x0c, 0xa8], "add [rax+r13*4], ecx : chemin ordinaire"),
        (0x2914a4, &[0x48, 0x8b, 0x83, 0x30, 0x02, 0, 0, 0x42, 0x8b, 0x04, 0xa8, 0x41, 0x89, 0x47, 0x04], "sortie[1] relu au même index"),
        (0x2916c1, &[0x48, 0x8b, 0x83, 0x30, 0x02, 0, 0], "mov rax, [rbx+0x230]"),
        (0x2916cc, &[0x89, 0x14, 0x88], "mov [rax+rcx*4], edx : progression de la nouvelle"),
        (0x2916d9, &[0x42, 0x29, 0x14, 0xa8], "sub [rax+r13*4], edx : le défaut"),
        (0x29171e, &[0x48, 0x8b, 0x83, 0x30, 0x02, 0, 0, 0x48, 0x8b, 0x4d, 0xc8, 0x8b, 0x04, 0x88, 0x41, 0x89, 0x47, 0x04], "sortie[1] = progression de la nouvelle"),
    ];

    #[test]
    fn fonction_du_jeu_arm64() {
        let Some(b) = gamecore() else { return };
        let t = super::super::macho::tranche_arm64(&b).expect("tranche arm64");
        let f = AJOUT;
        let e = fnv(&t[f.adresse..f.adresse + f.taille]);
        assert_eq!(e, f.empreinte, "empreinte {e:#x}");
        let mot = |a: usize| u32::from_le_bytes(t[a..a + 4].try_into().unwrap());
        // Prologue sans adresse relative : sub sp / stp (pas d'adrp, adr, b, bl, ldr littéral).
        for k in 0..f.prologue / 4 {
            let m = mot(f.adresse + 4 * k);
            let relatif = m & 0x9f00_0000 == 0x9000_0000 || m & 0x9f00_0000 == 0x1000_0000 || m & 0x7c00_0000 == 0x1400_0000 || m & 0x3b00_0000 == 0x1800_0000;
            assert!(!relatif, "instruction relative en +{}", 4 * k);
        }
        assert!(f.prologue >= patch::jump(0).len());
        for &(a, m, quoi) in MOTS {
            assert_eq!(mot(a), m, "{quoi}");
        }
        // Une seule appelante : l'aiguillage du tour de production.
        const TEXTE: (usize, usize) = (0xcb8, 0xfc93a8);
        let appels: Vec<usize> = (TEXTE.0 / 4..TEXTE.1 / 4)
            .map(|i| 4 * i)
            .filter(|&a| mot(a) & 0x7c00_0000 == 0x1400_0000 && patch::cible_branche(a, mot(a)) == Some(f.adresse))
            .collect();
        assert_eq!(appels, vec![0x2aa438]);
    }

    #[test]
    fn fonction_du_jeu_x86_64() {
        let Some(b) = gamecore() else { return };
        let t = super::super::spectateurs::tranche_x86_64(&b).expect("tranche x86_64");
        let f = X86_AJOUT;
        let e = fnv(&t[f.adresse..f.adresse + f.taille]);
        assert_eq!(e, f.empreinte, "x86_64 : empreinte {e:#x}");
        let prologue = [0x55, 0x48, 0x89, 0xe5, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x53, 0x48, 0x81, 0xec, 0x88, 0, 0, 0];
        assert_eq!(&t[f.adresse..f.adresse + f.prologue], &prologue[..]);
        assert!(f.prologue >= 14, "prologue plus court que le saut");
        for &(a, o, quoi) in X86_OCTETS {
            assert_eq!(&t[a..a + o.len()], o, "{quoi}");
        }
        const TEXTE_X86: (usize, usize) = (0x1020, 0x1019ead);
        let appels: Vec<usize> = (TEXTE_X86.0..TEXTE_X86.1 - 5)
            .filter(|&a| matches!(t[a], 0xe8 | 0xe9) && patch::cible_rel32_x86(a, &t[a..a + 5]) == Some(f.adresse))
            .collect();
        assert_eq!(appels, vec![0x28f9b2]);
    }
}
