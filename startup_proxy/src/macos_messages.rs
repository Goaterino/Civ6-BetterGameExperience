//! Garde des messages réseau sous macOS : le pendant de `messages.rs` (voir son en-tête : le gel du
//! 9 novembre 2026, un compte de 0x61746143 lu dans un message abîmé, et la boucle sans borne qui
//! s'ensuit). Le désérialiseur de `Data_Variant.cpp` est le même dans Civ6_Exe_Child, avec les mêmes
//! sept lectures non bornées ; les règles sont communes (`messages_regle.rs`), et les lignes de
//! journal les mêmes (`messages :`).
//!
//! Relevé dans Civ6_Exe_Child (Civ6 Aspyr 1.4.6), adresses de l'exe (base `0x100000000`), avec ses
//! symboles. Le flux de lecture (`Serialization::IStream`) lit un champ par sa vtable + 0x38 (Windows
//! + 0x30, deux destructeurs en tête) : `0x10089b97c` en arm64, `0x10093cb20` en x86_64, la même
//! fonction pour les trois classes de flux qui la tiennent. Le détour la remplace : il reçoit en
//! cinquième argument l'adresse de retour de son appelant (le site dans le désérialiseur).
//!
//! | lecture (Windows) | fonction macOS | retour arm64 | retour x86_64 |
//! |---|---|---|---|
//! | carte : paires, entrées (`DeserializeTypedVariantMap`) | `Data::operator>>(IStream&, VariantMap&)` | `0x100cdb6c4`, `0x100cdb840` | `0x100da1d94`, `0x100da1f2d` |
//! | carte nommée : compte, après drapeaux (`DeserializeNamedVariantMap`) | `TypedVariantKeyedContainer::Unserialize` | `0x100cd1f38`, `0x100cd1f94` | `0x100d985ab`, `0x100d98626` |
//! | liste : compte (`DeserializeVariantList`) | lecture d'un `TypedVariantVector` | `0x100cd699c` | `0x100d9d0a8` |
//! | variant : longueur (`DeserializeDataVariant`) | lecture d'un variant | `0x100cdb228` | `0x100da1865` |
//! | configuration : clés changées | lecture des clés de `NetGameConfig` | `0x1011f7708` | `0x101291ed3` |
//!
//! Une huitième lecture de compte (`0x100ce07f4` en arm64 : deux entiers, le second compte
//! une suite de cartes nommées) n'est pas gardée, pas plus que sous Windows.
//!
//! `TypedVariantMap` et `TypedVariantVectorMap` se lisent par `TypedVariantKeyedContainer::Unserialize`
//! (vtable + 0x1f0) : le format nommé, compte ou mot de drapeaux négatif puis compte. Les variants y
//! ont leurs drapeaux en + 0xc et leur longueur en + 8, comme sous Windows.
//!
//! Messages de configuration (vtables : deux destructeurs, texte, écriture, lecture en + 0x20,
//! traitement en + 0x28) :
//! - `NetGameConfig` : carte reçue en + 0x470, clés changées en + 0x40 (leur nombre en + 0x460 ; 0 :
//!   toute la configuration est remplacée) ;
//! - `NetPlayerInfo` : identifiant du joueur en + 0x3c (Windows + 0x38), le traitement ne refuse que
//!   -1 ; emplacements de 0x40 octets de `[configuration + 0x2e0]` à `[+ 0x2e8]`, comme sous Windows.
//!   La configuration est le singleton de `0x1012acdac` / `0x101342e30` (pointeur en `0x10f09a060` /
//!   `0x102983070`), lu sans l'appeler (l'appeler la créerait).
//!
//! Tout est vérifié au démarrage (empreinte FNV-1a de chaque fonction entière, appel par la vtable
//! juste avant chaque retour, cases des vtables), avant que le jeu n'exécute ce code ; sinon rien
//! n'est posé. Réglages : `actif=off` ne pose rien ; `garde_messages=off|test` comme sous Windows,
//! dans les builds de diagnostic seulement.

