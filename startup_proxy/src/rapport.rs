//! Signalement d'un bug depuis la partie (voir `rapport.lua` et `rapport_worker/README.md`).
//!
//! Un bouton « Signaler un bug (BGE) » est ajouté au menu Échap, juste sous « Options » :
//! - **XML.** Après la lecture d'`InGameTopOptionsMenu.xml`, l'élément du bouton `OptionsButton` est
//!   recopié juste après lui, sous l'ID `BGD_RapportButton`, sans son texte : même style, même taille,
//!   dans la même pile. À la fin du contexte, le formulaire du rapport (`rapport_formulaire.xml` :
//!   explication, champ de texte pour décrire le problème, Envoyer et Annuler), puis l'instance
//!   `PopupDialog` si le menu ne l'a pas (suivi de l'envoi et résultat).
//! - **Lua.** `rapport.lua` est ajouté à la fin d'`InGameTopOptionsMenu.lua` (que MPH inclut depuis
//!   son remplaçant), après avoir posé trois fonctions natives : `Civ6Proxy_RapportEnvoyer(meta)`,
//!   `Civ6Proxy_RapportEtat()` et `Civ6Proxy_Journal(texte)`.
//! - **Le suivi.** Le menu est caché dès que le joueur le ferme, et la partie est souvent en pause :
//!   ni ses images ni les événements du jeu ne suivent alors l'envoi. `InGame.xml` reçoit un
//!   minuteur (`BGD_RapportMinuteur`, une `SlideAnim`), et `InGame.lua` le bloc `rapport_suivi.lua`,
//!   qui interroge le thread toutes les 0,5 s environ. La fin (`rapport_fin.lua`) : un message à
//!   tous, et une ligne du chat que seul le joueur local voit (numéro du rapport, ou chemin du zip,
//!   et le contact), sans popup : celui du menu ne se voyait qu'en rouvrant le menu.
//!
//! L'envoi tourne dans un thread, pour ne pas figer le jeu : il attend la sauvegarde demandée par le
//! bloc (`BGE_rapport.Civ6Save`), rassemble les journaux, les derniers autosaves et les réglages,
//! les compresse en un zip, puis l'envoie au relais (`RELAIS`) par WinHTTP (`http`). Le
//! relais (Cloudflare Worker) garde le zip et ouvre un fil dans le forum Discord des rapports ; il
//! rend le numéro du rapport. Sans relais, ou s'il échoue, le zip est posé sur le Bureau.
//!
//! Le zip :
//! - `meta.json` : version de BGE, exe (DX11 ou DX12), ce que dit le bloc Lua (tour, joueur, civ,
//!   multijoueur…), la liste des fichiers ;
//! - `bge/RolloverProxy.log`, `bge/rollover_proxy.cfg` ;
//! - `logs/…`: the game's `Logs` folder except `FiraxisLive.log` and `EOS.log` (they hold the
//!   player's account tokens), `AppOptions.txt` and `Mods.sqlite`;
//! - `saves/…` : la sauvegarde du rapport et les 3 derniers autosaves.
//!
//! Text files over 20 MB keep their first 2 MB (the session's lobby and launch) and their last
//! 18 MB, cut at line starts, and the Windows user name is removed from paths
//! (`C:\Users\<utilisateur>`).
//! Under Wine, the Linux user name is removed too (`/home/<utilisateur>`, `Z:\home\<utilisateur>`,
//! and the automount folders `/run/media/<utilisateur>`, `/media/<utilisateur>`).

pub(crate) use crate::rapport_texte::*;
use crate::options::{hks, publish_natives, push_str, Natives};
use crate::salon::lua_log;
use crate::log;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
// ---------------------------------------------------------------------------------------------
// Dossiers de Windows.

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const FOLDERID_DOCUMENTS: Guid = Guid(0xFDD3_9AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]);
const FOLDERID_DESKTOP: Guid = Guid(0xB4BF_CC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]);

