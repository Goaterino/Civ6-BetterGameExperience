//! Science et culture en excédent du joueur local sous macOS, le pendant d'avancement.rs : lues
//! pour le compteur « x/y (+z) » de la technologie et du dogme en cours (`ui_avancement.lua`, posé
//! par le chargeur, startup_proxy/src/macos_ui.rs). Lecture seule, rien n'est modifié dans le jeu.
//!
//! Relevé sur Civ6 Aspyr 1.4.6 (GameCore_XP2), même chemin que sous Windows :
//! - gestionnaire des joueurs : pointeur global lu par les accesseurs du Lua de jeu
//!   (arm64 `0x9eba90` → `[0x1394118]`, x86_64 `0x9e4ed0` → `[0x13e00e0]`) ; pointeurs de joueurs
//!   en `+0x20`, table de validité en `+0x2b48` (i32, -1 si absent), comme `lGetTechs` ;
//! - `PlayerTechs` en `joueur + 0x720` (`lGetTechs`, arm64 `0x7cd00c`, x86_64 `0x7c1010`),
//!   `PlayerCulture` en `joueur + 0x6f8` (`lGetCulture`, arm64 `0x7cd2fc`, x86_64 `0x7c1310`) ;
//!   Windows : `0x718` et `0x6f0` ;
//! - champs sérialisés `{vtable, propriétaire, valeur 24.8}` : `m_xResearchOverflow` en
//!   `PlayerTechs + 0x100` (constructeur arm64 `0xa37488`, x86_64 vers `0xa35a7f`),
//!   `m_xCulturalOverflow` en `PlayerCulture + 0x428` (arm64 `0x8d66a0`, x86_64 vers `0x8bd886`).
//!   Windows : `+0xf8` et `+0x420`. Les deux champs n'ont pas la même vtable ici (Windows les
//!   confond) : chacun est contrôlé avec la sienne.
//!
//! Les octets des accesseurs et des constructeurs sont vérifiés au chargement ; à chaque lecture, le
//! champ doit porter sa vtable et pointer vers son objet. Sinon, rien n'est rendu.

use super::journal::log;
use std::sync::atomic::{AtomicUsize, Ordering};

static BASE: AtomicUsize = AtomicUsize::new(0);

const J_POINTEURS: usize = 0x20;
const J_VALIDES: usize = 0x2b48;
const J_MAX: i32 = 0x41;
const JOUEUR_TECHS: usize = 0x720;
const JOUEUR_CULTURE: usize = 0x6f8;
const TECHS_EXCEDENT: usize = 0x100;
const CULTURE_EXCEDENT: usize = 0x428;