use super::journal::log;
use super::options::{lire, rendre, LuaCFn};
use super::salon_texte::actif_off;
use super::{macho, patch};
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[path = "messages_regle.rs"]
mod regle;
use regle::*;

struct Fonction {
    nom: &'static str,
    adresse: usize,
    taille: usize,
    empreinte: u64,
}

const fn f(nom: &'static str, adresse: usize, taille: usize, empreinte: u64) -> Fonction {
    Fonction { nom, adresse, taille, empreinte }
}

struct Exe {
    /// La lecture de champ détournée, et les octets de son début recopiés dans le trampoline.
    lecture: Fonction,
    prologue: usize,
    /// Les fonctions qui contiennent les sept lectures.
    fonctions: [Fonction; 5],
    /// Adresse de retour de chaque lecture de `SITES`.
    retours: [usize; 7],
    /// Lecture et traitement de chaque message de `MESSAGES`, et sa vtable.
    messages: [(usize, Fonction, Fonction); 2],
    /// Le getter de la configuration, et le pointeur qu'il lit.
    singleton: Fonction,
    configuration: usize,
}

const ARM: Exe = Exe {
    lecture: f("IStream : lecture de champ", 0x1_0089_b97c, 0x88, 0x152b_2578_5841_d9a0),
    // sub sp ; stp ; stp ; add x29, sp
    prologue: 16,
    fonctions: [
        f("VariantMap >>", 0x1_00cd_b658, 0x32c, 0xa472_528a_a517_c35f),
        f("TypedVariantKeyedContainer::Unserialize", 0x1_00cd_1ea0, 0x318, 0x2c95_5268_f7de_d677),
        f("TypedVariantVector : lecture", 0x1_00cd_68d8, 0x188, 0x5015_0a88_03e1_e6eb),
        f("variant : lecture", 0x1_00cd_b184, 0x474, 0x1e76_736b_8d46_8e6f),
        f("NetGameConfig : clés changées", 0x1_011f_76a4, 0x1e0, 0x4d4e_f1d4_f675_aa86),
    ],
    retours: [0x1_00cd_b6c4, 0x1_00cd_b840, 0x1_00cd_1f38, 0x1_00cd_1f94, 0x1_00cd_699c, 0x1_00cd_b228, 0x1_011f_7708],
    messages: [
        (0x1_01b1_b1b8, f("NetGameConfig : lecture", 0x1_011f_5bb4, 0x104, 0x553c_91f5_8efa_a0fa), f("NetGameConfig : traitement", 0x1_011f_5cb8, 0x528, 0x647a_13e6_770b_d9f7)),
        (0x1_01b1_b1f8, f("NetPlayerInfo : lecture", 0x1_011f_63bc, 0xc0, 0x0e75_2557_5c57_a76b), f("NetPlayerInfo : traitement", 0x1_011f_647c, 0x3b8, 0xf5ed_6427_7b96_ccf5)),
    ],
    singleton: f("configuration", 0x1_012a_cdac, 0x90, 0x350b_7256_9536_96a1),
    configuration: 0x1_0f09_a060,
};

