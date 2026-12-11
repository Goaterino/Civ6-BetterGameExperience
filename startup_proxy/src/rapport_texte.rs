//! Rapport de bug : la partie commune à Windows (rapport.rs) et macOS (macos_rapport.rs). Textes et
//! patchs de l'interface, `meta.json`, coupe et anonymisation des journaux, zip, attente de la
//! sauvegarde du rapport : rien qui dépende du système. Voir l'en-tête de rapport.rs.

use super::log;
use super::xml_texte::{element, fin_du_contexte};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) const LUA_BLOCK: &str = concat!(
    include_str!("../../textes/bgd_textes.lua"),
    include_str!("../../textes/bgd_texte.lua"),
    include_str!("rapport_fin.lua"),
    include_str!("rapport.lua")
);
pub(crate) const SCRIPT: &str = "ingametopoptionsmenu.lua";
pub(crate) const XML: &str = "InGameTopOptionsMenu.xml";
/// Le suivi, dans le contexte toujours affiché de la partie (le script est celui de `salon::SCRIPT_PARTIE`).
pub(crate) const SUIVI_BLOCK: &str = concat!(
    include_str!("../../textes/bgd_textes.lua"),
    include_str!("../../textes/bgd_texte.lua"),
    include_str!("rapport_fin.lua"),
    include_str!("rapport_suivi.lua")
);
pub(crate) const XML_PARTIE: &str = "InGame.xml";
/// Minuteur du suivi : une animation d'une demi-seconde environ (vitesse 2), relancée à sa fin.
pub(crate) const MINUTEUR: &str = r#"  <!-- BetterGameExperience : minuteur du suivi d'un rapport de bug (startup_proxy/src/rapport.rs) -->
  <SlideAnim ID="BGD_RapportMinuteur" Size="1,1" Begin="0,0" End="0,0" Function="Root" Speed="2" Cycle="Once" Stopped="1"/>"#;

/// URL du relais, gravée à la compilation (`BGE_RAPPORT_URL`, voir `rapport_worker/README.md`) ;
/// `rapport_url=` dans `rollover_proxy.cfg` la remplace, pour essayer un autre relais.
pub(crate) const RELAIS: Option<&str> = option_env!("BGE_RAPPORT_URL");

/// Bouton recopié, et ID de la copie.
pub(crate) const ANCRE: &str = r#"ID="OptionsButton""#;
pub(crate) const ID_BOUTON: &str = "BGD_RapportButton";

/// Formulaire ajouté à la fin du contexte, caché jusqu'au clic sur le bouton.
pub(crate) const FORMULAIRE: &str = include_str!("rapport_formulaire.xml");

/// Clé que le relais exige de chaque rapport (en-tête `X-BGE-Cle`, `CLE_CLIENT` du Worker) : elle
/// écarte les envois qui ne viennent pas de cette DLL sans l'avoir lue. Ce n'est pas un secret :
/// elle se lit dans la DLL ; la limite par IP et la taille maximale du relais restent la protection.
pub(crate) const CLE_CLIENT: &str = "16ea4c738b288eb2852868d2670e169e";

/// Nom de la sauvegarde demandée par le bloc Lua (`Network.SaveGame`).
pub(crate) const SAUVEGARDE: &str = "BGE_rapport";
/// Text files cut beyond this size (their start and their end are kept), binary files left out
/// beyond the next one.
pub(crate) const MAX_TEXTE: usize = 20 << 20;
pub(crate) const MAX_BINAIRE: u64 = 16 << 20;
/// Taille au-delà de laquelle on retire des autosaves (le relais refuse au-delà de 50 Mo).
pub(crate) const MAX_ZIP: usize = 40 << 20;
pub(crate) const AUTOSAVES: usize = 3;
/// Rapports gardés dans `%LOCALAPPDATA%\BetterGameExperience\rapports`.
pub(crate) const GARDES: usize = 5;

// ---------------------------------------------------------------------------------------------
// État partagé avec le bloc Lua.

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Resultat {
    pub ok: bool,
    /// Numéro du rapport, ou raison de l'échec.
    pub texte: String,
    /// Le zip gardé sur la machine.
    pub archive: String,
}

pub(crate) enum Etat {
    Libre,
    EnCours,
    Fini(Resultat),
}

pub(crate) static ETAT: Mutex<Etat> = Mutex::new(Etat::Libre);

// ---------------------------------------------------------------------------------------------
// Textes, sans état : testés hors du jeu.

