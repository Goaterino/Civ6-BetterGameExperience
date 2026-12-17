//! Plantages sous macOS : le jeu ne laisse pas de rapport (pas de .ips dans DiagnosticReports).
//! Un gestionnaire de SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGTRAP et SIGABRT écrit dans
//! RolloverProxy.log le signal, l'adresse fautive et la pile (chaîne des pointeurs de cadre),
//! chaque adresse en module + décalage (dladdr), puis rend la main au gestionnaire d'avant
//! (celui du jeu, ou le comportement par défaut) : le plantage suit son cours.
//!
//! Posé au démarrage, puis de nouveau quand GameCore est chargé si le jeu a remplacé le nôtre.

use super::journal::log;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
#[derive(Clone, Copy)]
struct SigAction {
    handler: usize,
    mask: u32,
    flags: c_int,
}

#[repr(C)]
struct DlInfo {
    fname: *const c_char,
    fbase: *mut c_void,
    sname: *const c_char,
    saddr: *mut c_void,
}

extern "C" {
    fn sigaction(sig: c_int, act: *const SigAction, old: *mut SigAction) -> c_int;
    fn raise(sig: c_int) -> c_int;
    fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
    static mach_task_self_: u32;
    fn mach_vm_read_overwrite(task: u32, addr: u64, size: u64, data: u64, outsize: *mut u64) -> i32;
}

const SA_ONSTACK: c_int = 0x1;
const SA_SIGINFO: c_int = 0x40;
const SIGNAUX: [(c_int, &str); 6] = [(4, "SIGILL"), (5, "SIGTRAP"), (6, "SIGABRT"), (8, "SIGFPE"), (10, "SIGBUS"), (11, "SIGSEGV")];
const MAX_CADRES: usize = 48;

static mut ANCIENS: [SigAction; 6] = [SigAction { handler: 0, mask: 0, flags: 0 }; 6];
static DEJA: AtomicBool = AtomicBool::new(false);

unsafe fn lire_u64(at: usize) -> Option<u64> {
    let mut v = 0u64;
    let mut lu = 0u64;
    (at != 0 && mach_vm_read_overwrite(mach_task_self_, at as u64, 8, &mut v as *mut u64 as u64, &mut lu) == 0 && lu == 8).then_some(v)
}

/// `module+0xdécalage (symbole)` pour une adresse de code.
unsafe fn situer(a: usize) -> String {
    let mut i: DlInfo = std::mem::zeroed();
    if a == 0 || dladdr(a as *const c_void, &mut i) == 0 || i.fname.is_null() {
        return format!("{a:#x} (?)");
    }
    let f = CStr::from_ptr(i.fname).to_string_lossy();
    let nom = f.rsplit('/').next().unwrap_or(&f).to_string();
    let sym = if i.sname.is_null() {
        String::new()
    } else {
        format!(" {}+{:#x}", CStr::from_ptr(i.sname).to_string_lossy(), a.wrapping_sub(i.saddr as usize))
    };
    format!("{a:#x} {nom}+{:#x}{sym}", a.wrapping_sub(i.fbase as usize))
}

/// (pc, pointeur de cadre, lr éventuel) depuis le contexte du signal.
unsafe fn registres(uc: *const u8) -> Option<(usize, usize, usize)> {
    // ucontext_t : uc_mcontext (pointeur) en +0x30 ; mcontext : état d'exception (16 octets) puis
    // état des registres.
    let mc = lire_u64(uc as usize + 0x30)? as usize;
    let ss = mc + 16;
    #[cfg(target_arch = "x86_64")]
    {
        // rax rbx rcx rdx rdi rsi rbp rsp r8…r15 rip
        Some((lire_u64(ss + 16 * 8)? as usize, lire_u64(ss + 6 * 8)? as usize, 0))
    }
    #[cfg(target_arch = "aarch64")]
    {
        // x0…x28, fp, lr, sp, pc
        Some((lire_u64(ss + 32 * 8)? as usize, lire_u64(ss + 29 * 8)? as usize, lire_u64(ss + 30 * 8)? as usize))
    }
}

const MOTS_PILE: usize = 512;
const MAX_MOTS_VUS: usize = 24;

unsafe fn etat_registres(uc: *const u8) -> Option<usize> {
    Some(lire_u64(uc as usize + 0x30)? as usize + 16)
}

/// Pointeur de pile au moment de la faute.
unsafe fn pointeur_pile(uc: *const u8) -> Option<usize> {
    let ss = etat_registres(uc)?;
    let i = if cfg!(target_arch = "x86_64") { 7 } else { 31 };
    lire_u64(ss + 8 * i).map(|v| v as usize)
}