/// Dossier connu de Windows (Documents, Bureau), redirections OneDrive comprises. shell32 et ole32
/// sont chargées à la demande : ce proxy est chargé très tôt, on n'alourdit pas ses imports.
fn dossier_connu(id: &Guid) -> Option<PathBuf> {
    use crate::win::{wide, GetProcAddress, LoadLibraryW};
    type GetPath = unsafe extern "system" fn(*const Guid, u32, *mut std::ffi::c_void, *mut *mut u16) -> i32;
    type Free = unsafe extern "system" fn(*mut std::ffi::c_void);
    unsafe {
        let shell = LoadLibraryW(wide("shell32.dll").as_ptr());
        let ole = LoadLibraryW(wide("ole32.dll").as_ptr());
        if shell.is_null() || ole.is_null() {
            return None;
        }
        let get = GetProcAddress(shell, b"SHGetKnownFolderPath\0".as_ptr());
        let free = GetProcAddress(ole, b"CoTaskMemFree\0".as_ptr());
        if get.is_null() || free.is_null() {
            return None;
        }
        let (get, free): (GetPath, Free) = (std::mem::transmute(get), std::mem::transmute(free));
        let mut p: *mut u16 = std::ptr::null_mut();
        let r = get(id, 0, std::ptr::null_mut(), &mut p);
        if r != 0 || p.is_null() {
            return None;
        }
        let n = (0..).take_while(|&i| *p.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        free(p as *mut _);
        Some(PathBuf::from(s))
    }
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

fn dossier_civ_local() -> Option<PathBuf> {
    Some(local_app_data()?.join("Firaxis Games").join("Sid Meier's Civilization VI"))
}

fn dossier_saves() -> Option<PathBuf> {
    let docs = dossier_connu(&FOLDERID_DOCUMENTS).or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("Documents")))?;
    Some(docs.join("My Games").join("Sid Meier's Civilization VI").join("Saves"))
}

fn dossier_rapports() -> Option<PathBuf> {
    Some(local_app_data()?.join("BetterGameExperience").join("rapports"))
}

fn collecter(lua: &[(String, String)], depart: SystemTime) -> Collecte {
    let utilisateur = std::env::var("USERNAME").unwrap_or_default();
    // Under Wine, logs also hold Unix paths (Z:\home\<name>\…), with the Linux user name.
    let home = if crate::wine::is_wine() { crate::wine::unix_home() } else { None };
    let mut base = Vec::new();
    let mut ajouter = |nom: String, p: &Path| {
        if let Some(d) = lire_fichier(p, &utilisateur, home.as_deref()) {
            base.push((nom, d));
        }
    };
    if let Some(dir) = local_app_data() {
        ajouter("bge/RolloverProxy.log".into(), &dir.join("Civ6RolloverProxy").join("RolloverProxy.log"));
    }
    if let Some(dir) = crate::options::gamecore_dir() {
        ajouter(format!("bge/{}", crate::options::CFG_NAME), &dir.join(crate::options::CFG_NAME));
    }
    if let Some(civ) = dossier_civ_local() {
        for e in std::fs::read_dir(civ.join("Logs")).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_file() && !holds_tokens(&nom_fichier(&p)) {
                ajouter(format!("logs/{}", nom_fichier(&p)), &p);
            }
        }
        for f in ["AppOptions.txt", "Mods.sqlite"] {
            ajouter(format!("logs/{f}"), &civ.join(f));
        }
    }

    let mut saves = Vec::new();
    if let Some(dir) = dossier_saves() {
        match attendre_sauvegarde(&dir, depart) {
            Some(p) => {
                if let Ok(d) = std::fs::read(&p) {
                    saves.push((format!("saves/{}", nom_fichier(&p)), d));
                }
            }
            None => log("rapport : sauvegarde du rapport introuvable, autosaves seuls"),
        }
        let multi = lua.iter().any(|(k, v)| k == "multijoueur" && v == "1");
        let dossiers: &[&str] = if multi { &["Multi"] } else { &["Single", "Hotseat"] };
        let mut auto: Vec<(SystemTime, PathBuf)> = dossiers.iter().flat_map(|m| saves_de(&dir.join(m).join("auto"))).collect();
        auto.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, p) in auto.into_iter().take(AUTOSAVES) {
            if let Ok(d) = std::fs::read(&p) {
                saves.push((format!("saves/auto/{}", nom_fichier(&p)), d));
            }
        }
    }
    Collecte { base, saves }
}


