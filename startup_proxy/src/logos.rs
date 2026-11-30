//! Les exes DX11 et DX12 importent bink2w64.dll, qui ouvre les vidéos par CreateFileA.
//! Le module et ses imports sont déjà résolus dans DllMain. On simule un fichier absent
//! pour les deux logos du jeu : l'exe passe à la suite comme quand on les a renommés.

use crate::{exe, log, win};
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleFileNameA(module: win::HMODULE, buf: *mut u8, size: u32) -> u32;
    fn GetFullPathNameA(path: *const c_char, size: u32, buf: *mut u8, part: *mut *mut u8) -> u32;
    fn SetLastError(error: u32);
}

type CreateFileA = unsafe extern "system" fn(
    *const c_char, u32, u32, *mut c_void, u32, u32, *mut c_void,
) -> *mut c_void;
const OPEN_EXISTING: u32 = 3;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

static CREATE_FILE: AtomicUsize = AtomicUsize::new(0);
static FILMS: OnceLock<Vec<u8>> = OnceLock::new();

fn separateur(c: u8) -> bool {
    matches!(c, b'/' | b'\\')
}

fn nom_logo(nom: &[u8]) -> bool {
    nom.eq_ignore_ascii_case(b"logos.bk2") || nom.eq_ignore_ascii_case(b"LOGO_2KFiraxis.bk2")
}

fn chemin_logo(chemin: &[u8], films: &[u8]) -> bool {
    let Some(fin) = chemin.iter().rposition(|&c| separateur(c)) else { return false };
    let dossier = &chemin[..fin];
    nom_logo(&chemin[fin + 1..]) && dossier.len() == films.len()
        && dossier.iter().zip(films).all(|(&a, &b)| a.eq_ignore_ascii_case(&b) || (separateur(a) && separateur(b)))
}

unsafe fn logo_du_jeu(chemin: *const c_char) -> bool {
    if chemin.is_null() || !CStr::from_ptr(chemin).to_bytes().rsplit(|&c| separateur(c)).next().is_some_and(nom_logo) {
        return false;
    }
    let Some(films) = FILMS.get() else { return false };
    // Bink reçoit un chemin ANSI, parfois relatif. Le résoudre comme le fait CreateFileA
    // avant de le comparer au dossier du jeu ; ailleurs, un fichier homonyme reste lisible.
    let mut absolu = [0u8; 260];
    let erreur = win::GetLastError();
    let n = GetFullPathNameA(chemin, absolu.len() as u32, absolu.as_mut_ptr(), std::ptr::null_mut()) as usize;
    SetLastError(erreur);
    n != 0 && n < absolu.len() && chemin_logo(&absolu[..n], films)
}

unsafe extern "system" fn ouvrir(
    chemin: *const c_char, acces: u32, partage: u32, securite: *mut c_void,
    creation: u32, attributs: u32, modele: *mut c_void,
) -> *mut c_void {
    if creation == OPEN_EXISTING && logo_du_jeu(chemin) {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return INVALID_HANDLE_VALUE;
    }
    let original: CreateFileA = std::mem::transmute(CREATE_FILE.load(Ordering::Relaxed));
    original(chemin, acces, partage, securite, creation, attributs, modele)
}

fn active(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("sauter_logos=")).last().map(str::trim) != Some("off")
}

unsafe fn poser() -> Result<(), &'static str> {
    let bink = win::GetModuleHandleW(win::wide("bink2w64.dll").as_ptr());
    if bink.is_null() {
        return Err("bink2w64.dll introuvable");
    }
    let slot = exe::iat_slot(bink as usize, "kernel32.dll", "CreateFileA").ok_or("import CreateFileA introuvable")?;
    let original = *(slot as *const usize);
    if original == 0 {
        return Err("import CreateFileA non résolu");
    }
    let mut chemin = [0u8; 260];
    let n = GetModuleFileNameA(std::ptr::null_mut(), chemin.as_mut_ptr(), chemin.len() as u32) as usize;
    if n == 0 || n >= chemin.len() {
        return Err("chemin de l'exe illisible");
    }
    // L'exe est dans Base\Binaries\Win64Steam, les vidéos dans Base\Platforms\Windows\Movies.
    let base = chemin[..n].rsplitn(4, |&c| separateur(c)).nth(3).ok_or("dossier Base introuvable")?;
    let mut films = base.to_vec();
    films.extend_from_slice(b"\\Platforms\\Windows\\Movies");
    FILMS.set(films).map_err(|_| "détour déjà posé")?;
    CREATE_FILE.store(original, Ordering::Relaxed);
    if !exe::write_slot(slot, ouvrir as *const () as usize) {
        return Err("VirtualProtect a échoué sur la table d'imports");
    }
    Ok(())
}

pub unsafe fn install() {
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    if crate::salon::actif_off(&cfg) || !active(&cfg) {
        return;
    }
    match poser() {
        Ok(()) => log("logos : ouverture des deux vidéos de démarrage détournée dans bink2w64.dll"),
        Err(e) => log(&format!("logos : détour non posé ({e})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins_des_logos() {
        let films = br"C:\Jeu\Base\Platforms\Windows\Movies";
        for chemin in [
            &br"C:\Jeu\Base\Platforms\Windows\Movies\logos.bk2"[..],
            br"c:/jeu/BASE/Platforms/windows/Movies/LOGO_2KFiraxis.BK2",
            br"C:/Jeu\Base/Platforms\Windows/Movies\LoGoS.Bk2",
            br"C:\Jeu\Base\Platforms\Windows\Movies\logo_2kfiraxis.bk2",
        ] {
            assert!(chemin_logo(chemin, films), "{chemin:?}");
        }
        for chemin in [
            &br"C:\Jeu\Base\Platforms\Windows\Movies\logos.bk2.old"[..],
            br"C:\Jeu\Base\Platforms\Windows\Movies\other_logos.bk2",
            br"C:\Jeu\Base\Platforms\Windows\Movies\civ6_cinematic.bk2",
            br"C:\Jeu\Base\Platforms\Windows\Movies\TitleBG.bk2",
            br"C:\Jeu\DLC\Platforms\Windows\Movies\logos.bk2",
            br"C:\Autre jeu\Base\Platforms\Windows\Movies\logos.bk2",
            br"logos.bk2",
        ] {
            assert!(!chemin_logo(chemin, films), "{chemin:?}");
        }
    }

    #[test]
    fn reglage() {
        assert!(active(""));
        assert!(!active("sauter_logos=off"));
        assert!(active("sauter_logos=off\r\n sauter_logos=on \r\n"));
    }
}