/// `InGameTopOptionsMenu.xml` avec la copie du bouton Options juste après lui, puis l'instance du
/// popup si le menu ne l'a pas.
pub(crate) fn patch_menu_xml(src: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(src).map_err(|_| "texte non UTF-8".to_string())?;
    if text.contains(&format!("ID=\"{ID_BOUTON}\"")) {
        return Err("bouton déjà présent".into());
    }
    let (debut, fin) = element(text, ANCRE).ok_or_else(|| format!("bouton OptionsButton introuvable (boutons : {})", ids(text)))?;
    let copie = copier_bouton(&text[debut..fin]);
    // Même retrait que le bouton recopié.
    let ligne = text[..debut].rfind('\n').map_or(0, |i| i + 1);
    let retrait: String = text[ligne..debut].chars().take_while(|c| c.is_whitespace()).collect();
    let mut out = String::with_capacity(text.len() + copie.len() + 64);
    out.push_str(&text[..fin]);
    out.push_str("\r\n");
    out.push_str(&retrait);
    out.push_str("<!-- BetterGameExperience : signalement d'un bug (startup_proxy/src/rapport.rs) -->\r\n");
    out.push_str(&retrait);
    out.push_str(&copie);
    out.push_str(&text[fin..]);
    ajouter_formulaire(&mut out)?;
    ajouter_popup(&mut out)?;
    Ok(out.into_bytes())
}

/// Le formulaire à la fin du contexte : par-dessus les boutons du menu.
pub(crate) fn ajouter_formulaire(text: &mut String) -> Result<(), String> {
    let fin = fin_du_contexte(text)?;
    text.insert_str(fin, &format!("{}\r\n", FORMULAIRE.trim_end()));
    Ok(())
}

/// `InGame.xml` avec le minuteur du suivi à la fin du contexte.
pub(crate) fn patch_in_game_xml(src: &[u8]) -> Result<Vec<u8>, String> {
    let mut text = std::str::from_utf8(src).map_err(|_| "texte non UTF-8".to_string())?.to_string();
    if text.contains("ID=\"BGD_RapportMinuteur\"") {
        return Err("minuteur déjà présent".into());
    }
    let fin = fin_du_contexte(&text)?;
    text.insert_str(fin, &format!("{MINUTEUR}\r\n"));
    Ok(text.into_bytes())
}

/// L'instance `PopupDialog` à la fin du contexte (et son modèle), si le menu ne l'a pas : le bloc
/// Lua crée son popup sur ces contrôles, comme `maj` pour le menu principal de MPH.
pub(crate) fn ajouter_popup(text: &mut String) -> Result<(), String> {
    if text.contains(r#"<MakeInstance Name="PopupDialog""#) {
        return Ok(());
    }
    let fin = fin_du_contexte(text)?;
    let mut ajout = String::new();
    if !text.contains(r#"<Include File="PopupDialog""#) {
        ajout.push_str("  <Include File=\"PopupDialog\" />\r\n");
    }
    ajout.push_str("  <MakeInstance Name=\"PopupDialog\" />\r\n");
    text.insert_str(fin, &ajout);
    Ok(())
}

/// Le bouton Options recopié : ID changé, sans texte ni infobulle (le bloc Lua pose les siens), et
/// les ID de ses enfants préfixés, pour qu'aucun ne double un contrôle du menu.
pub(crate) fn copier_bouton(element: &str) -> String {
    let mut out = element.replacen(ANCRE, &format!("ID=\"{ID_BOUTON}\""), 1);
    for attr in ["String", "ToolTip"] {
        let motif = format!(" {attr}=\"");
        if let Some(a) = out.find(&motif) {
            if let Some(f) = out[a + motif.len()..].find('"') {
                out.replace_range(a..a + motif.len() + f + 1, "");
            }
        }
    }
    // Enfants : `ID="X"` après le premier devient `ID="BGD_Rapport_X"`.
    let tete = out.find(&format!("ID=\"{ID_BOUTON}\"")).map_or(0, |p| p + ID_BOUTON.len() + 5);
    let (a, b) = out.split_at(tete);
    format!("{a}{}", b.replace("ID=\"", "ID=\"BGD_Rapport_"))
}

/// Les ID des boutons du fichier, pour le journal quand l'ancre manque (autre version du menu).
pub(crate) fn ids(text: &str) -> String {
    let v: Vec<&str> = text.split("ID=\"").skip(1).filter_map(|s| s.split('"').next()).filter(|s| s.ends_with("Button")).collect();
    if v.is_empty() {
        "aucun".into()
    } else {
        v.join(", ")
    }
}

/// `InGameTopOptionsMenu.lua` suivi du bloc du rapport.
pub(crate) fn patch_menu_lua(src: &[u8]) -> Vec<u8> {
    let mut out = src.to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(LUA_BLOCK.as_bytes());
    out
}

