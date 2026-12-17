//! Pings stuck at "0 ms" in the player list, on macOS: the counterpart of `pings.rs` (see its
//! header). Same settings (`actif=off`, `resend_pings=off`), same log lines (`pings:`).
//!
//! Found in Civ6_Exe_Child (Civ6 Aspyr 1.4.6), exe addresses (base `0x100000000`). The Steam
//! transport thread (strings "Sending keepalive on connection approaching timeout",
//! `FSteamTransportThread.cpp`) sends, every measuring round, a request ("SP", `'P'` at the second
//! byte) to each connection whose answer pending time (`+0x30`) is zero; otherwise a keepalive
//! (`' '`) and the elapsed time as the ping. The branch on `+0x30 == 0` is made unconditional, as
//! the removed `jnz` under Windows:
//!
//! | | arm64 | x86_64 |
//! |---|---|---|
//! | thread loop | `0x100c2185c` (`0xe30` bytes) | `0x100cd3a40` (`0x1020`) |
//! | site | `0x100c22190` : `cbz x8` → `b` | `0x100cd44f9` : `je rel32` → `jmp rel32 ; nop` |
//! | request branch (`'P'`) | `0x100c222e4` | `0x100cd487e` |
//!
//! The whole function's FNV-1a fingerprint is checked before writing.

use super::journal::log;
use super::options::lire;
use super::salon_texte::actif_off;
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
    fonction: 0x1_00c2_185c,
    taille: 0xe30,
    empreinte: 0x1c8f_f7f6_2b31_9045,
    site: 0x1_00c2_2190,
    // cbz x8, +0x154 → b +0x154
    original: &[0xa8, 0x0a, 0x00, 0xb4],
    corrige: &[0x55, 0x00, 0x00, 0x14],
};

const X86: Exe = Exe {
    fonction: 0x1_00cd_3a40,
    taille: 0x1020,
    empreinte: 0xe9f1_8663_c6ad_c6e7,
    site: 0x1_00cd_44f9,
    // je +0x37f → jmp +0x380 ; nop
    original: &[0x0f, 0x84, 0x7f, 0x03, 0x00, 0x00],
    corrige: &[0xe9, 0x80, 0x03, 0x00, 0x00, 0x90],
};

const EXE: Exe = if cfg!(target_arch = "x86_64") { X86 } else { ARM };

fn fnv(octets: &[u8]) -> u64 {
    octets.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// The `resend_pings` setting (last occurrence wins; `on` by default).
pub fn enabled(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("resend_pings=")).last().map(str::trim) != Some("off")
}

pub unsafe fn installer(_mh: *const macho::MachHeader64, slide: isize) -> Result<(), String> {
    let cfg = lire().unwrap_or_default();
    if actif_off(&cfg) {
        return Err("not installed (actif=off)".into());
    }
    if !enabled(&cfg) {
        log("pings: turned off (resend_pings=off)");
        return Ok(());
    }
    let image = |a: usize| (a as isize + slide) as usize;
    let e = &EXE;
    let site = std::slice::from_raw_parts(image(e.site) as *const u8, e.original.len());
    if site == e.corrige {
        log("pings: resend of unanswered pings already installed");
        return Ok(());
    }
    if fnv(std::slice::from_raw_parts(image(e.fonction) as *const u8, e.taille)) != e.empreinte {
        return Err("unknown exe, fix not installed".into());
    }
    let methode = patch::write_code(image(e.site), e.corrige)?;
    log(&format!("pings: resend of unanswered pings installed (macOS {}, {methode})", std::env::consts::ARCH));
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
        panic!("{a:#x} outside the segments");
    }

    #[test]
    fn setting() {
        assert!(enabled(""));
        assert!(!enabled("resend_pings=off"));
    }

    #[test]
    fn both_slices() {
        let Some(b) = exe() else { return };
        for (cpu, e) in [(0x0100_000c, &ARM), (0x0100_0007, &X86)] {
            assert_eq!(fnv(&octets(&b, cpu, e.fonction, e.taille)), e.empreinte, "{cpu:#x}");
            assert_eq!(octets(&b, cpu, e.site, e.original.len()), e.original, "{cpu:#x}");
            assert_eq!(e.original.len(), e.corrige.len());
        }
        // Both branches go to the request: 'P' stored first.
        assert_eq!(patch::cible_branche(ARM.site, u32::from_le_bytes(ARM.corrige.try_into().unwrap())), Some(0x1_00c2_22e4));
        assert_eq!(octets(&b, 0x0100_000c, 0x1_00c2_22e4, 4), 0x5280_0a08u32.to_le_bytes(), "mov w8, #0x50");
        assert_eq!(patch::cible_rel32_x86(X86.site, &X86.corrige[..5]), Some(0x1_00cd_487e));
        assert_eq!(octets(&b, 0x0100_0007, 0x1_00cd_487e, 7), [0xc6, 0x85, 0x99, 0xfd, 0xff, 0xff, 0x50], "mov byte [rbp-0x267], 'P'");
        // The test before: cmp qword [r15+0x30], 0.
        assert_eq!(octets(&b, 0x0100_0007, 0x1_00cd_44f4, 5), [0x49, 0x83, 0x7f, 0x30, 0x00]);
    }
}
