//! Signalement d'un bug et version au menu principal sous macOS, le pendant de rapport.rs et de
//! l'indicateur de version de maj.rs (voir leurs en-têtes).
//!
//! **Rapport.** Mêmes textes que sous Windows (rapport_texte.rs) : le bouton « Signaler un bug (BGE) »
//! sous Options dans `InGameTopOptionsMenu.xml`, le formulaire, le minuteur dans `InGame.xml`
//! (macos_xml.rs), `rapport.lua` à la fin d'`InGameTopOptionsMenu.lua` et `rapport_suivi.lua` à la
//! fin d'`InGame.lua`. Le zip a le même contenu, pris aux dossiers du jeu sous macOS :
//! - `bge/` : `RolloverProxy.log` et `rollover_proxy.cfg` de `~/Library/Application Support/BetterGameExperience` ;
//! - `logs/` : `~/Library/Application Support/Sid Meier's Civilization VI/Firaxis Games/Sid Meier's Civilization VI/Logs`,
//!   sans `FiraxisLive.log` ni `EOS.log`, puis `AppOptions.txt` et `Mods.sqlite` ;
//! - `saves/` : `…/Sid Meier's Civilization VI/Sid Meier's Civilization VI/Saves`.
//!
//! Le nom de l'utilisateur est retiré des chemins (`/Users/<utilisateur>`). L'envoi passe par
//! `/usr/bin/curl` (toujours présent sous macOS), au même relais et avec les mêmes en-têtes. En cas
//! d'échec, le zip est copié sur le Bureau. Les rapports gardés vont dans
//! `BetterGameExperience/rapports`.
//!
//! Les natives rendent une seule chaîne (macos_options.rs dit pourquoi) : une cale Lua devant chaque
//! bloc rend `Civ6Proxy_RapportEnvoyer` et `Civ6Proxy_RapportEtat` tels que les blocs les attendent.
//!
//! **Version au menu principal.** `maj.lua` à la fin de `MainMenu.lua`, avec la version de ces dylibs :
//! sans `Civ6Proxy_MiseAJour`, le bloc ne cherche pas de mise à jour (le lanceur macOS s'en charge)
//! et ne fait qu'ajouter « BGE / <version> » à l'indicateur de version du menu.

use super::journal::{data_dir, log};
use super::options::{argument_n, publier, rendre, LuaCFn};
use super::rapport_texte::*;
use std::ffi::{c_int, c_void};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) use super::rapport_texte::{patch_in_game_xml, patch_menu_xml, SCRIPT, XML, XML_PARTIE};

// ---------------------------------------------------------------------------------------------
// Dossiers de macOS.

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `~/Library/Application Support/Sid Meier's Civilization VI` : le jeu y range ses deux dossiers.
fn dossier_civ() -> Option<PathBuf> {
    Some(home()?.join("Library/Application Support/Sid Meier's Civilization VI"))
}

/// Journaux, `AppOptions.txt`, `Mods.sqlite` (le `%LOCALAPPDATA%\Firaxis Games\…` de Windows).
fn dossier_civ_local() -> Option<PathBuf> {
    Some(dossier_civ()?.join("Firaxis Games/Sid Meier's Civilization VI"))
}

/// Sauvegardes (le `Documents\My Games\…\Saves` de Windows).
fn dossier_saves() -> Option<PathBuf> {
    Some(dossier_civ()?.join("Sid Meier's Civilization VI/Saves"))
}

fn dossier_rapports() -> Option<PathBuf> {
    Some(data_dir()?.join("rapports"))
}

fn bureau() -> Option<PathBuf> {
    Some(home()?.join("Desktop"))
}

// ---------------------------------------------------------------------------------------------
// Collecte et envoi.