struct Releve {
    /// Pointeur global du gestionnaire des joueurs.
    gestion: usize,
    /// Vtables des champs `m_xResearchOverflow` et `m_xCulturalOverflow`.
    vt_techs: usize,
    vt_culture: usize,
    /// Octets attendus : (adresse, octets).
    octets: [(usize, &'static [u8]); 5],
}

#[cfg(target_arch = "aarch64")]
const R: Releve = Releve {
    gestion: 0x1394118,
    vt_techs: 0x12f3978,
    vt_culture: 0x12ea980,
    octets: [
        // adrp x8, 0x1394000 ; ldr x0, [x8, #0x118] ; ret
        (0x9eba90, &[0x48, 0x4d, 0x00, 0xb0, 0x00, 0x8d, 0x40, 0xf9, 0xc0, 0x03, 0x5f, 0xd6]),
        // ldr x1, [x8, #0x720] (lGetTechs) ; ldr x1, [x8, #0x6f8] (lGetCulture)
        (0x7cd0a0, &[0x01, 0x91, 0x43, 0xf9]),
        (0x7cd390, &[0x01, 0x7d, 0x43, 0xf9]),
        // adrp+add de la vtable, +0x10, stp x8, x19, [x19, #0x100]
        (0xa376fc, &[0xf8, 0x45, 0x00, 0x90, 0x18, 0xa3, 0x25, 0x91, 0x08, 0x43, 0x00, 0x91, 0x68, 0x4e, 0x10, 0xa9]),
        // adrp+add de la vtable, +0x10, str x8, [x19, #0x428]
        (0x8d7780, &[0x97, 0x50, 0x00, 0xf0, 0xf7, 0xc2, 0x25, 0x91, 0xe8, 0x42, 0x00, 0x91, 0x68, 0x16, 0x02, 0xf9]),
    ],
};

#[cfg(target_arch = "x86_64")]
const R: Releve = Releve {
    gestion: 0x13e00e0,
    vt_techs: 0x13412d8,
    vt_culture: 0x13382e0,
    octets: [
        // push rbp ; mov rbp,rsp ; mov rax,[rip+…] (0x13e00e0) ; pop rbp ; ret
        (0x9e4ed0, &[0x55, 0x48, 0x89, 0xe5, 0x48, 0x8b, 0x05, 0x05, 0xb2, 0x9f, 0x00, 0x5d, 0xc3]),
        // mov rsi,[rax+0x720] (lGetTechs) ; mov rsi,[rax+0x6f8] (lGetCulture)
        (0x7c109e, &[0x48, 0x8b, 0xb0, 0x20, 0x07, 0x00, 0x00]),
        (0x7c139e, &[0x48, 0x8b, 0xb0, 0xf8, 0x06, 0x00, 0x00]),
        // lea r14,[rip+…] (vtable) ; add r14,0x10 ; mov [rbx+…],r14
        (0xa35aac, &[0x4c, 0x8d, 0x35, 0x15, 0xb8, 0x90, 0x00, 0x49, 0x83, 0xc6, 0x10, 0x4c, 0x89, 0xb3]),
        (0x8bd8b6, &[0x4c, 0x8d, 0x35, 0x13, 0xaa, 0xa7, 0x00, 0x49, 0x83, 0xc6, 0x10, 0x4c, 0x89, 0xb3]),
    ],
};

unsafe fn rd<T: Copy>(addr: usize) -> T {
    std::ptr::read(addr as *const T)
}

/// Valeur d'un champ 24.8 sérialisé de `objet` en `champ`, si sa vtable est `vtable` et son
/// propriétaire `objet`.
unsafe fn champ_fixe(objet: usize, champ: usize, vtable: usize) -> Option<i32> {
    if objet == 0 || rd::<usize>(objet + champ) != vtable || rd::<usize>(objet + champ + 8) != objet {
        return None;
    }
    Some(rd::<i32>(objet + champ + 0x10))
}

/// Excédent du joueur, en points : science (`culture` faux) ou culture.
unsafe fn excedent(joueur: i32, culture: bool) -> Option<f64> {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 || !(0..J_MAX).contains(&joueur) {
        return None;
    }
    let gestion = rd::<usize>(base + R.gestion);
    if gestion == 0 {
        return None;
    }
    let valides = rd::<usize>(gestion + J_VALIDES);
    if valides == 0 || rd::<i32>(valides + joueur as usize * 4) == -1 {
        return None;
    }
    let pointeurs = rd::<usize>(gestion + J_POINTEURS);
    let p = if pointeurs == 0 { 0 } else { rd::<usize>(pointeurs + joueur as usize * 8) };
    if p == 0 {
        return None;
    }
    let (objet, champ, vtable) = if culture {
        (rd::<usize>(p + JOUEUR_CULTURE), CULTURE_EXCEDENT, base + R.vt_culture)
    } else {
        (rd::<usize>(p + JOUEUR_TECHS), TECHS_EXCEDENT, base + R.vt_techs)
    };
    champ_fixe(objet, champ, vtable).map(|v| v as f64 / 256.0)
}

/// Lu par le chargeur (`Civ6Proxy_MacExcedent`) : 1 et l'excédent dans `*sortie`, 0 si rien n'est
/// lisible (version inattendue, joueur absent, partie pas commencée).
#[no_mangle]
pub unsafe extern "C" fn BgdExcedent(joueur: i32, culture: i32, sortie: *mut f64) -> i32 {
    if sortie.is_null() {
        return 0;
    }
    match excedent(joueur, culture == 1) {
        Some(v) => {
            *sortie = v;
            1
        }
        None => 0,
    }
}

/// Vérifie la version ; rien n'est modifié.
pub unsafe fn installer(base: usize) -> Result<String, String> {
    for (adresse, octets) in R.octets {
        if std::slice::from_raw_parts((base + adresse) as *const u8, octets.len()) != octets {
            return Err(format!("version inattendue en {adresse:#x}, excédents de science et de culture non lus"));
        }
    }
    BASE.store(base, Ordering::Relaxed);
    log("avancement : excédents de science et de culture lisibles (BgdExcedent)");
    Ok("excédents de science et de culture lisibles".into())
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
    fn champ_controle() {
        unsafe {
            let mut objet = [0usize; 8];
            let o = objet.as_mut_ptr();
            let p = o as usize;
            *o.add(2) = 0x1234;
            *o.add(3) = p;
            *o.add(4) = (40 * 256 + 64) as usize;
            assert_eq!(champ_fixe(p, 0x10, 0x1234), Some(40 * 256 + 64));
            assert_eq!(champ_fixe(p, 0x10, 0x9999), None, "autre vtable");
            *o.add(3) = p + 8;
            assert_eq!(champ_fixe(p, 0x10, 0x1234), None, "autre propriétaire");
            assert_eq!(champ_fixe(0, 0x10, 0x1234), None);
        }
    }

    /// Les octets relevés sont ceux du GameCore installé, pour les deux architectures.
    #[test]
    fn octets_du_jeu() {
        let Some(b) = gamecore() else { return };
        let arm: [(usize, &[u8]); 3] = [
            (0x9eba90, &[0x48, 0x4d, 0x00, 0xb0, 0x00, 0x8d, 0x40, 0xf9, 0xc0, 0x03, 0x5f, 0xd6]),
            (0x7cd0a0, &[0x01, 0x91, 0x43, 0xf9]),
            (0x7cd390, &[0x01, 0x7d, 0x43, 0xf9]),
        ];
        let x86: [(usize, &[u8]); 3] = [
            (0x9e4ed0, &[0x55, 0x48, 0x89, 0xe5, 0x48, 0x8b, 0x05, 0x05, 0xb2, 0x9f, 0x00, 0x5d, 0xc3]),
            (0x7c109e, &[0x48, 0x8b, 0xb0, 0x20, 0x07, 0x00, 0x00]),
            (0x7c139e, &[0x48, 0x8b, 0xb0, 0xf8, 0x06, 0x00, 0x00]),
        ];
        let t = super::super::macho::tranche_arm64(&b).expect("tranche arm64");
        for (a, o) in arm {
            assert_eq!(&t[a..a + o.len()], o, "arm64 {a:#x}");
        }
        let t = super::super::fin_tour::tranche_x86_64(&b).expect("tranche x86_64");
        for (a, o) in x86 {
            assert_eq!(&t[a..a + o.len()], o, "x86_64 {a:#x}");
        }
        for (a, o) in R.octets {
            let t = if cfg!(target_arch = "aarch64") { super::super::macho::tranche_arm64(&b) } else { super::super::fin_tour::tranche_x86_64(&b) }.unwrap();
            assert_eq!(&t[a..a + o.len()], o, "{a:#x}");
        }
    }
}