const X86: Exe = Exe {
    lecture: f("IStream : lecture de champ", 0x1_0093_cb20, 0x90, 0x56ce_9f9b_e1ba_5fcc),
    // push rbp ; mov rbp,rsp ; push r15 ; push r14 ; push rbx ; sub rsp,0x58 ; mov rbx,rsi
    prologue: 16,
    fonctions: [
        f("VariantMap >>", 0x1_00da_1d30, 0x330, 0xed1e_e97d_16ce_5c78),
        f("TypedVariantKeyedContainer::Unserialize", 0x1_00d9_8510, 0x3a0, 0xffd3_bdce_854a_c2a7),
        f("TypedVariantVector : lecture", 0x1_00d9_cfe0, 0x180, 0xeb56_461c_5829_c00a),
        f("variant : lecture", 0x1_00da_17c0, 0x4f0, 0xda36_9574_5d59_316f),
        f("NetGameConfig : clés changées", 0x1_0129_1e70, 0x1e0, 0x97bc_64a6_1f4e_ecd3),
    ],
    retours: [0x1_00da_1d94, 0x1_00da_1f2d, 0x1_00d9_85ab, 0x1_00d9_8626, 0x1_00d9_d0a8, 0x1_00da_1865, 0x1_0129_1ed3],
    messages: [
        (0x1_01c5_60e8, f("NetGameConfig : lecture", 0x1_0129_0310, 0x100, 0x5118_0d6e_79e2_8884), f("NetGameConfig : traitement", 0x1_0129_0410, 0x5a0, 0xa800_59d9_edf6_a8b4)),
        (0x1_01c5_6128, f("NetPlayerInfo : lecture", 0x1_0129_0b70, 0xc0, 0xb58b_9951_2d49_bc92), f("NetPlayerInfo : traitement", 0x1_0129_0c30, 0x3e0, 0x8db2_b3fa_5dbe_3825)),
    ],
    singleton: f("configuration", 0x1_0134_2e30, 0x90, 0x3ff7_68a3_a1e1_0d58),
    configuration: 0x1_0298_3070,
};

const EST_X86: bool = cfg!(target_arch = "x86_64");
const EXE: Exe = if EST_X86 { X86 } else { ARM };

/// Cases des vtables de messages : lecture, traitement.
const LIRE: usize = 0x20;
const TRAITER: usize = 0x28;
/// `NetGameConfig` : nombre de clés changées, carte reçue.
const CONFIG_CHANGED_KEYS: usize = 0x460;
const CONFIG_MAP: usize = 0x470;
/// Carte : marqueur de fin, première entrée (égaux quand elle est vide).
const MAP_END: usize = 0x30;
const MAP_FIRST: usize = 0x38;
/// `NetPlayerInfo` : identifiant du joueur.
const PLAYER_ID: usize = 0x3c;
/// Emplacements des joueurs dans la configuration, 0x40 octets chacun.
const EMPLACEMENTS: usize = 0x2e0;

static SLIDE: AtomicUsize = AtomicUsize::new(0);
static TRAMP: AtomicUsize = AtomicUsize::new(0);
/// Adresses de retour des sept lectures dans l'exe chargé (0 tant que la garde n'est pas posée).
static RETOURS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];
/// Lecture et traitement d'origine de chaque message de `MESSAGES`.
static ORIGINES: [[AtomicUsize; 2]; 2] = [[const { AtomicUsize::new(0) }; 2], [const { AtomicUsize::new(0) }; 2]];
/// Mode test : injection du compte du gel encore à faire.
static INJECTION: AtomicBool = AtomicBool::new(false);

fn image(a: usize) -> usize {
    (a as isize + SLIDE.load(Ordering::Relaxed) as isize) as usize
}

unsafe fn rd<T: Copy>(a: usize) -> T {
    std::ptr::read_unaligned(a as *const T)
}

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

// `C-unwind` : une exception C++ levée par la lecture d'origine traverserait ces cadres au lieu
// d'arrêter le processus (comme sous Windows).
type Lecture = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, *mut u8, usize);

