//! Hachage des conteneurs du jeu Mac aligné sur celui du PC : sans lui, des ensembles et tables
//! hachés de la simulation sont parcourus dans un autre ordre que sur PC, et les archives qui en
//! recopient le contenu divergent à chaque contrôle de synchro (`AI::GrandStrategic` /
//! `m_tertiaryRegions`, même contenu, autre ordre). Posé par défaut ; `hachage_pc=off` dans
//! `rollover_proxy.cfg` le retire au lancement suivant. Hors correctifs POL : ne compte pas pour le
//! bit `ST_POL`.
//!
//! **Cause.** Les conteneurs hachés de GameCore sont ceux de la bibliothèque de Microsoft : une
//! liste doublement chaînée, un tableau de cases `[premier, dernier]`, la case d'une clé valant
//! `hachage & masque` (le nombre de cases est une puissance de deux, ×8 sous 512 puis ×2), et le
//! parcours suit la liste, rangée case par case. La clé est hachée par FNV-1a sur ses octets, sur un
//! `size_t` : 64 bits sur le PC (base `0xcbf29ce484222325`, premier `0x100000001b3`). Le port
//! d'Aspyr hache sur 32 bits (base `0x811c9dc5`, premier `0x01000193`) : mêmes clés, autres cases,
//! autre ordre. Relevé sur `m_tertiaryRegions` (85 cases de la carte, 512 cases de table) : l'ordre
//! du Mac regroupe les éléments de même case selon FNV-1a 32 bits, celui de l'hôte PC selon FNV-1a
//! 64 bits.
//!
//! **Correctif.** Le masque ne garde que des bits bas, et les 32 bits bas de FNV-1a 64 bits ne
//! dépendent que des 32 bits bas de l'état : `(h ^ o) × 0x100000001b3` vaut, modulo 2^32,
//! `(h ^ o) × 0x1b3`. La boucle 32 bits du jeu donne donc exactement les cases du PC avec deux
//! autres constantes : base `0x84222325` (32 bits bas de la base 64 bits) et premier `0x1b3`. Seules
//! les constantes changent ; aucun code n'est déplacé.
//!
//! **Sites.** Relevés hors ligne (hachage_sites.rs) : chaque boucle FNV-1a du binaire, la constante
//! qui l'initialise et celle qui la multiplie (en arm64, souvent sorties de la boucle et partagées
//! entre plusieurs boucles d'une fonction, d'où des groupes), et ce qui suit la boucle. Ne sont
//! modifiées que les boucles sur une clé de 4 ou 8 octets dont le résultat va directement au masque
//! d'une table (`and`, puis `lsr #1` et `csinv` / `cmov`), dans des groupes qui ne contiennent rien
//! d'autre : arm64 55 boucles (204 mots), x86_64 58 boucles (116 immédiats). Restent intactes :
//! - les clés de chaînes (FNV-1a sur une longueur variable) : les mêmes constantes servent aussi aux
//!   hachages d'identifiants, qui doivent rester ceux du PC ;
//! - les clés hachées en deux morceaux puis mêlées par `hash_combine` (`0x9e3779b9`) : sur PC le
//!   mélange se fait sur 64 bits et descend les bits hauts, que deux constantes ne reproduisent pas ;
//! - une autre famille de tables, sur des clés de 8 octets, qui prend la case par un modulo.
//!
//! Toutes les valeurs d'origine sont vérifiées avant d'écrire : si une seule diffère (autre version
//! du jeu), rien n'est posé.

use super::hachage_sites;
use super::patch;

/// Taille de page de code (16 Kio sur Apple Silicon ; un multiple de celle d'Intel).
const PAGE: usize = 0x4000;

/// `hachage_pc=off` (dernière occurrence) : pas de correctif.
pub fn demande(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("hachage_pc=")).last().map(str::trim) != Some("off")
}

unsafe fn lire(addr: usize) -> u32 {
    std::ptr::read_unaligned(addr as *const u32)
}