/// Les lignes `clé=valeur` du bloc Lua, dans l'ordre ; les lignes sans `=` sont ignorées.
pub(crate) fn lire_meta(lignes: &str) -> Vec<(String, String)> {
    lignes
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

pub(crate) fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `meta.json` : les champs du bloc Lua, puis ceux du proxy, puis la liste des fichiers.
pub(crate) fn meta_json(lua: &[(String, String)], proxy: &[(&str, String)], fichiers: &[(String, usize)]) -> String {
    let mut champs: Vec<String> = Vec::new();
    for (k, v) in lua {
        champs.push(format!("  {}: {}", json_str(k), json_str(v)));
    }
    for (k, v) in proxy {
        champs.push(format!("  {}: {}", json_str(k), json_str(v)));
    }
    let liste: Vec<String> = fichiers.iter().map(|(n, t)| format!("    {{\"nom\": {}, \"octets\": {t}}}", json_str(n))).collect();
    champs.push(format!("  \"fichiers\": [\n{}\n  ]", liste.join(",\n")));
    format!("{{\n{}\n}}\n", champs.join(",\n"))
}

/// A text file that is too long: its first tenth of `max` and its end, `max` bytes in all, both cut
/// at line starts, with a line saying how much was removed in between.
pub(crate) fn couper(data: Vec<u8>, max: usize) -> Vec<u8> {
    if data.len() <= max {
        return data;
    }
    let tete = data[..max / 10].iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let mut debut = data.len() - (max - tete);
    if let Some(nl) = data[debut..].iter().position(|&b| b == b'\n') {
        debut += nl + 1;
    }
    let mut out = data[..tete].to_vec();
    out.extend_from_slice(format!("[BGE: {} bytes removed]\r\n", debut - tete).as_bytes());
    out.extend_from_slice(&data[debut..]);
    out
}

/// Logs never put in a report: they hold the player's account tokens.
pub(crate) const TOKEN_LOGS: [&str; 2] = ["FiraxisLive.log", "EOS.log"];

pub(crate) fn holds_tokens(file_name: &str) -> bool {
    TOKEN_LOGS.iter().any(|t| t.eq_ignore_ascii_case(file_name))
}

/// Path separators as they appear in the logs: `\`, `/`, and `\\`, the escaped form of a path
/// written as JSON or with Rust's `{:?}` (`"Z:\\home\\<nom>"`), which the single `\` does not match.
pub(crate) const SEPARATEURS: [&str; 3] = ["\\", "/", "\\\\"];

/// Le nom d'utilisateur retiré des chemins : `\Users\<nom>`, `/Users/<nom>` et `\\Users\\<nom>`,
/// casse ignorée.
pub(crate) fn anonymiser(data: &[u8], utilisateur: &str) -> Vec<u8> {
    if utilisateur.is_empty() {
        return data.to_vec();
    }
    let mut out = data.to_vec();
    for sep in SEPARATEURS {
        let motif = format!("{sep}users{sep}{utilisateur}").into_bytes();
        let remplace = format!("{sep}Users{sep}<utilisateur>").into_bytes();
        out = remplacer_nom(&out, &motif, &remplace);
    }
    out
}

/// Under Wine: the Linux user name removed from paths. `home` is the Unix home (`/home/<name>`, or
/// another parent such as `/var/home/<name>`), whose last component is the name. It is removed
/// under the home's parent and under the automount folders, where Steam libraries on another drive
/// usually are: `/run/media/<name>` (udisks: Fedora, Arch…) and `/media/<name>` (Ubuntu, Debian).
/// Each is found in its Unix form and in its `Z:` drive form (`Z:\home\<name>`, also escaped:
/// `Z:\\home\\<name>`), case ignored.
/// Under Proton, the Windows user is always `steamuser`.
pub(crate) fn anonymiser_unix(data: &[u8], home: &str) -> Vec<u8> {
    let Some((parent, nom)) = home.trim_end_matches('/').rsplit_once('/') else { return data.to_vec() };
    if nom.is_empty() {
        return data.to_vec();
    }
    let mut out = data.to_vec();
    for parent in [parent, "/run/media", "/media"] {
        for sep in SEPARATEURS {
            let parent = parent.replace('/', sep);
            let motif = format!("{parent}{sep}{nom}").into_bytes();
            let remplace = format!("{parent}{sep}<utilisateur>").into_bytes();
            out = remplacer_nom(&out, &motif, &remplace);
        }
    }
    out
}

/// Each `motif` (case ignored) replaced by `remplace`, only where the name ends right after it.
pub(crate) fn remplacer_nom(data: &[u8], motif: &[u8], remplace: &[u8]) -> Vec<u8> {
    let mut res = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let suit = i + motif.len() <= data.len() && data[i..i + motif.len()].eq_ignore_ascii_case(motif);
        // Le nom doit finir là : `\Users\Jean` ne doit pas prendre `\Users\Jeanne`.
        let fin_nom = data.get(i + motif.len()).is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b >= 0x80));
        if suit && fin_nom {
            res.extend_from_slice(remplace);
            i += motif.len();
        } else {
            res.push(data[i]);
            i += 1;
        }
    }
    res
}