/// La lecture détournée : `retour` est l'adresse de retour de son appelant, le site dans le
/// désérialiseur. Après la lecture d'origine, une valeur impossible à l'un des sept sites devient 0.
/// Même logique que `messages::lecture`.
unsafe extern "C-unwind" fn lecture(flux: *mut c_void, desc: *mut c_void, dest: *mut u8, n: usize, retour: usize) {
    let real: Lecture = std::mem::transmute(TRAMP.load(Ordering::Acquire));
    let site = if n == 4 && !dest.is_null() { RETOURS.iter().position(|r| r.load(Ordering::Relaxed) == retour) } else { None };
    let Some(i) = site else {
        return real(flux, desc, dest, n);
    };
    let racine = i == SITE_RACINE;
    std::ptr::write_unaligned(dest as *mut u32, if racine { NON_LU } else { 0 });
    real(flux, desc, dest, n);
    let (nom, regle) = SITES[i];
    if racine && rd::<u32>(dest as usize) == NON_LU {
        std::ptr::write_unaligned(dest as *mut u32, 0);
        let total = compter();
        if journaliser(total) {
            log(&format!("messages: {nom}: read failed, count set to 0 ({total} corrections)"));
        }
        return;
    }
    if i == SITE_INJECTION && INJECTION.swap(false, Ordering::Relaxed) {
        std::ptr::write_unaligned(dest as *mut u32, COMPTE_DU_GEL);
        log("messages : test : compte du gel (0x61746143) injecté à la lecture « carte : entrées », la garde doit le remplacer");
    }
    let valeur = rd::<u32>(dest as usize);
    let drapeaux = if regle == Regle::Longueur { rd::<u32>(dest as usize + 4) } else { 0 };
    if let Some(motif) = absurde(regle, valeur, drapeaux) {
        std::ptr::write_unaligned(dest as *mut u32, 0);
        let total = compter();
        if journaliser(total) {
            log(&format!("messages : {nom} : {motif} impossible ({valeur:#x}, drapeaux {drapeaux:#x}) remplacé par 0 ({total} corrections)"));
        }
    }
}

// Le détour est atteint par un saut depuis l'entrée de la lecture : l'adresse de retour de
// l'appelant est encore dans x30 (arm64) ou en [rsp] (x86_64). On la passe en cinquième argument et
// on saute à `lecture`, qui rendra directement au désérialiseur.
#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn relais() {
    core::arch::naked_asm!("mov x4, x30", "b {lecture}", lecture = sym lecture);
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn relais() {
    core::arch::naked_asm!("mov r8, qword ptr [rsp]", "jmp {lecture}", lecture = sym lecture);
}

type Methode = unsafe extern "C-unwind" fn(*mut u8, *mut c_void);

/// Lecture d'un message de `MESSAGES` : s'il a fallu corriger une lecture pendant la sienne, il est
/// noté abîmé (même logique que `messages::lire`).
unsafe fn lire_message(i: usize, msg: *mut u8, flux: *mut c_void) {
    let origine: Methode = std::mem::transmute(ORIGINES[i][0].load(Ordering::Acquire));
    let avant = CORRECTIONS.load(Ordering::Relaxed);
    origine(msg, flux);
    let abime = CORRECTIONS.load(Ordering::Relaxed) != avant;
    noter_lecture(msg as usize, abime);
    if abime {
        log(&format!("messages: {} damaged when read, it will not be applied", MESSAGES[i]));
    }
}

/// Les emplacements de joueurs de la configuration, si elle existe déjà.
unsafe fn emplacements() -> Option<usize> {
    let configuration: usize = rd(image(EXE.configuration));
    if configuration == 0 {
        return None;
    }
    let debut: usize = rd(configuration + EMPLACEMENTS);
    let fin: usize = rd(configuration + EMPLACEMENTS + 8);
    Some(fin.saturating_sub(debut) / 0x40)
}

unsafe fn config_wipes(msg: *mut u8) -> bool {
    let map = msg as usize + CONFIG_MAP;
    wipes_configuration(rd(msg as usize + CONFIG_CHANGED_KEYS), rd(map + MAP_FIRST), map + MAP_END)
}