fn collecter(lua: &[(String, String)], depart: SystemTime) -> Collecte {
    let utilisateur = std::env::var("USER").unwrap_or_default();
    let mut base = Vec::new();
    let mut ajouter = |nom: String, p: &Path| {
        if let Some(d) = lire_fichier(p, &utilisateur, None) {
            base.push((nom, d));
        }
    };
    if let Some(dir) = data_dir() {
        ajouter("bge/RolloverProxy.log".into(), &dir.join("RolloverProxy.log"));
        ajouter(format!("bge/{}", super::options_texte::CFG_NAME), &dir.join(super::options_texte::CFG_NAME));
    }
    if let Some(civ) = dossier_civ_local() {
        let mut logs: Vec<PathBuf> = std::fs::read_dir(civ.join("Logs")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        logs.sort();
        for p in logs {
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

/// Le compte Steam de `loginusers.vdf` : celui marqué `"MostRecent" "1"` ; sinon celui dont
/// `AccountName` est `auto` (`AutoLoginUser` de `registry.vdf`, les Steam récents n'écrivent plus
/// `MostRecent`) ; sinon le seul compte du fichier. Son SteamID 64 bits.
pub(crate) fn steam_id_vdf(vdf: &str, auto: Option<&str>) -> Option<String> {
    let (mut courant, mut tous, mut par_nom): (Option<&str>, Vec<&str>, Option<&str>) = (None, Vec::new(), None);
    for ligne in vdf.lines() {
        let mots: Vec<&str> = ligne.split('"').filter(|m| !m.trim().is_empty()).collect();
        match mots.as_slice() {
            [id] if id.len() == 17 && id.bytes().all(|b| b.is_ascii_digit()) => {
                courant = Some(id);
                tous.push(id);
            }
            [cle, valeur] if cle.eq_ignore_ascii_case("MostRecent") && *valeur == "1" => return courant.map(str::to_string),
            [cle, valeur] if cle.eq_ignore_ascii_case("AccountName") && auto.is_some_and(|a| a.eq_ignore_ascii_case(valeur)) => par_nom = courant,
            _ => {}
        }
    }
    par_nom.or(if tous.len() == 1 { tous.first().copied() } else { None }).map(str::to_string)
}

/// `"AutoLoginUser" "<compte>"` de `registry.vdf`.
fn auto_login(registry: &str) -> Option<String> {
    registry.lines().find_map(|l| {
        let mots: Vec<&str> = l.split('"').filter(|m| !m.trim().is_empty()).collect();
        match mots.as_slice() {
            [cle, valeur] if cle.eq_ignore_ascii_case("AutoLoginUser") && !valeur.is_empty() => Some(valeur.to_string()),
            _ => None,
        }
    })
}

fn steam_id_mac() -> Option<String> {
    let steam = home()?.join("Library/Application Support/Steam");
    let vdf = std::fs::read_to_string(steam.join("config/loginusers.vdf")).ok()?;
    let auto = std::fs::read_to_string(steam.join("registry.vdf")).ok().and_then(|r| auto_login(&r));
    steam_id_vdf(&vdf, auto.as_deref())
}

/// `macOS 15.5 (arm64)`, ou `(x86_64, Rosetta)` pour la version Intel sur une puce Apple.
fn systeme() -> String {
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "?".into());
    let rosetta = Command::new("/usr/sbin/sysctl")
        .args(["-n", "sysctl.proc_translated"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1");
    format!("macOS {version} ({}{})", std::env::consts::ARCH, if rosetta { ", Rosetta" } else { "" })
}

fn infos_proxy() -> Vec<(&'static str, String)> {
    let exe = std::env::current_exe().ok().map(|p| nom_fichier(&p)).unwrap_or_default();
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    vec![
        ("bge_version", super::version::VERSION.to_string()),
        ("bge_release", super::version::RELEASE.unwrap_or("locale").to_string()),
        ("exe", exe),
        ("systeme", systeme()),
        ("date_unix", secs.to_string()),
        // Même clé que sous Windows : le relais la lit (rapport_worker).
        ("steam_id_windows", steam_id_mac().unwrap_or_default()),
    ]
}

fn url_relais() -> Option<String> {
    let cfg = data_dir().and_then(|d| std::fs::read_to_string(d.join(super::options_texte::CFG_NAME)).ok()).unwrap_or_default();
    url_du_fichier(&cfg).or_else(|| RELAIS.map(str::to_string)).filter(|u| u.starts_with("https://"))
}

/// Code HTTP en dernière ligne (`-w`), le corps avant.
pub(crate) fn lire_sortie_curl(sortie: &str) -> Option<(u32, &str)> {
    let (corps, code) = sortie.trim_end().rsplit_once('\n').unwrap_or(("", sortie.trim_end()));
    Some((code.trim().parse().ok()?, corps))
}

/// Envoie le zip au relais en `multipart/form-data` (champ `archive`), par curl.
fn envoyer_zip(url: &str, chemin: &Path) -> Result<String, String> {
    let version = super::version::RELEASE.unwrap_or(super::version::VERSION);
    let out = Command::new("/usr/bin/curl")
        .args(["-sS", "--max-time", "300", "-w", "\n%{http_code}"])
        .args(["-H", &format!("X-BGE-Version: {version}"), "-H", &format!("X-BGE-Cle: {CLE_CLIENT}")])
        .arg("-F")
        .arg(format!("archive=@{};type=application/zip", chemin.display()))
        .arg(url)
        .output()
        .map_err(|e| format!("curl : {e}"))?;
    let sortie = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!("curl : {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let (code, corps) = lire_sortie_curl(&sortie).ok_or("réponse du relais illisible")?;
    if code != 200 {
        let corps: String = corps.chars().take(200).collect();
        return Err(format!("le relais a répondu {code} ({})", corps.trim()));
    }
    lire_id(corps).ok_or_else(|| "réponse du relais sans numéro de rapport".to_string())
}

fn executer(lua: Vec<(String, String)>, depart: SystemTime) -> Resultat {
    let collecte = collecter(&lua, depart);
    let z = construire_zip(&lua, &infos_proxy(), collecte);
    let secs = depart.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let nom = format!("BGE_rapport_{secs}.zip");
    let Some(dir) = dossier_rapports() else {
        return Resultat { ok: false, texte: "dossier BetterGameExperience introuvable".into(), archive: String::new() };
    };
    let chemin = dir.join(&nom);
    if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&chemin, &z)) {
        return Resultat { ok: false, texte: format!("écriture de {} impossible : {e}", chemin.display()), archive: String::new() };
    }
    elaguer(&dir);
    log(&format!("rapport : {} écrit ({} octets)", chemin.display(), z.len()));
    let envoi = match url_relais() {
        Some(url) => envoyer_zip(&url, &chemin),
        None => Err("relais non configuré".into()),
    };
    match envoi {
        Ok(id) => {
            log(&format!("rapport : envoyé, numéro {id}"));
            Resultat { ok: true, texte: id, archive: chemin.display().to_string() }
        }
        Err(e) => {
            log(&format!("rapport : envoi impossible : {e}"));
            let archive = bureau().map(|d| d.join(&nom)).filter(|p| std::fs::copy(&chemin, p).is_ok()).unwrap_or(chemin);
            Resultat { ok: false, texte: e, archive: archive.display().to_string() }
        }
    }
}

/// Lance l'envoi dans un thread ; faux s'il y en a déjà un.
fn lancer(lua: Vec<(String, String)>) -> bool {
    {
        let mut e = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*e, Etat::EnCours) {
            return false;
        }
        *e = Etat::EnCours;
    }
    let depart = SystemTime::now();
    log(&format!("rapport : envoi lancé ({})", lua.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ")));
    std::thread::spawn(move || {
        let r = executer(lua, depart);
        *ETAT.lock().unwrap_or_else(|e| e.into_inner()) = Etat::Fini(r);
    });
    true
}

// ---------------------------------------------------------------------------------------------
// Natives (une chaîne chacune) et cales.

/// `Civ6Proxy_MacRapportEnvoyer(lignes)` → `1`, ou `0\n<raison>`.
unsafe extern "C-unwind" fn mac_envoyer(l: *mut c_void) -> c_int {
    if lancer(lire_meta(&argument_n(l, 1))) {
        rendre(l, "1")
    } else {
        rendre(l, "0\nun envoi est déjà en cours")
    }
}

/// `Civ6Proxy_MacRapportEtat()` → `""` tant que rien n'est fini ; puis, une seule fois,
/// `ok\n<numéro>\n<zip>` ou `echec\n<raison>\n<zip>`.
unsafe extern "C-unwind" fn mac_etat(l: *mut c_void) -> c_int {
    let fini = {
        let mut e = ETAT.lock().unwrap_or_else(|e| e.into_inner());
        match std::mem::replace(&mut *e, Etat::Libre) {
            Etat::Fini(r) => Some(r),
            autre => {
                *e = autre;
                None
            }
        }
    };
    match fini {
        None => rendre(l, ""),
        Some(r) => rendre(l, &format!("{}\n{}\n{}", if r.ok { "ok" } else { "echec" }, r.texte.replace('\n', " "), r.archive)),
    }
}

const NATIVES_MENU: [(LuaCFn, &str); 3] = [
    (mac_envoyer, "Civ6Proxy_MacRapportEnvoyer\0"),
    (mac_etat, "Civ6Proxy_MacRapportEtat\0"),
    (super::salon::journal, "Civ6Proxy_Journal\0"),
];
const NATIVES_SUIVI: [(LuaCFn, &str); 1] = [(mac_etat, "Civ6Proxy_MacRapportEtat\0")];

/// Rend les fonctions qu'attendent rapport.lua et rapport_suivi.lua.
pub(crate) const CALE: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_rapport.rs).
if Civ6Proxy_MacRapportEtat ~= nil then
	Civ6Proxy_RapportEtat = function()
		local s = tostring(Civ6Proxy_MacRapportEtat() or "");
		if s == "" then return ""; end
		local statut, texte, archive = string.match(s, "^([^\n]*)\n([^\n]*)\n(.*)$");
		return statut or "echec", texte or s, archive or "";
	end
end
if Civ6Proxy_MacRapportEnvoyer ~= nil then
	Civ6Proxy_RapportEnvoyer = function(lignes)
		local s = tostring(Civ6Proxy_MacRapportEnvoyer(tostring(lignes or "")) or "");
		if s == "1" then return 1; end
		return nil, string.match(s, "^0\n(.*)$") or s;
	end
end
"#;

/// InGameTopOptionsMenu.lua avec le bouton du rapport, si les natives sont posées.
pub unsafe fn menu_lua(l: *mut c_void, src: &[u8]) -> Vec<u8> {
    if !publier(l, &NATIVES_MENU) {
        log("rapport : natives non posées, pas de bouton");
        return src.to_vec();
    }
    // Le texte de Windows, la cale glissée devant le bloc.
    let mut out = patch_menu_lua(src);
    out.splice(src.len()..src.len(), CALE.bytes());
    out
}

/// InGame.lua (déjà suivi du bloc du salon) avec le bloc du suivi des rapports, si sa native est posée.
pub unsafe fn suivi_lua(l: *mut c_void, mut texte: Vec<u8>) -> Vec<u8> {
    if !publier(l, &NATIVES_SUIVI) {
        log("rapport : native du suivi non posée");
        return texte;
    }
    texte.extend_from_slice(b"\r\n");
    texte.extend_from_slice(CALE.as_bytes());
    texte.extend_from_slice(SUIVI_BLOCK.as_bytes());
    texte
}

// ---------------------------------------------------------------------------------------------
// Menu principal : la version.

pub(crate) const SCRIPT_MENU: &str = "mainmenu.lua";
const MENU_BLOCK: &str = concat!(include_str!("../../textes/bgd_textes.lua"), include_str!("../../textes/bgd_texte.lua"), include_str!("maj.lua"));
/// Ligne du bloc qui porte la version (maj.rs, `VERSION_LINE`).
const VERSION_LINE: &str = "local BGD_VERSION = nil;";

/// MainMenu.lua suivi de l'indicateur de version : la release, ou la version du salon pour une
/// compilation locale (comme maj.rs).
pub fn main_menu_lua(src: &[u8]) -> Vec<u8> {
    let version = super::version::RELEASE.unwrap_or(super::version::VERSION);
    let bloc = MENU_BLOCK.replacen(VERSION_LINE, &format!("local BGD_VERSION = \"{version}\";"), 1);
    let mut out = src.to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(bloc.as_bytes());
    out
}

/// Appelée par l'accroche sur MainMenu.lua : le journal du bloc, puis le texte.
pub unsafe fn menu_principal(l: *mut c_void, src: &[u8]) -> Vec<u8> {
    if !publier(l, &[(super::salon::journal, "Civ6Proxy_Journal\0")]) {
        log("menu principal : journal du bloc non posé");
    }
    main_menu_lua(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_au_menu() {
        let t = String::from_utf8(main_menu_lua(b"Initialize();")).unwrap();
        assert!(t.starts_with("Initialize();"));
        let v = super::super::version::RELEASE.unwrap_or(super::super::version::VERSION);
        assert!(t.contains(&format!("local BGD_VERSION = \"{v}\";")), "version gravée");
        assert!(!t.contains(VERSION_LINE));
    }

    #[test]
    fn steam_id() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"a\"\n\t\t\"MostRecent\"\t\t\"0\"\n\t}\n\t\"76561198000000002\"\n\t{\n\t\t\"AccountName\"\t\t\"b\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n}\n";
        assert_eq!(steam_id_vdf(vdf, Some("a")).as_deref(), Some("76561198000000002"), "MostRecent d'abord");
        // Steam récent : ni MostRecent, le compte de connexion automatique.
        let recent = vdf.replace("\"MostRecent\"\t\t\"1\"", "\"RememberPassword\"\t\t\"1\"").replace("\"MostRecent\"\t\t\"0\"", "");
        assert_eq!(steam_id_vdf(&recent, Some("A")).as_deref(), Some("76561198000000001"));
        assert_eq!(steam_id_vdf(&recent, None), None, "deux comptes, aucun désigné");
        let seul = "\"users\"\n{\n\t\"76561198000000003\"\n\t{\n\t\t\"AccountName\"\t\t\"c\"\n\t}\n}\n";
        assert_eq!(steam_id_vdf(seul, None).as_deref(), Some("76561198000000003"));
        assert_eq!(steam_id_vdf("\"users\"\n{\n}\n", None), None);
        assert_eq!(auto_login("\t\t\t\t\t\"AutoLoginUser\"\t\t\"theflogat\"\n").as_deref(), Some("theflogat"));
    }

    #[test]
    fn sortie_curl() {
        assert_eq!(lire_sortie_curl("{\"id\":\"BGE-1A2B3C\"}\n200"), Some((200, "{\"id\":\"BGE-1A2B3C\"}")));
        assert_eq!(lire_sortie_curl("\n429\n"), Some((429, "")));
        assert_eq!(lire_sortie_curl("pas de code"), None);
    }

    /// Chaque native qu'attendent les blocs est posée, ou rendue par la cale.
    #[test]
    fn natives_des_blocs() {
        let posees: Vec<&str> = NATIVES_MENU.iter().map(|(_, n)| n.trim_end_matches('\0')).collect();
        for bloc in [LUA_BLOCK, SUIVI_BLOCK] {
            for (i, _) in bloc.match_indices("Civ6Proxy_") {
                let nom: String = bloc[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
                let par_cale = CALE.contains(&format!("{nom} = function"));
                // Pas de version non prise en charge sous macOS : le bloc teste sa présence.
                assert!(posees.contains(&nom.as_str()) || par_cale || nom == "Civ6Proxy_VersionNonPriseEnCharge", "{nom}");
            }
        }
    }

    /// Les menus du jeu installé acceptent le bouton et le minuteur.
    #[test]
    fn menus_du_jeu() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let assets = Path::new(&home).join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/Assets");
        let mut vus = 0;
        for menu in ["Base/Assets/UI/Menus", "DLC/Expansion1/UI/Replacements", "DLC/Expansion2/UI/Replacements"] {
            let Ok(src) = std::fs::read(assets.join(menu).join("InGameTopOptionsMenu.xml")) else { continue };
            let out = String::from_utf8(patch_menu_xml(&src).unwrap_or_else(|e| panic!("{menu} : {e}"))).unwrap();
            assert!(out.contains("BGD_RapportButton") && out.contains("BGD_RapportFond"), "{menu}");
            vus += 1;
        }
        for partie in ["Base/Assets/UI", "DLC/Expansion1/UI", "DLC/Expansion2/UI/Replacements"] {
            let Ok(src) = std::fs::read(assets.join(partie).join("InGame.xml")) else { continue };
            assert!(String::from_utf8(patch_in_game_xml(&src).unwrap()).unwrap().contains("BGD_RapportMinuteur"), "{partie}");
            vus += 1;
        }
        eprintln!("{vus} menu(s) vérifié(s)");
    }
}