/// Steam ID 64 bits d'un compte Steam : `ActiveUser`, l'ID de compte 32 bits, plus la base des comptes
/// individuels.
pub fn steam_id64(compte: u32) -> Option<String> {
    (compte != 0).then(|| (76_561_197_960_265_728u64 + compte as u64).to_string())
}

/// `ActiveUser` dans la sortie de `reg query` : `    ActiveUser    REG_DWORD    0x1a2b3c`.
pub fn lire_active_user(sortie: &str) -> Option<u32> {
    let ligne = sortie.lines().find(|l| l.trim_start().starts_with("ActiveUser"))?;
    let hex = ligne.split_whitespace().last()?.strip_prefix("0x")?;
    u32::from_str_radix(hex, 16).ok()
}

/// Le compte Steam connecté sur cette machine (registre de Steam), pour un rapport fait en solo, où
/// le jeu ne donne pas toujours l'identifiant du joueur.
fn steam_id_windows() -> Option<String> {
    let root = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
    let out = Command::new(PathBuf::from(root).join("System32\\reg.exe"))
        .args(["query", r"HKCU\Software\Valve\Steam\ActiveProcess", "/v", "ActiveUser"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    steam_id64(lire_active_user(&String::from_utf8_lossy(&out.stdout))?)
}

/// `Windows 10.0.22631`, from `RtlGetVersion`: unlike `GetVersionEx`, it is not capped by the exe's
/// manifest. Under Wine, the Windows version the prefix emulates.
fn version_windows() -> Option<String> {
    use crate::win::{wide, GetModuleHandleW, GetProcAddress};
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        csd: [u16; 128],
    }
    type RtlGetVersion = unsafe extern "system" fn(*mut OsVersionInfo) -> i32;
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        if ntdll.is_null() {
            return None;
        }
        let function = GetProcAddress(ntdll, b"RtlGetVersion\0".as_ptr());
        if function.is_null() {
            return None;
        }
        let function: RtlGetVersion = std::mem::transmute(function);
        let mut info = OsVersionInfo { size: std::mem::size_of::<OsVersionInfo>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
        (function(&mut info) == 0).then(|| format!("Windows {}.{}.{}", info.major, info.minor, info.build))
    }
}

/// `systeme` of meta.json: the Windows version, or under Wine the host system first.
fn systeme() -> String {
    let windows = version_windows().unwrap_or_else(|| "Windows ?".into());
    let wine = crate::wine::versions();
    texte_systeme(&windows, wine.as_ref().map(|(w, h)| (w.as_str(), h.as_str())))
}

/// `Windows 10.0.22631`, or under Wine `Linux 6.12.1 (Wine 9.0, Windows 10.0.19045)`.
fn texte_systeme(windows: &str, wine: Option<(&str, &str)>) -> String {
    match wine {
        None => windows.to_string(),
        Some((version, "")) => format!("Wine {version} ({windows})"),
        Some((version, host)) => format!("{host} (Wine {version}, {windows})"),
    }
}

fn infos_proxy() -> Vec<(&'static str, String)> {
    let exe = std::env::current_exe().ok().map(|p| nom_fichier(&p)).unwrap_or_default();
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    vec![
        ("bge_version", crate::version::VERSION.to_string()),
        ("bge_release", crate::version::RELEASE.unwrap_or("locale").to_string()),
        ("exe", exe),
        ("systeme", systeme()),
        ("date_unix", secs.to_string()),
        ("steam_id_windows", steam_id_windows().unwrap_or_default()),
    ]
}


fn url_relais() -> Option<String> {
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    url_du_fichier(&cfg).or_else(|| RELAIS.map(str::to_string)).filter(|u| u.starts_with("https://"))
}

/// Uploads the zip to the relay as `multipart/form-data` (field `archive`).
fn envoyer_zip(url: &str, dir: &Path, nom: &str) -> Result<String, String> {
    let data = std::fs::read(dir.join(nom)).map_err(|e| format!("lecture de {nom} : {e}"))?;
    let version = crate::version::RELEASE.unwrap_or(crate::version::VERSION);
    let headers = [("X-BGE-Version", version), ("X-BGE-Cle", CLE_CLIENT)];
    let (code, corps) = crate::http::post_file(url, &headers, "archive", nom, "application/zip", &data, 300_000)?;
    if code != 200 {
        let corps: String = corps.chars().take(200).collect();
        return Err(format!("le relais a répondu {code} ({})", corps.trim()));
    }
    lire_id(&corps).ok_or_else(|| "réponse du relais sans numéro de rapport".to_string())
}

fn executer(lua: Vec<(String, String)>, depart: SystemTime) -> Resultat {
    let collecte = collecter(&lua, depart);
    let z = construire_zip(&lua, &infos_proxy(), collecte);
    let secs = depart.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let nom = format!("BGE_rapport_{secs}.zip");
    let Some(dir) = dossier_rapports() else {
        return Resultat { ok: false, texte: "dossier LOCALAPPDATA introuvable".into(), archive: String::new() };
    };
    let chemin = dir.join(&nom);
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&chemin, &z)) {
        return Resultat { ok: false, texte: format!("écriture de {} impossible : {e}", chemin.display()), archive: String::new() };
    }
    elaguer(&dir);
    log(&format!("rapport : {} écrit ({} octets)", chemin.display(), z.len()));
    let envoi = match url_relais() {
        Some(url) => envoyer_zip(&url, &dir, &nom),
        None => Err("relais non configuré".into()),
    };
    match envoi {
        Ok(id) => {
            log(&format!("rapport : envoyé, numéro {id}"));
            Resultat { ok: true, texte: id, archive: chemin_affiche(&chemin) }
        }
        Err(e) => {
            log(&format!("rapport : envoi impossible : {e}"));
            // Sur le Bureau : le joueur le trouve sans chercher, pour le poster lui-même.
            let archive = bureau()
                .map(|d| d.join(&nom))
                .filter(|p| std::fs::copy(&chemin, p).is_ok())
                .unwrap_or(chemin);
            Resultat { ok: false, texte: e, archive: chemin_affiche(&archive) }
        }
    }
}

