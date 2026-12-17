//! Remap de Multiplayer Helper sous macOS, le pendant de remap.rs et de remap_leger.rs (voir leurs
//! en-têtes) : même texte de VotePanel.lua (remap_texte.rs), mêmes réglages (`remap_host_load`,
//! `remap_leger`, `actif=off`), mêmes lignes de journal.
//!
//! Natives à une seule chaîne (macos_options.rs dit pourquoi) ; la cale rend les nombres
//! qu'attend remap.lua : `Civ6Proxy_RemapTake()` (secondes depuis la demande, ou -1) et
//! `Civ6Proxy_RemapLegerActif()` (1 ou 0). `Civ6Proxy_RemapOublier()` est posée dans le salon
//! (macos_salon.rs).
//!
//! **Premier chargement sans terrain.** `GameViewState::StartupGame` relevé dans Civ6_Exe_Child
//! (Civ6 Aspyr 1.4.6) par les chaînes « DEFAULT_LIGHTING » et « MinimapQuality », comme sous
//! Windows ; un seul appelant (l'étape du chargement), qui passe 3 (World Builder) ou 0 en 3ᵉ
//! argument. Les drapeaux y sont rangés en `+0xf90` (Windows `+0xd80`) et le bit 2 y est testé avant
//! la synthèse du terrain. La fonction est détournée (trampoline) : `demarrer` ajoute le bit 2 au
//! chargement armé, une seule fois et dans les 120 s.
//!
//! | | arm64 | x86_64 |
//! |---|---|---|
//! | StartupGame | `0x10138d5fc` (`0xa00` octets) | `0x101433d80` (`0xc20`) |
//! | appelant | `0x10139a668` (`bl`) | `0x10144304c` (`call`) |
//! | prologue recopié | 16 octets (`stp` × 4) | 20 octets (jusqu'au `sub rsp`) |
//!
//! Le bit 2 est respecté ensuite comme sous Windows (7 fonctions) : 11 tests de `+0xf90 & 2` dans
//! 7 fonctions en x86_64 (`0x101433d80`, `0x1014350d0`, `0x101435ea0`, `0x1014372a0`,
//! `0x101437a00`, `0x101437be0`, `0x101437c60`), 11 dans 6 en arm64 (`0x10138d5fc`, `0x10138e614`,
//! `0x1013903ec`, `0x101390ae0`, `0x101390cbc`, `0x101390d4c`) : après-chargement, mise à jour et
//! fermeture ne touchent pas la WorldView jamais construite.
//!
//! Pas de compteur de chargements sous macOS (vsync.rs sous Windows) : l'armement n'est jeté que
//! par son âge.

use super::journal::log;
use super::options::{lire, publier, rendre, LuaCFn};
use super::remap_texte::{enabled, patch_vote_panel};
use super::salon_texte::actif_off;
use super::{macho, patch};
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub use super::remap_texte::SCRIPT;

// ---------------------------------------------------------------------------------------------
// Demande de l'hôte (remap.rs).

static DEMANDE: Mutex<Option<Instant>> = Mutex::new(None);