/// Les registres généraux, nommés.
unsafe fn registres_texte(uc: *const u8) -> String {
    let Some(ss) = etat_registres(uc) else { return "?".into() };
    let noms: &[&str] = if cfg!(target_arch = "x86_64") {
        &["rax", "rbx", "rcx", "rdx", "rdi", "rsi", "rbp", "rsp", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"]
    } else {
        &["x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12", "x13", "x14", "x15", "x16", "x17", "x18", "x19", "x20", "x21", "x22", "x23", "x24", "x25", "x26", "x27", "x28", "fp", "lr", "sp"]
    };
    noms.iter()
        .enumerate()
        .map(|(i, n)| format!("{n}={:#x}", lire_u64(ss + 8 * i).unwrap_or(0)))
        .collect::<Vec<_>>()
        .join(" ")
}

extern "C" fn gestionnaire(sig: c_int, info: *const u8, uc: *const u8) {
    unsafe {
        let k = SIGNAUX.iter().position(|(s, _)| *s == sig);
        if !DEJA.swap(true, Ordering::Relaxed) {
            let nom = k.map(|k| SIGNAUX[k].1).unwrap_or("?");
            let adresse = if info.is_null() { 0 } else { lire_u64(info as usize + 24).unwrap_or(0) as usize };
            let mut lignes = vec![format!("plantage : {nom}, adresse {adresse:#x}")];
            if let Some((pc, mut fp, lr)) = registres(uc) {
                lignes.push(format!("  pc {}", situer(pc)));
                if lr != 0 {
                    lignes.push(format!("  lr {}", situer(lr)));
                }
                // Registres, puis les mots du haut de la pile qui tombent dans un module : quand le
                // saut est allé hors du code, le premier est l'adresse de retour de l'appelant.
                lignes.push(format!("  registres {}", registres_texte(uc)));
                if let Some(sp) = pointeur_pile(uc) {
                    let mut vus = 0;
                    for k in 0..MOTS_PILE {
                        let Some(v) = lire_u64(sp + 8 * k) else { break };
                        let texte = situer(v as usize);
                        if !texte.ends_with("(?)") {
                            lignes.push(format!("  pile+{:#x} {texte}", 8 * k));
                            vus += 1;
                            if vus == MAX_MOTS_VUS {
                                break;
                            }
                        }
                    }
                }
                for _ in 0..MAX_CADRES {
                    let (Some(suivant), Some(retour)) = (lire_u64(fp), lire_u64(fp + 8)) else { break };
                    if retour == 0 {
                        break;
                    }
                    lignes.push(format!("  {}", situer(retour as usize)));
                    if suivant as usize <= fp {
                        break;
                    }
                    fp = suivant as usize;
                }
            }
            log(&lignes.join("\n"));
        }
        // Le gestionnaire d'avant reprend : il est remis, puis le signal repart (faute rejouée en
        // revenant, ou relancé pour SIGABRT/SIGTRAP).
        if let Some(k) = k {
            let ancien = std::ptr::addr_of!(ANCIENS[k]).read();
            sigaction(sig, &ancien, std::ptr::null_mut());
        }
        if sig == 6 || sig == 5 {
            raise(sig);
        }
    }
}

/// Pose le gestionnaire sur chaque signal où il n'est pas déjà.
pub unsafe fn installer(quand: &str) {
    let nouveau = SigAction { handler: gestionnaire as *const () as usize, mask: 0, flags: SA_SIGINFO | SA_ONSTACK };
    let mut poses = Vec::new();
    for (k, (sig, nom)) in SIGNAUX.iter().enumerate() {
        let mut actuel: SigAction = std::mem::zeroed();
        if sigaction(*sig, std::ptr::null(), &mut actuel) != 0 || actuel.handler == gestionnaire as *const () as usize {
            continue;
        }
        if sigaction(*sig, &nouveau, std::ptr::null_mut()) == 0 {
            std::ptr::addr_of_mut!(ANCIENS[k]).write(actuel);
            poses.push(*nom);
        }
    }
    if !poses.is_empty() {
        log(&format!("plantage : gestionnaire posé {quand} ({})", poses.join(", ")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline(never)]
    unsafe fn fautif(p: *const u64) -> u64 {
        std::ptr::read_volatile(p)
    }

    /// Le côté qui plante, lancé seulement par `plantage_journalise` (variable BGE_TEST_PLANTAGE) :
    /// gestionnaire posé, lecture à l'adresse 8.
    #[test]
    fn plantage_enfant() {
        if std::env::var_os("BGE_TEST_PLANTAGE").is_none() {
            return;
        }
        unsafe {
            installer("test");
            fautif(8 as *const u64);
        }
    }

    /// Le binaire de test relancé dans un processus neuf (un `fork` d'un processus à plusieurs fils
    /// peut rester bloqué sur un verrou pris ailleurs) : le journal (dossier temporaire) dit le
    /// signal, l'adresse et la pile, et le processus meurt bien du signal.
    #[test]
    fn plantage_journalise() {
        use std::os::unix::process::ExitStatusExt;
        let dir = std::env::temp_dir().join(format!("bge_plantage_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("dylib")).unwrap();
        let statut = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "macos::plantage::tests::plantage_enfant", "--test-threads=1", "--nocapture"])
            .env("BGE_TEST_PLANTAGE", "1")
            .env("BGE_DYLIBS", dir.join("dylib"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(statut.signal(), Some(11), "mort par SIGSEGV ({statut:?})");
        let journal = std::fs::read_to_string(dir.join("RolloverProxy.log")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(journal.contains("gestionnaire posé test"), "{journal}");
        assert!(journal.contains("plantage : SIGSEGV, adresse 0x8"), "{journal}");
        assert!(journal.contains("  pc 0x"), "{journal}");
        assert!(journal.contains("  registres "), "{journal}");
        assert!(journal.lines().filter(|l| l.starts_with("  0x")).count() >= 2, "pile : {journal}");
    }
}