/// Le Bureau du joueur. Under Wine, the Linux desktop: the prefix's Windows desktop is a folder
/// nobody opens.
fn bureau() -> Option<PathBuf> {
    if crate::wine::is_wine() {
        return crate::wine::desktop_dir();
    }
    dossier_connu(&FOLDERID_DESKTOP)
}

/// Chemin montré au joueur. Under Wine, its Unix form: the one the player's file manager shows.
fn chemin_affiche(p: &Path) -> String {
    if crate::wine::is_wine() {
        if let Some(unix) = crate::wine::to_unix(p) {
            return unix;
        }
    }
    p.display().to_string()
}

/// Lance l'envoi dans un thread ; faux s'il y en a déjà un.
fn lancer(lua: Vec<(String, String)>) -> bool {
    {
        let mut e = ETAT.lock().unwrap();
        if matches!(*e, Etat::EnCours) {
            return false;
        }
        *e = Etat::EnCours;
    }
    let depart = SystemTime::now();
    log(&format!("rapport : envoi lancé ({})", lua.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ")));
    std::thread::spawn(move || {
        let r = executer(lua, depart);
        *ETAT.lock().unwrap() = Etat::Fini(r);
    });
    true
}

// ---------------------------------------------------------------------------------------------
// Fonctions natives.

/// `Civ6Proxy_RapportEnvoyer(lignes)`, lignes `clé=valeur` → 1 ; ou nil et la raison.
unsafe extern "C-unwind" fn lua_envoyer(l: *mut std::ffi::c_void) -> i32 {
    let Some(h) = hks() else { return 0 };
    let mut len = 0usize;
    let p = (h.to_lstring)(l, 1, &mut len);
    let lignes = if p.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned() };
    if lancer(lire_meta(&lignes)) {
        (h.push_integer)(l, 1);
        1
    } else {
        (h.push_nil)(l);
        push_str(h, l, "un envoi est déjà en cours");
        2
    }
}

/// `Civ6Proxy_RapportEtat()` → "" tant que rien n'est fini ; puis, une seule fois, "ok", le numéro
/// et le zip gardé, ou "echec", la raison et le zip (sur le Bureau si possible).
unsafe extern "C-unwind" fn lua_etat(l: *mut std::ffi::c_void) -> i32 {
    let Some(h) = hks() else { return 0 };
    let fini = {
        let mut e = ETAT.lock().unwrap();
        match std::mem::replace(&mut *e, Etat::Libre) {
            Etat::Fini(r) => Some(r),
            autre => {
                *e = autre;
                None
            }
        }
    };
    match fini {
        None => {
            push_str(h, l, "");
            1
        }
        Some(r) => {
            push_str(h, l, if r.ok { "ok" } else { "echec" });
            push_str(h, l, &r.texte);
            push_str(h, l, &r.archive);
            3
        }
    }
}

pub const NATIVES: Natives = &[
    (lua_envoyer, b"Civ6Proxy_RapportEnvoyer\0"),
    (lua_etat, b"Civ6Proxy_RapportEtat\0"),
    (lua_log, b"Civ6Proxy_Journal\0"),
    (crate::salon::lua_version_non_prise_en_charge, b"Civ6Proxy_VersionNonPriseEnCharge\0"),
];

const SUIVI_NATIVES: Natives = &[(lua_etat, b"Civ6Proxy_RapportEtat\0"), (lua_log, b"Civ6Proxy_Journal\0")];

/// Appelée par l'accroche sur InGame.lua, après le bloc de `salon` : pose les natives du suivi, puis
/// ajoute son bloc au texte.
pub unsafe fn prepare_suivi(l: *mut std::ffi::c_void, mut text: Vec<u8>) -> Vec<u8> {
    publish_natives(l, SUIVI_NATIVES, "rapport");
    text.extend_from_slice(b"\r\n");
    text.extend_from_slice(SUIVI_BLOCK.as_bytes());
    text
}

/// Appelée par l'accroche sur InGameTopOptionsMenu.lua : pose les natives, puis rend le texte à compiler.
pub unsafe fn prepare(l: *mut std::ffi::c_void, src: &[u8]) -> Vec<u8> {
    publish_natives(l, NATIVES, "rapport");
    patch_menu_lua(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENU: &str = "<Context>\r\n\t<Stack ID=\"MainStack\">\r\n\t\t<GridButton ID=\"ReturnButton\" Style=\"MainButton\" String=\"LOC_GAME_MENU_RETURN\"/>\r\n\t\t<GridButton ID=\"OptionsButton\" Style=\"MainButton\" Size=\"250,41\" String=\"LOC_GAME_MENU_OPTIONS\" ToolTip=\"LOC_X\"/>\r\n\t\t<GridButton ID=\"ExitGameButton\" Style=\"MainButton\" String=\"LOC_GAME_MENU_EXIT_TO_DESKTOP\"/>\r\n\t</Stack>\r\n\t<Include File=\"PopupDialog\" />\r\n\t<MakeInstance Name=\"PopupDialog\" />\r\n</Context>";

    #[test]
    fn bouton_sous_options() {
        let out = String::from_utf8(patch_menu_xml(MENU.as_bytes()).unwrap()).unwrap();
        let (opt, rap, exit) = (out.find(ANCRE).unwrap(), out.find("ID=\"BGD_RapportButton\"").unwrap(), out.find("ExitGameButton").unwrap());
        assert!(opt < rap && rap < exit, "{out}");
        assert!(out.contains("\t\t<GridButton ID=\"BGD_RapportButton\" Style=\"MainButton\" Size=\"250,41\"/>"), "{out}");
        assert_eq!(out.matches("<MakeInstance Name=\"PopupDialog\"").count(), 1);
        // Formulaire à la fin du contexte, une fois, avec ses contrôles.
        let (form, fin) = (out.find("ID=\"BGD_RapportFond\"").unwrap(), out.rfind("</Context>").unwrap());
        assert!(exit < form && form < fin, "{out}");
        assert_eq!(out.matches("ID=\"BGD_RapportFond\"").count(), 1);
        assert!(patch_menu_xml(out.as_bytes()).is_err(), "pas deux fois");
        let err = patch_menu_xml(b"<Context><GridButton ID=\"ReturnButton\"/></Context>").unwrap_err();
        assert!(err.contains("ReturnButton"), "{err}");
    }

    #[test]
    fn bouton_avec_enfants() {
        let src = "<Context>\n  <Stack>\n    <GridButton ID=\"OptionsButton\" String=\"X\">\n      <Label ID=\"OptionsLabel\"/>\n      <GridButton ID=\"Inner\"></GridButton>\n    </GridButton>\n    <GridButton ID=\"Exit\"/>\n  </Stack>\n</Context>";
        let out = String::from_utf8(patch_menu_xml(src.as_bytes()).unwrap()).unwrap();
        assert!(out.contains("<GridButton ID=\"BGD_RapportButton\">\n      <Label ID=\"BGD_Rapport_OptionsLabel\"/>\n      <GridButton ID=\"BGD_Rapport_Inner\"></GridButton>\n    </GridButton>"), "{out}");
        assert!(out.find("BGD_RapportButton").unwrap() < out.find("ID=\"Exit\"").unwrap());
        assert!(out.contains("<MakeInstance Name=\"PopupDialog\" />"), "instance ajoutée si absente : {out}");
    }

    #[test]
    fn natives_employees() {
        assert!(patch_menu_lua(b"x = 1").starts_with(b"x = 1\r\n-- "));
        for &(_, name) in NATIVES {
            let name = std::str::from_utf8(&name[..name.len() - 1]).unwrap();
            assert!(LUA_BLOCK.contains(name), "{name} posée mais pas utilisée");
        }
        assert!(LUA_BLOCK.contains(ID_BOUTON));
        assert!(LUA_BLOCK.contains(SAUVEGARDE));
        // Chaque contrôle nommé du formulaire est employé par le bloc.
        for id in FORMULAIRE.split("ID=\"").skip(1).filter_map(|s| s.split('"').next()) {
            assert!(LUA_BLOCK.contains(&format!("Controls.{id}")), "{id} dans le formulaire, inconnu du bloc");
        }
    }

    #[test]
    fn minuteur_du_suivi() {
        let out = String::from_utf8(patch_in_game_xml(b"<Context ID=\"InGame\">\r\n  <LuaContext FileName=\"X\"/>\r\n</Context>").unwrap()).unwrap();
        assert!(out.ends_with("Stopped=\"1\"/>\r\n</Context>"), "{out}");
        assert!(out.find("LuaContext").unwrap() < out.find("BGD_RapportMinuteur").unwrap(), "par-dessus les autres contextes");
        assert!(patch_in_game_xml(out.as_bytes()).is_err(), "pas deux fois");
        assert!(SUIVI_BLOCK.contains("Controls.BGD_RapportMinuteur") && SUIVI_BLOCK.contains("function BGD_RapportTerminer"));
        assert!(LUA_BLOCK.contains("LuaEvents.BGD_RapportSuivre()") && LUA_BLOCK.contains("LuaEvents.BGD_RapportFini.Add"));
        assert!(LUA_BLOCK.contains("function BGD_RapportTerminer"), "fin de secours dans le menu");
        for &(_, name) in SUIVI_NATIVES {
            let name = std::str::from_utf8(&name[..name.len() - 1]).unwrap();
            assert!(SUIVI_BLOCK.contains(name), "{name} posée mais pas utilisée");
        }
    }

    #[test]
    fn steam_id() {
        let sortie = "\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\\ActiveProcess\r\n    ActiveUser    REG_DWORD    0x2a\r\n\r\n";
        assert_eq!(lire_active_user(sortie), Some(42));
        assert_eq!(steam_id64(42).as_deref(), Some("76561197960265770"));
        assert_eq!(steam_id64(0), None, "Steam fermé : ActiveUser vaut 0");
        assert_eq!(lire_active_user("ERROR: The system was unable to find the specified registry key"), None);
    }

    /// La clé de la DLL est celle qu'attend le relais.
    #[test]
    fn cle_du_relais() {
        let worker = include_str!("../../rapport_worker/src/index.js");
        assert!(worker.contains(&format!("export const CLE_CLIENT = \"{CLE_CLIENT}\";")), "CLE_CLIENT différente dans rapport_worker/src/index.js");
        assert!(CLE_CLIENT.len() == 32 && CLE_CLIENT.bytes().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn textes_du_bloc() {
        let en = include_str!("../../textes/en_US.xml");
        let bloc = concat!(include_str!("rapport.lua"), include_str!("rapport_fin.lua"));
        let cles: Vec<&str> = bloc.split('"').filter(|s| s.starts_with("LOC_BGD_")).collect();
        assert!(cles.len() >= 10, "{cles:?}");
        for cle in cles {
            assert!(en.contains(&format!("Tag=\"{cle}\"")), "{cle} manque dans textes/en_US.xml");
        }
    }

    #[test]
    fn meta() {
        let lua = lire_meta("tour=12\njoueur=Jean \"le\" Bon\nsans egal\n=x\n");
        assert_eq!(lua, [("tour".to_string(), "12".to_string()), ("joueur".to_string(), "Jean \"le\" Bon".to_string())]);
        let j = meta_json(&lua, &[("exe", "a\\b".into())], &[("logs/Lua.log".into(), 3)]);
        assert!(j.contains("\"joueur\": \"Jean \\\"le\\\" Bon\""), "{j}");
        assert!(j.contains("\"exe\": \"a\\\\b\""), "{j}");
        assert!(j.contains("{\"nom\": \"logs/Lua.log\", \"octets\": 3}"), "{j}");
    }

    #[test]
    fn coupe_et_anonymise() {
        assert_eq!(couper(b"abc".to_vec(), 10), b"abc");
        let c = String::from_utf8(couper(b"ligne1\nligne2\nligne3\n".to_vec(), 10)).unwrap();
        assert!(c.ends_with("\r\nligne3\n") && c.starts_with("[BGE: 14 bytes removed]"), "{c}");
        // The start is kept too: 4 lines of "aaaa", 20 of "bbbb", 50 bytes kept.
        let data = [b"aaaa\n".repeat(4), b"bbbb\n".repeat(20)].concat();
        let c = String::from_utf8(couper(data, 50)).unwrap();
        assert_eq!(c, format!("aaaa\n[BGE: 75 bytes removed]\r\n{}", "bbbb\n".repeat(8)));
        let a = anonymiser(br"C:\Users\Jean\AppData et c:\users\JEAN\x, C:\Users\Jeanne\y, /Users/jean/z", "Jean");
        assert_eq!(String::from_utf8(a).unwrap(), r"C:\Users\<utilisateur>\AppData et c:\Users\<utilisateur>\x, C:\Users\Jeanne\y, /Users/<utilisateur>/z");
        assert_eq!(anonymiser(b"x", ""), b"x");
    }

    #[test]
    fn linux_user_name_removed() {
        let a = anonymiser_unix(br"HOME=/home/jean, Z:\home\jean\.steam, z:\HOME\JEAN\x, /home/jeanne/y, /home/jean", "/home/jean");
        assert_eq!(
            String::from_utf8(a).unwrap(),
            r"HOME=/home/<utilisateur>, Z:\home\<utilisateur>\.steam, z:\home\<utilisateur>\x, /home/jeanne/y, /home/<utilisateur>"
        );
        // Another parent (Fedora Atomic, Bazzite), and a trailing slash.
        let a = anonymiser_unix(br"Z:\var\home\deck\a /var/home/deck/b", "/var/home/deck/");
        assert_eq!(String::from_utf8(a).unwrap(), r"Z:\var\home\<utilisateur>\a /var/home/<utilisateur>/b");
        // Escaped, as written by `{:?}` or JSON (the report that showed it: `Some("Z:\\home\\…")`).
        let a = anonymiser_unix(br#"Some("Z:\\home\\jean\\.local") WINEHOMEDIR=Some("\\??\\Z:\\home\\jean")"#, "/home/jean");
        assert_eq!(String::from_utf8(a).unwrap(), r#"Some("Z:\\home\\<utilisateur>\\.local") WINEHOMEDIR=Some("\\??\\Z:\\home\\<utilisateur>")"#);
        assert_eq!(anonymiser(br#"{"p":"C:\\Users\\Jean\\AppData"}"#, "jean"), br#"{"p":"C:\\Users\\<utilisateur>\\AppData"}"#);
        // Steam libraries on automounted drives.
        let a = anonymiser_unix(br"/run/media/jean/Jeux/steamapps Z:\run\media\jean\Jeux /media/JEAN/x /media/jeanne/y", "/home/jean");
        assert_eq!(
            String::from_utf8(a).unwrap(),
            r"/run/media/<utilisateur>/Jeux/steamapps Z:\run\media\<utilisateur>\Jeux /media/<utilisateur>/x /media/jeanne/y"
        );
        assert_eq!(anonymiser_unix(b"x", "/"), b"x");
        assert_eq!(anonymiser_unix(b"x", ""), b"x");
    }

    #[test]
    fn system_text() {
        assert_eq!(texte_systeme("Windows 10.0.22631", None), "Windows 10.0.22631");
        assert_eq!(texte_systeme("Windows 10.0.19045", Some(("9.0", "Linux 6.12.1"))), "Linux 6.12.1 (Wine 9.0, Windows 10.0.19045)");
        assert_eq!(texte_systeme("Windows 10.0.19045", Some(("9.0", ""))), "Wine 9.0 (Windows 10.0.19045)");
    }

    #[test]
    fn token_logs_left_out() {
        assert!(holds_tokens("FiraxisLive.log") && holds_tokens("firaxislive.log") && holds_tokens("EOS.log"));
        assert!(!holds_tokens("Lua.log") && !holds_tokens("net_message_debug.log"));
    }

    #[test]
    fn reponse_du_relais() {
        assert_eq!(lire_id(r#"{"id":"BGE-7F3A","url":"x"}"#).as_deref(), Some("BGE-7F3A"));
        assert_eq!(lire_id(r#"{ "id" : "BGE-1" }"#).as_deref(), Some("BGE-1"));
        assert_eq!(lire_id(r#"{"id":"<script>"}"#), None);
        assert_eq!(lire_id("erreur"), None);
        assert_eq!(url_du_fichier("a=1\nrapport_url=https://x\nrapport_url= https://y \n").as_deref(), Some("https://y"));
        assert_eq!(url_du_fichier("rapport_url=\n"), None);
    }

    #[test]
    fn zip_lisible() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(dos_time(1_700_000_000), ((22 << 11) | (13 << 5) | 10, ((2023 - 1980) << 9) | (11 << 5) | 14));
        let texte = "Lua.log ".repeat(1000).into_bytes();
        let z = zip(&[("a.txt".into(), texte.clone()), ("é/b.bin".into(), vec![1, 2, 3])], 1_700_000_000);
        assert!(z.len() < texte.len() / 4, "texte compressé");
        assert_eq!(&z[..4], b"PK\x03\x04");
        assert_eq!(&z[z.len() - 22..z.len() - 18], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([z[z.len() - 12], z[z.len() - 11]]), 2);
    }

    /// Ce que le relais exige (rapport_worker/src/index.js, `lireMeta`) : meta.json en première
    /// entrée, taille compressée dans l'en-tête local, brut ou en deflate, 1 Mo au plus décompressé.
    #[test]
    fn meta_lisible_par_le_relais() {
        let lua = vec![("description".to_string(), "é\"\\\n".repeat(250)), ("tour".to_string(), "87".to_string())];
        let fichiers: Vec<(String, usize)> = (0..200).map(|i| (format!("logs/f{i}.log"), i)).collect();
        let meta = meta_json(&lua, &[("bge_version", "0.8.0".into())], &fichiers).into_bytes();
        for meta in [meta, b"{}".to_vec()] {
            let z = zip(&[("meta.json".into(), meta.clone()), ("logs/Lua.log".into(), vec![b'x'; 5000])], 1_700_000_000);
            let u16_a = |i: usize| u16::from_le_bytes([z[i], z[i + 1]]);
            let taille = u32::from_le_bytes(z[18..22].try_into().unwrap()) as usize;
            assert_eq!((&z[..4], &z[30..39], u16_a(26), u16_a(28)), (&b"PK\x03\x04"[..], &b"meta.json"[..], 9, 0));
            let corps = &z[39..39 + taille];
            let clair = match u16_a(8) {
                8 => miniz_oxide::inflate::decompress_to_vec(corps).unwrap(),
                0 => corps.to_vec(),
                m => panic!("méthode {m}"),
            };
            assert_eq!(clair, meta);
            assert!(clair.len() <= 1024 * 1024 && clair.starts_with(b"{"));
        }
    }
}