fn marquer() {
    *DEMANDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

fn prendre_demande() -> Option<u64> {
    DEMANDE.lock().unwrap_or_else(|e| e.into_inner()).take().map(|t| t.elapsed().as_secs())
}

unsafe extern "C-unwind" fn mac_mark(l: *mut c_void) -> c_int {
    marquer();
    rendre(l, "")
}

unsafe extern "C-unwind" fn mac_take(l: *mut c_void) -> c_int {
    rendre(l, &prendre_demande().map_or(-1, |s| s.min(i32::MAX as u64) as i64).to_string())
}

/// `Civ6Proxy_RemapOublier()`, posée dans le salon : une demande restée d'une partie disparue.
pub(crate) unsafe extern "C-unwind" fn mac_oublier(l: *mut c_void) -> c_int {
    if let Some(age) = prendre_demande() {
        log(&format!("remap : request from {age} s ago dropped at the lobby opening (its load never came)"));
    }
    rendre(l, "")
}

// ---------------------------------------------------------------------------------------------
// Premier chargement sans terrain (remap_leger.rs).

const SANS_TERRAIN: u32 = 2;
const VALIDITE: Duration = Duration::from_secs(120);

static TRAMP: AtomicUsize = AtomicUsize::new(0);
static POSE: AtomicBool = AtomicBool::new(false);
static ARME: Mutex<Option<Instant>> = Mutex::new(None);
static LEGERE: AtomicBool = AtomicBool::new(false);

fn prendre_armement() -> bool {
    ARME.lock().unwrap_or_else(|e| e.into_inner()).take().is_some_and(|t| t.elapsed() <= VALIDITE)
}

type Startup = unsafe extern "C" fn(*mut c_void, u32, u32) -> usize;

unsafe extern "C" fn demarrer(gvs: *mut c_void, p2: u32, drapeaux: u32) -> usize {
    let orig: Startup = std::mem::transmute(TRAMP.load(Ordering::Relaxed));
    let leger = prendre_armement();
    LEGERE.store(leger, Ordering::Relaxed);
    if leger {
        log("remap : host's first load started without the 3D terrain (it is reloaded from its own save at once)");
        return orig(gvs, p2, drapeaux | SANS_TERRAIN);
    }
    orig(gvs, p2, drapeaux)
}

unsafe extern "C-unwind" fn mac_armer(l: *mut c_void) -> c_int {
    if POSE.load(Ordering::Relaxed) {
        *ARME.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }
    rendre(l, "")
}

unsafe extern "C-unwind" fn mac_leger_actif(l: *mut c_void) -> c_int {
    rendre(l, if LEGERE.load(Ordering::Relaxed) { "1" } else { "0" })
}

/// Le réglage `remap_leger` (dernière occurrence ; `on` par défaut).
pub fn leger_demande(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("remap_leger=")).last().map(str::trim) != Some("off")
}

struct Exe {
    fonction: usize,
    taille: usize,
    empreinte: u64,
    prologue: usize,
}

const ARM: Exe = Exe { fonction: 0x1_0138_d5fc, taille: 0xa00, empreinte: 0x1c37_7274_fd64_6126, prologue: 16 };
const X86: Exe = Exe { fonction: 0x1_0143_3d80, taille: 0xc20, empreinte: 0x7ed9_dae3_64a6_9c78, prologue: 20 };
const EXE: Exe = if cfg!(target_arch = "x86_64") { X86 } else { ARM };

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

pub unsafe fn installer(_mh: *const macho::MachHeader64, slide: isize) -> Result<(), String> {
    let cfg = lire().unwrap_or_default();
    if actif_off(&cfg) || !enabled(&cfg) {
        log("remap : light first load not installed (actif=off or remap_host_load=off)");
        return Ok(());
    }
    if !leger_demande(&cfg) {
        log("remap : host's first load builds the terrain (remap_leger=off)");
        return Ok(());
    }
    let e = &EXE;
    let at = (e.fonction as isize + slide) as usize;
    if fnv(std::slice::from_raw_parts(at as *const u8, e.taille)) != e.empreinte {
        return Err("light first load not installed: unknown exe".into());
    }
    let methode = patch::hook_with_trampoline_publie(at, e.prologue, demarrer as *const () as usize, &TRAMP)
        .map_err(|e| format!("light first load not installed: {e}"))?;
    POSE.store(true, Ordering::Relaxed);
    log(&format!("remap : host's first load at a remap will skip the 3D terrain (macOS {}, {methode})", std::env::consts::ARCH));
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// VotePanel.lua.

const NATIVES: [(LuaCFn, &str); 5] = [
    (super::salon::journal, "Civ6Proxy_Journal\0"),
    (mac_mark, "Civ6Proxy_RemapMark\0"),
    (mac_take, "Civ6Proxy_MacRemapTake\0"),
    (mac_armer, "Civ6Proxy_RemapLeger\0"),
    (mac_leger_actif, "Civ6Proxy_MacRemapLegerActif\0"),
];

const CALE: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_remap.rs).
if Civ6Proxy_MacRemapTake ~= nil then
	Civ6Proxy_RemapTake = function() return tonumber(Civ6Proxy_MacRemapTake()) or -1; end
	Civ6Proxy_RemapLegerActif = function() return tonumber(Civ6Proxy_MacRemapLegerActif()) or 0; end
end
"#;