/// Vérifie tous les sites, puis réécrit page par page : chaque page est réécrite une fois, de son
/// premier à son dernier site.
unsafe fn poser(base: usize, sites: &[(u32, u32, u32)]) -> Result<String, String> {
    let mut faux = sites.iter().filter(|&&(a, ancien, _)| lire(base + a as usize) != ancien);
    if let Some(&(a, ancien, _)) = faux.next() {
        return Err(format!(
            "version inattendue ({:#x} vaut {:#010x}, {:#010x} attendu, {} site(s) différent(s)), rien de posé",
            a,
            lire(base + a as usize),
            ancien,
            1 + faux.count()
        ));
    }
    let mut tries: Vec<_> = sites.to_vec();
    tries.sort_unstable_by_key(|s| s.0);
    let mut methode = "";
    let mut pages = 0;
    let mut i = 0;
    while i < tries.len() {
        let page = tries[i].0 as usize / PAGE;
        let mut j = i;
        while j < tries.len() && tries[j].0 as usize / PAGE == page {
            j += 1;
        }
        let debut = tries[i].0 as usize;
        let fin = tries[j - 1].0 as usize + 4;
        let mut octets = std::slice::from_raw_parts((base + debut) as *const u8, fin - debut).to_vec();
        for &(a, _, nouveau) in &tries[i..j] {
            let o = a as usize - debut;
            octets[o..o + 4].copy_from_slice(&nouveau.to_le_bytes());
        }
        methode = patch::write_code(base + debut, &octets)?;
        pages += 1;
        i = j;
    }
    Ok(format!(
        "FNV-1a des conteneurs aligné sur le PC (32 bits bas de FNV-1a 64 bits), {} constante(s) sur {pages} page(s), {methode}",
        sites.len()
    ))
}

#[cfg(target_arch = "aarch64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    poser(base, &hachage_sites::ARM64)
}

#[cfg(target_arch = "x86_64")]
pub unsafe fn installer(base: usize) -> Result<String, String> {
    poser(base, &hachage_sites::X86_64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fnv32(octets: &[u8], base: u32, premier: u32) -> u32 {
        octets.iter().fold(base, |h, &o| (h ^ o as u32).wrapping_mul(premier))
    }

    fn fnv64(octets: &[u8]) -> u64 {
        octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &o| (h ^ o as u64).wrapping_mul(0x100_0000_01b3))
    }

    /// Les nouvelles constantes donnent les 32 bits bas de FNV-1a 64 bits, donc les cases du PC.
    #[test]
    fn bits_bas_du_pc() {
        let mut x = 0x1234_5678_9abc_def0u64;
        for _ in 0..10_000 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            for n in [4, 8] {
                let o = &x.to_le_bytes()[..n];
                assert_eq!(fnv32(o, 0x8422_2325, 0x1b3), fnv64(o) as u32);
            }
        }
        // Une région relevée dans m_tertiaryRegions (0x00430042) : case 412 sur 512 sur PC, 380 sur
        // le Mac d'origine, 412 une fois corrigé.
        let r = 0x0043_0042u32.to_le_bytes();
        assert_eq!(fnv64(&r) & 511, 412);
        assert_eq!(fnv32(&r, 0x811c_9dc5, 0x0100_0193) & 511, 380);
        assert_eq!(fnv32(&r, 0x8422_2325, 0x1b3) & 511, 412);
    }

    #[test]
    fn reglage() {
        assert!(demande(""));
        assert!(!demande("hachage_pc=off\n"));
        assert!(demande("hachage_pc=off\nhachage_pc=on\n"));
    }

    /// Les changements : base et premier, rien d'autre ; en arm64, des `movz`/`movk` 32 bits dont
    /// seul l'immédiat change.
    #[test]
    fn changements_attendus() {
        for &(_, ancien, nouveau) in &hachage_sites::ARM64 {
            assert!(matches!(ancien >> 23, 0xa5 | 0xe5), "{ancien:#010x} : movz/movk 32 bits");
            assert_eq!(ancien & !(0xffff << 5), nouveau & !(0xffff << 5));
            let (a, n) = ((ancien >> 5) & 0xffff, (nouveau >> 5) & 0xffff);
            assert!(matches!((a, n), (0x9dc5, 0x2325) | (0x811c, 0x8422) | (0x193, 0x1b3) | (0x100, 0)), "{a:#x} → {n:#x}");
        }
        for &(_, ancien, nouveau) in &hachage_sites::X86_64 {
            assert!(matches!((ancien, nouveau), (0x811c_9dc5, 0x8422_2325) | (0x0100_0193, 0x1b3)));
        }
    }

    fn gamecore() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home)
            .join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/MacOS/GameCore_XP2.dll");
        std::fs::read(p).ok()
    }

    /// Le jeu installé porte les valeurs d'origine à chaque site.
    #[test]
    fn sites_du_jeu() {
        let Some(b) = gamecore() else { return };
        let mot = |t: &[u8], a: u32| u32::from_le_bytes(t[a as usize..a as usize + 4].try_into().unwrap());
        let t = super::super::macho::tranche_arm64(&b).expect("tranche arm64");
        for &(a, ancien, _) in &hachage_sites::ARM64 {
            assert_eq!(mot(t, a), ancien, "arm64 {a:#x}");
        }
        let t = super::super::fin_tour::tranche_x86_64(&b).expect("tranche x86_64");
        for &(a, ancien, _) in &hachage_sites::X86_64 {
            assert_eq!(mot(t, a), ancien, "x86_64 {a:#x}");
        }
    }
}