/// Numéro de rapport rendu par le relais : `{"id":"BGE-7F3A", …}`.
pub(crate) fn lire_id(reponse: &str) -> Option<String> {
    let at = reponse.find("\"id\"")? + 4;
    let reste = reponse[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let id = &reste[..reste.find('"')?];
    (!id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| id.to_string())
}

/// `rapport_url=` du fichier de réglages, dernière occurrence.
pub(crate) fn url_du_fichier(cfg: &str) -> Option<String> {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("rapport_url=")).last().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

// ---------------------------------------------------------------------------------------------
// Zip (méthode deflate, sans zip64 : quelques dizaines de Mo au plus).

pub(crate) fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, &b| t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8))
}

/// Date et heure MS-DOS (UTC) d'un instant Unix.
pub(crate) fn dos_time(secs: u64) -> (u16, u16) {
    let (jours, s) = (secs / 86400, secs % 86400);
    // Date civile depuis le nombre de jours (algorithme de H. Hinnant).
    let z = jours as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let jour = doy - (153 * mp + 2) / 5 + 1;
    let mois = if mp < 10 { mp + 3 } else { mp - 9 };
    let annee = yoe + era * 400 + (mois <= 2) as i64;
    let date = (((annee - 1980).clamp(0, 127) as u16) << 9) | ((mois as u16) << 5) | jour as u16;
    let heure = (((s / 3600) as u16) << 11) | ((((s / 60) % 60) as u16) << 5) | ((s % 60) / 2) as u16;
    (heure, date)
}

/// Une entrée du zip, déjà compressée : `construire_zip` ne la recompresse pas à chaque essai.
pub(crate) struct Entree {
    pub(crate) nom: String,
    pub(crate) methode: u16,
    pub(crate) crc: u32,
    /// Taille avant compression.
    pub(crate) taille: usize,
    pub(crate) corps: Vec<u8>,
}

pub(crate) fn comprimer(nom: &str, data: &[u8]) -> Entree {
    let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
    let (methode, corps) = if packed.len() < data.len() { (8, packed) } else { (0, data.to_vec()) };
    Entree { nom: nom.to_string(), methode, crc: crc32(data), taille: data.len(), corps }
}

/// Test helper: compresses and assembles in one call.
#[cfg(test)]
#[allow(dead_code)] // tests Windows
pub(crate) fn zip(entrees: &[(String, Vec<u8>)], secs: u64) -> Vec<u8> {
    let e: Vec<Entree> = entrees.iter().map(|(nom, data)| comprimer(nom, data)).collect();
    assembler(&e.iter().collect::<Vec<_>>(), secs)
}