/// VotePanel.lua de MPH : le texte à compiler, ou None pour l'original.
pub unsafe fn lua(l: *mut c_void, src: &[u8]) -> Option<Vec<u8>> {
    let cfg = lire().unwrap_or_default();
    if actif_off(&cfg) || !enabled(&cfg) {
        return None;
    }
    let Some(texte) = patch_vote_panel(src) else {
        log("remap : VotePanel.lua is not Multiplayer Helper's expected one, left as it is");
        return None;
    };
    if !publier(l, &NATIVES) {
        log("remap : natives non posées, remap de MPH laissé tel quel");
        return None;
    }
    // La cale entre le texte de MPH et le bloc (`patch_vote_panel` finit par « \r\n » + bloc).
    let bloc = super::remap_texte::BLOCK.len();
    let mut out = texte[..texte.len() - bloc].to_vec();
    out.extend_from_slice(CALE.as_bytes());
    out.extend_from_slice(&texte[texte.len() - bloc..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> Option<Vec<u8>> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home).join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/MacOS/Civ6_Exe_Child");
        std::fs::read(p).ok()
    }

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
    fn reglages() {
        assert!(leger_demande(""));
        assert!(!leger_demande("remap_leger=off"));
    }

    #[test]
    fn armement_consomme_une_fois() {
        *ARME.lock().unwrap() = Some(Instant::now());
        assert!(prendre_armement());
        assert!(!prendre_armement());
        *ARME.lock().unwrap() = Some(Instant::now() - VALIDITE - Duration::from_secs(1));
        assert!(!prendre_armement(), "trop vieux");
    }

    #[test]
    fn cale_et_natives() {
        for nom in ["Civ6Proxy_RemapTake", "Civ6Proxy_RemapLegerActif"] {
            assert!(CALE.contains(&format!("{nom} = function")));
        }
        let bloc = super::super::remap_texte::BLOCK;
        for (i, _) in bloc.match_indices("Civ6Proxy_") {
            let nom: String = bloc[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let pose = NATIVES.iter().any(|(_, n)| n.trim_end_matches('\0') == nom);
            assert!(pose || CALE.contains(&format!("{nom} = function")) || nom == "Civ6Proxy_RemapOublier", "{nom}");
        }
        let src = "GAME_HOST_IS_JUST_RELOADING\nNetwork.SendChat(\".mph_ui_snap\",-2,-1)\n";
        let t = patch_vote_panel(src.as_bytes()).unwrap();
        assert!(t.ends_with(bloc.as_bytes()));
    }

    #[test]
    fn exe_des_deux_architectures() {
        let Some(b) = exe() else { return };
        for (cpu, e) in [(0x0100_000c, &ARM), (0x0100_0007, &X86)] {
            assert_eq!(fnv(&octets(&b, cpu, e.fonction, e.taille)), e.empreinte, "{cpu:#x}");
        }
        // Drapeaux rangés en +0xf90 : arm64 `str w2, [x0, #0xf90]`, x86_64 `mov [rdi+0xf90], edx`.
        assert_eq!(octets(&b, 0x0100_000c, 0x1_0138_d664, 4), 0xb90f_9002u32.to_le_bytes());
        assert_eq!(octets(&b, 0x0100_0007, 0x1_0143_3dd5, 6), [0x89, 0x97, 0x90, 0x0f, 0, 0]);
        // Bit 2 testé : x86_64 `test byte [r15+0xf90], 2`.
        assert_eq!(octets(&b, 0x0100_0007, 0x1_0143_4632, 8), [0x41, 0xf6, 0x87, 0x90, 0x0f, 0, 0, 0x02]);
        // L'unique appelant.
        assert_eq!(patch::cible_branche(0x1_0139_a668, u32::from_le_bytes(octets(&b, 0x0100_000c, 0x1_0139_a668, 4).try_into().unwrap())), Some(ARM.fonction));
        assert_eq!(patch::cible_rel32_x86(0x1_0144_304c, &octets(&b, 0x0100_0007, 0x1_0144_304c, 5)), Some(X86.fonction));
        // Prologues sans adresse relative : stp × 4 ; push rbp … sub rsp, 0xa68.
        assert_eq!(octets(&b, 0x0100_0007, X86.fonction, 20), [0x55, 0x48, 0x89, 0xe5, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x53, 0x48, 0x81, 0xec, 0x68, 0x0a, 0, 0]);
    }
}