/// Traitement d'un message de `MESSAGES` : pas appliqué s'il est abîmé, ni s'il effacerait toute la
/// configuration, ni pour un `NetPlayerInfo` dont l'identifiant n'est pas un emplacement.
unsafe fn traiter_message(i: usize, msg: *mut u8, contexte: *mut c_void) {
    if prendre_abime(msg as usize) {
        log(&format!("messages: damaged {} not applied, the configuration is kept", MESSAGES[i]));
        return;
    }
    if i == 0 && config_wipes(msg) {
        let total = compter_wipe();
        log(&format!("messages: NetGameConfig replacing the whole configuration with nothing, not applied ({total} corrections)"));
        return;
    }
    if i == 1 {
        let id: i32 = rd(msg as usize + PLAYER_ID);
        if let Some(n) = emplacements() {
            if !joueur_valide(id, n) {
                let total = compter_seul();
                log(&format!("messages : NetPlayerInfo : joueur {id} hors des {n} emplacements, non appliqué ({total} corrections)"));
                return;
            }
        }
    }
    let origine: Methode = std::mem::transmute(ORIGINES[i][1].load(Ordering::Acquire));
    origine(msg, contexte);
}

unsafe extern "C-unwind" fn lire_config(msg: *mut u8, flux: *mut c_void) {
    lire_message(0, msg, flux)
}
unsafe extern "C-unwind" fn traiter_config(msg: *mut u8, contexte: *mut c_void) {
    traiter_message(0, msg, contexte)
}
unsafe extern "C-unwind" fn lire_joueur(msg: *mut u8, flux: *mut c_void) {
    lire_message(1, msg, flux)
}
unsafe extern "C-unwind" fn traiter_joueur(msg: *mut u8, contexte: *mut c_void) {
    traiter_message(1, msg, contexte)
}

// ---- natives de partie.lua (une chaîne chacune, macos_options.rs dit pourquoi)

/// `Civ6Proxy_MacGardeMessages()` : gels évités depuis le dernier appel.
unsafe extern "C-unwind" fn lua_garde(l: *mut c_void) -> c_int {
    rendre(l, &a_annoncer().to_string())
}

/// `Civ6Proxy_MacGardeWipes()` : effacements de la configuration refusés depuis le dernier appel.
unsafe extern "C-unwind" fn lua_wipes(l: *mut c_void) -> c_int {
    rendre(l, &wipes_to_announce().to_string())
}

/// Natives de `partie.lua`, à poser avec celles de macos_salon.rs (`NATIVES_PARTIE`).
pub(crate) const NATIVES_PARTIE: [(LuaCFn, &str); 2] = [(lua_garde, "Civ6Proxy_MacGardeMessages\0"), (lua_wipes, "Civ6Proxy_MacGardeWipes\0")];

/// Cale placée devant le bloc de `partie.lua` : les fonctions à nombres qu'il attend.
pub(crate) const CALE_PARTIE: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_messages.rs).
if Civ6Proxy_MacGardeMessages ~= nil then
	Civ6Proxy_GardeMessages = function() return tonumber(Civ6Proxy_MacGardeMessages()) or 0; end
	Civ6Proxy_GardeWipes = function() return tonumber(Civ6Proxy_MacGardeWipes()) or 0; end
end
"#;

// ---- pose

unsafe fn verifier() -> Result<(), String> {
    let e = &EXE;
    let fs = std::iter::once(&e.lecture).chain(&e.fonctions).chain(std::iter::once(&e.singleton)).chain(e.messages.iter().flat_map(|(_, l, t)| [l, t]));
    for f in fs {
        if fnv(std::slice::from_raw_parts(image(f.adresse) as *const u8, f.taille)) != f.empreinte {
            return Err(format!("{} en {:#x}", f.nom, f.adresse));
        }
    }
    for (vtable, l, t) in &e.messages {
        if rd::<usize>(image(vtable + LIRE)) != image(l.adresse) || rd::<usize>(image(vtable + TRAITER)) != image(t.adresse) {
            return Err(format!("vtable en {vtable:#x}"));
        }
    }
    Ok(())
}