pub(crate) fn assembler(entrees: &[&Entree], secs: u64) -> Vec<u8> {
    let (heure, date) = dos_time(secs);
    let mut out = Vec::with_capacity(entrees.iter().map(|e| e.corps.len() + 2 * e.nom.len() + 76).sum::<usize>() + 22);
    let mut central = Vec::new();
    for e in entrees {
        let (methode, corps, crc) = (e.methode, &e.corps[..], e.crc);
        let offset = out.len() as u32;
        let nom = e.nom.as_bytes();
        let tete = |sig: u32, central: bool| {
            let mut h = Vec::with_capacity(46 + nom.len());
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // créé par : 2.0, MS-DOS
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // version requise
            h.extend_from_slice(&0x0800u16.to_le_bytes()); // noms en UTF-8
            h.extend_from_slice(&methode.to_le_bytes());
            h.extend_from_slice(&heure.to_le_bytes());
            h.extend_from_slice(&date.to_le_bytes());
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(corps.len() as u32).to_le_bytes());
            h.extend_from_slice(&(e.taille as u32).to_le_bytes());
            h.extend_from_slice(&(nom.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // extra
            if central {
                h.extend_from_slice(&0u16.to_le_bytes()); // commentaire
                h.extend_from_slice(&0u16.to_le_bytes()); // disque
                h.extend_from_slice(&0u16.to_le_bytes()); // attributs internes
                h.extend_from_slice(&0u32.to_le_bytes()); // attributs externes
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(nom);
            h
        };
        let locale = tete(0x0403_4b50, false);
        let c = tete(0x0201_4b50, true);
        out.extend_from_slice(&locale);
        out.extend_from_slice(corps);
        central.extend_from_slice(&c);
    }
    let debut_central = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disques
    out.extend_from_slice(&(entrees.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entrees.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&debut_central.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}


// ---------------------------------------------------------------------------------------------
// Collecte et envoi.

pub(crate) fn modifie(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

/// Les `.Civ6Save` d'un dossier, du plus récent au plus ancien.
pub(crate) fn saves_de(dir: &Path) -> Vec<(SystemTime, PathBuf)> {
    let mut v: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("civ6save")))
        .filter_map(|p| Some((modifie(&p)?, p)))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

/// La sauvegarde du rapport, écrite après `depart` : le jeu l'écrit sans attendre, on attend qu'elle
/// existe puis que sa taille ne bouge plus (20 s au plus).
pub(crate) fn attendre_sauvegarde(saves: &Path, depart: SystemTime) -> Option<PathBuf> {
    let seuil = depart - Duration::from_secs(2);
    let mut taille = None;
    for _ in 0..40 {
        let trouvee = ["Multi", "Single", "Hotseat"]
            .iter()
            .flat_map(|m| saves_de(&saves.join(m)))
            .filter(|(t, p)| *t >= seuil && p.file_stem().is_some_and(|s| s.to_string_lossy().starts_with(SAUVEGARDE)))
            .max_by_key(|(t, _)| *t)
            .map(|(_, p)| p);
        if let Some(p) = trouvee {
            let t = std::fs::metadata(&p).map(|m| m.len()).ok();
            if t.is_some() && t == taille {
                return Some(p);
            }
            taille = t;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    None
}

pub(crate) fn est_texte(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["log", "txt", "csv", "cfg", "json", "ini", "xml"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Un fichier pour le zip : texte coupé et anonymisé, binaire laissé de côté s'il est trop gros.
pub(crate) fn lire_fichier(p: &Path, utilisateur: &str, home: Option<&str>) -> Option<Vec<u8>> {
    if est_texte(p) {
        let data = std::fs::read(p).ok()?;
        let texte = anonymiser(&couper(data, MAX_TEXTE), utilisateur);
        Some(match home {
            Some(home) => anonymiser_unix(&texte, home),
            None => texte,
        })
    } else {
        if std::fs::metadata(p).ok()?.len() > MAX_BINAIRE {
            log(&format!("rapport : {} laissé de côté (trop gros)", p.display()));
            return None;
        }
        std::fs::read(p).ok()
    }
}

pub(crate) fn nom_fichier(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub(crate) struct Collecte {
    pub(crate) base: Vec<(String, Vec<u8>)>,
    /// La sauvegarde du rapport puis les autosaves, du plus récent au plus ancien.
    pub(crate) saves: Vec<(String, Vec<u8>)>,
}

/// Le zip du rapport : autosaves retirés, du plus ancien au plus récent, tant qu'il dépasse `MAX_ZIP`.
/// Chaque fichier est compressé une fois ; seul `meta.json`, qui liste les fichiers gardés, est
/// refait à chaque essai.
pub(crate) fn construire_zip(lua: &[(String, String)], infos: &[(&str, String)], collecte: Collecte) -> Vec<u8> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let comprimees = |v: Vec<(String, Vec<u8>)>| v.iter().map(|(n, d)| comprimer(n, d)).collect::<Vec<Entree>>();
    let base = comprimees(collecte.base);
    let mut saves = comprimees(collecte.saves);
    loop {
        let liste: Vec<(String, usize)> = base.iter().chain(saves.iter()).map(|e| (e.nom.clone(), e.taille)).collect();
        let meta = comprimer("meta.json", meta_json(lua, infos, &liste).as_bytes());
        let entrees: Vec<&Entree> = std::iter::once(&meta).chain(base.iter()).chain(saves.iter()).collect();
        let z = assembler(&entrees, secs);
        if z.len() <= MAX_ZIP || saves.is_empty() {
            return z;
        }
        let e = saves.pop().unwrap();
        log(&format!("rapport : {} retiré, zip trop gros ({} octets)", e.nom, z.len()));
    }
}

/// Garde les `GARDES` rapports les plus récents du dossier.
pub(crate) fn elaguer(dir: &Path) {
    let mut v: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")))
        .filter_map(|p| Some((modifie(&p)?, p)))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, p) in v.into_iter().skip(GARDES) {
        let _ = std::fs::remove_file(p);
    }
}