/// Pose la garde. Appelée au démarrage, avant que le jeu n'exécute ce code : la lecture n'est
/// exécutée par aucun thread pendant qu'on l'écrase. `Err` : rien n'est posé.
pub unsafe fn installer(_mh: *const macho::MachHeader64, slide: isize) -> Result<(), String> {
    let cfg = lire().unwrap_or_default();
    if actif_off(&cfg) {
        return Err("garde non posée (actif=off)".into());
    }
    #[cfg(feature = "diag")]
    let m = mode(&cfg);
    #[cfg(not(feature = "diag"))]
    let m = Mode::On;
    match m {
        Mode::Off => return Err("garde désactivée (garde_messages=off)".into()),
        Mode::Test => INJECTION.store(true, Ordering::Relaxed),
        Mode::On => {}
    }
    SLIDE.store(slide as usize, Ordering::Relaxed);
    verifier().map_err(|m| format!("unknown exe ({m}), guard not installed"))?;
    let e = &EXE;
    for (r, retour) in RETOURS.iter().zip(e.retours) {
        r.store(image(retour), Ordering::Relaxed);
    }
    let at = image(e.lecture.adresse);
    let methode = patch::hook_with_trampoline_publie(at, e.prologue, relais as *const () as usize, &TRAMP)
        .map_err(|m| format!("{m}, garde absente"))?;
    log(&format!(
        "messages: guard installed (macOS {}, field read at exe+{:#x}, {} sites, {methode})",
        std::env::consts::ARCH,
        e.lecture.adresse - 0x1_0000_0000,
        SITES.len()
    ));
    let detours: [[Methode; 2]; 2] = [[lire_config, traiter_config], [lire_joueur, traiter_joueur]];
    for (i, (vtable, l, t)) in e.messages.iter().enumerate() {
        // Chaque original est rangé avant que sa case ne soit remplacée.
        ORIGINES[i][0].store(image(l.adresse), Ordering::Release);
        ORIGINES[i][1].store(image(t.adresse), Ordering::Release);
        if !super::reload::poser_case(image(vtable + LIRE), detours[i][0] as usize)
            || !super::reload::poser_case(image(vtable + TRAITER), detours[i][1] as usize)
        {
            log(&format!("messages : {}: vtable non modifiable, messages de configuration non surveillés", MESSAGES[i]));
            return Ok(());
        }
    }
    log("messages : NetGameConfig et NetPlayerInfo abîmés écartés");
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

    /// Tranche `cpu` d'un binaire universel.
    fn tranche(b: &[u8], cpu: u32) -> Option<&[u8]> {
        let be = |o: usize| b.get(o..o + 4).map(|s| u32::from_be_bytes(s.try_into().unwrap()));
        if be(0)? != 0xcafe_babe {
            return None;
        }
        (0..be(4)? as usize).find_map(|i| {
            let e = 8 + 20 * i;
            (be(e)? == cpu).then(|| b.get(be(e + 8)? as usize..(be(e + 8)? + be(e + 12)?) as usize)).flatten()
        })
    }

    /// Décalage dans le fichier d'une adresse, par les segments du Mach-O.
    fn decalage(t: &[u8], a: usize) -> usize {
        let u32_ = |o: usize| u32::from_le_bytes(t[o..o + 4].try_into().unwrap()) as usize;
        let u64_ = |o: usize| u64::from_le_bytes(t[o..o + 8].try_into().unwrap()) as usize;
        let mut o = 32;
        for _ in 0..u32_(16) {
            if u32_(o) == 0x19 {
                let (vm, fo, fs) = (u64_(o + 24), u64_(o + 40), u64_(o + 48));
                if (vm..vm + fs).contains(&a) {
                    return fo + a - vm;
                }
            }
            o += u32_(o + 4);
        }
        panic!("{a:#x} hors des segments");
    }

    fn octets(t: &[u8], a: usize, n: usize) -> &[u8] {
        &t[decalage(t, a)..decalage(t, a) + n]
    }

    fn mot(t: &[u8], a: usize) -> u32 {
        u32::from_le_bytes(octets(t, a, 4).try_into().unwrap())
    }

    /// Une case de pointeur du fichier (pointeur brut, ou chaîné : 36 bits bas).
    fn case(t: &[u8], a: usize) -> usize {
        (u64::from_le_bytes(octets(t, a, 8).try_into().unwrap()) & 0xf_ffff_ffff) as usize
    }

    fn verifier_fichier(t: &[u8], e: &Exe) {
        let fs = std::iter::once(&e.lecture).chain(&e.fonctions).chain(std::iter::once(&e.singleton)).chain(e.messages.iter().flat_map(|(_, l, t)| [l, t]));
        for f in fs {
            assert_eq!(fnv(octets(t, f.adresse, f.taille)), f.empreinte, "{} en {:#x}", f.nom, f.adresse);
        }
        for (vtable, l, tr) in &e.messages {
            assert_eq!(case(t, vtable + LIRE), l.adresse, "{}", l.nom);
            assert_eq!(case(t, vtable + TRAITER), tr.adresse, "{}", tr.nom);
        }
        // Chaque retour suit une lecture par la vtable, dans la fonction qui la contient.
        let dans = [0, 0, 1, 1, 2, 3, 4];
        for ((retour, (nom, _)), k) in e.retours.iter().zip(SITES).zip(dans) {
            let f = &e.fonctions[k];
            assert!((f.adresse..f.adresse + f.taille).contains(retour), "{nom} hors de {}", f.nom);
        }
    }

    #[test]
    fn exe_arm64() {
        let Some(b) = exe() else { return };
        let t = tranche(&b, 0x0100_000c).expect("tranche arm64");
        verifier_fichier(t, &ARM);
        for (retour, (nom, _)) in ARM.retours.iter().zip(SITES) {
            // ldr x8, [x8, #0x38] … blr x8
            assert_eq!(mot(t, retour - 4), 0xd63f_0100, "{nom} : blr x8");
            assert!((2..=9).any(|k| mot(t, retour - 4 * k) == 0xf940_1d08), "{nom} : ldr x8, [x8, #0x38]");
        }
        // Les comptes lus en w3 = 4 : la garde ne regarde que n == 4.
        for (retour, (nom, _)) in ARM.retours.iter().zip(SITES) {
            assert!((2..=9).any(|k| mot(t, retour - 4 * k) == 0x5280_0083), "{nom} : mov w3, #4");
        }
        // Le prologue recopié : sub sp ; stp ; stp ; add x29 (rien de relatif).
        assert_eq!(&[mot(t, ARM.lecture.adresse), mot(t, ARM.lecture.adresse + 12)], &[0xd101_c3ff, 0x9101_83fd]);
        // La lecture de champ appelle la lecture de tampon, vtable + 0x40.
        assert_eq!(mot(t, ARM.lecture.adresse + 0x44), 0xf940_2108, "ldr x8, [x8, #0x40]");
        // La variante « longueur » : drapeaux en + 0xc (x22), longueur en + 8 (x23).
        assert_eq!(mot(t, 0x1_00cd_b1b8), 0x9100_3016, "add x22, x0, #0xc");
        assert_eq!(mot(t, 0x1_00cd_b21c), 0xaa17_03e2, "mov x2, x23");
        // Le pointeur de la configuration : adrp x21 + ldr x8, [x21, #0x60].
        let adrp = mot(t, ARM.singleton.adresse + 0x10);
        let page = ((((adrp >> 5) & 0x7_ffff) << 2 | (adrp >> 29) & 3) as usize) << 12;
        assert_eq!(((ARM.singleton.adresse + 0x10) & !0xfff) + page, ARM.configuration & !0xfff);
        assert_eq!(mot(t, ARM.singleton.adresse + 0x14), 0xf940_32a8, "ldr x8, [x21, #0x60]");
        // Carte : marqueur de fin en + 0x30, première entrée en + 0x38 (`TypedVariantMap::Copy`).
        assert_eq!(mot(t, 0x1_00cd_55f0), 0x9100_c29c, "add x28, x20, #0x30");
        assert_eq!(mot(t, 0x1_00cd_55f4), 0xf940_1e96, "ldr x22, [x20, #0x38]");
        // Les champs des messages, lus par leur traitement.
        assert_eq!(mot(t, 0x1_011f_5d04), 0xb944_6008, "NetGameConfig : ldr w8, [x0, #0x460]");
        assert_eq!(mot(t, 0x1_011f_5d20), 0x9111_c261, "NetGameConfig : add x1, x19, #0x470");
        assert_eq!(mot(t, 0x1_011f_64c0), 0xb940_3c08, "NetPlayerInfo : ldr w8, [x0, #0x3c]");
        assert_eq!(mot(t, 0x1_011f_64e0), 0xf941_7009, "NetPlayerInfo : ldr x9, [x0, #0x2e0]");
    }

    #[test]
    fn exe_x86_64() {
        let Some(b) = exe() else { return };
        let t = tranche(&b, 0x0100_0007).expect("tranche x86_64");
        verifier_fichier(t, &X86);
        for (retour, (nom, _)) in X86.retours.iter().zip(SITES) {
            assert_eq!(octets(t, retour - 3, 3), [0xff, 0x50, 0x38], "{nom} : call [rax+0x38]");
            // mov ecx, 4 dans les vingt octets d'avant.
            let avant = octets(t, retour - 23, 20);
            assert!(avant.windows(5).any(|w| w == [0xb9, 4, 0, 0, 0]), "{nom} : mov ecx, 4");
        }
        assert_eq!(
            octets(t, X86.lecture.adresse, X86.prologue),
            [0x55, 0x48, 0x89, 0xe5, 0x41, 0x57, 0x41, 0x56, 0x53, 0x48, 0x83, 0xec, 0x58, 0x48, 0x89, 0xf3]
        );
        assert_eq!(octets(t, X86.lecture.adresse + 0x56, 3), [0xff, 0x50, 0x40], "call [rax+0x40]");
        // Le pointeur de la configuration : cmp qword [rip+d], 0.
        let at = X86.singleton.adresse + 0xa;
        assert_eq!(octets(t, at, 3), [0x48, 0x83, 0x3d]);
        let d = i32::from_le_bytes(octets(t, at + 3, 4).try_into().unwrap());
        assert_eq!((at as i64 + 8 + d as i64) as usize, X86.configuration);
        // Carte : marqueur de fin en + 0x30, première entrée en + 0x38 (`TypedVariantMap::Copy`).
        assert_eq!(octets(t, 0x1_00d9_bd2f, 8), [0x49, 0x8d, 0x5e, 0x30, 0x4d, 0x8b, 0x6e, 0x38]);
        // Les champs des messages, lus par leur traitement.
        assert_eq!(octets(t, 0x1_0129_043c, 7), [0x83, 0xbf, 0x60, 0x04, 0, 0, 0], "NetGameConfig : cmp [rdi+0x460], 0");
        assert_eq!(octets(t, 0x1_0129_0461, 7), [0x48, 0x8d, 0xb3, 0x70, 0x04, 0, 0], "NetGameConfig : lea rsi, [rbx+0x470]");
        assert_eq!(octets(t, 0x1_0129_0c59, 4), [0x83, 0x7f, 0x3c, 0xff], "NetPlayerInfo : cmp [rdi+0x3c], -1");
        assert_eq!(octets(t, 0x1_0129_0c75, 7), [0x48, 0x03, 0xb8, 0xe0, 0x02, 0, 0], "NetPlayerInfo : add rdi, [rax+0x2e0]");
    }

    #[test]
    fn natives_et_cale() {
        use super::super::salon_texte::PARTIE_BLOCK;
        for nom in ["Civ6Proxy_GardeMessages", "Civ6Proxy_GardeWipes"] {
            assert!(PARTIE_BLOCK.contains(nom) && CALE_PARTIE.contains(&format!("{nom} = function")), "{nom}");
        }
        for (_, n) in NATIVES_PARTIE {
            assert!(CALE_PARTIE.contains(n.trim_end_matches('\0')), "{n}");
        }
    }
}
