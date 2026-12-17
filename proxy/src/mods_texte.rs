//! Reprises des mods d'interface (mods_ui.rs) en texte seul, communes à Windows (mods_ui.rs) et
//! macOS (startup_proxy/src/macos_mods.rs). Les réglages, la lecture des fichiers du jeu et la
//! langue sont passés par chaque système ; les natives (`Civ6Proxy_Charger`,
//! `Civ6Proxy_FinRoute`) sont posées par chacun.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Les reprises actives (réglages `ui_charges`… de rollover_proxy.cfg, on par défaut).
#[derive(Clone, Copy, Debug)]
pub struct Reprises {
    pub charges: bool,
    pub routes: bool,
    pub notifications: bool,
    pub bandeau: bool,
    pub politiques: bool,
    pub rapports: bool,
    pub ressources_equipe: bool,
}

/// Le chemin finit-il par `/nom` ou `\nom` (ou est-il `nom`), sans tenir compte de la casse ?
pub fn is_file(path: &str, name: &str) -> bool {
    let (p, n) = (path.as_bytes(), name.as_bytes());
    if p.len() < n.len() || !p[p.len() - n.len()..].eq_ignore_ascii_case(n) {
        return false;
    }
    p.len() == n.len() || matches!(p[p.len() - n.len() - 1], b'/' | b'\\')
}

/// Prochain script compilé : celui du contexte TopPanel (lu juste après son XML).
static ENTREE_BANDEAU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// À chaque XML lu, avant `xml`.
pub fn xml_lu(r: &Reprises, name: &str) {
    if r.bandeau && is_file(name, "TopPanel.xml") {
        ENTREE_BANDEAU.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// À chaque script compilé : vrai pour le premier après TopPanel.xml.
pub fn prendre_entree_bandeau() -> bool {
    ENTREE_BANDEAU.swap(false, std::sync::atomic::Ordering::Relaxed)
}

/// Fichiers que `Civ6Proxy_Charger` sait compiler : nom, texte.
pub(crate) const EMBARQUES: [(&str, &[u8]); 12] = [
    ("BGD_Commun", include_bytes!("mods/commun.lua")),
    ("BGD_Textes", include_bytes!("mods/textes.lua")),
    ("RealModifierAnalysis", include_bytes!("mods/rapports/RealModifierAnalysis.lua")),
    ("BRSPage_Yields", include_bytes!("mods/rapports/BRSPage_Yields.lua")),
    ("BRSPage_Resources", include_bytes!("mods/rapports/BRSPage_Resources.lua")),
    ("BRSPage_Gossip", include_bytes!("mods/rapports/BRSPage_Gossip.lua")),
    ("BRSPage_CityStatus", include_bytes!("mods/rapports/BRSPage_CityStatus.lua")),
    ("BRSPage_Units", include_bytes!("mods/rapports/BRSPage_Units.lua")),
    ("BRSPage_Deals", include_bytes!("mods/rapports/BRSPage_Deals.lua")),
    ("BRSPage_Policy", include_bytes!("mods/rapports/BRSPage_Policy.lua")),
    ("BRSPage_Minor", include_bytes!("mods/rapports/BRSPage_Minor.lua")),
    ("BRSPage_Cities2", include_bytes!("mods/rapports/BRSPage_Cities2.lua")),
];

pub(crate) const DRAPEAUX: &str = concat!(include_str!("../../textes/bgd_textes.lua"), include_str!("../../textes/bgd_texte.lua"), include_str!("mods/drapeaux.lua"));
pub(crate) const ROUTES_CHOIX: &str = concat!(include_str!("../../textes/bgd_textes.lua"), include_str!("../../textes/bgd_texte.lua"), include_str!("mods/routes_choix.lua"));
pub(crate) const NOTIFS: &str = concat!(include_str!("../../textes/bgd_textes.lua"), include_str!("../../textes/bgd_texte.lua"), include_str!("mods/notifications.lua"));
pub(crate) const BANDEAU_LUA: &str = include_str!("mods/bandeau.lua");
pub(crate) const BANDEAU_XML: &str = include_str!("mods/bandeau.xml");
pub(crate) const POL_ENTETE: &str = include_str!("mods/politiques_entete.lua");
pub(crate) const POL_CARTE: &str = include_str!("mods/politiques_carte.lua");
pub(crate) const POL_XML: &str = include_str!("mods/politiques.xml");
pub(crate) const RAPPORTS_LUA: &[u8] = include_bytes!("mods/rapports/reportscreen.lua");
pub(crate) const RAPPORTS_XML: &str = include_str!("mods/rapports/reportscreen.xml");
pub(crate) const LISTE: &str = include_str!("mods/rapports/liste.lua");
pub(crate) const TEXTES: &str = include_str!("mods/textes.tsv");
pub(crate) const RESSOURCES_EQUIPE_LUA: &str = include_str!("mods/ressources_equipe.lua");

/// Better Spectator Mod : son script du bandeau, que TopPanel Extension Pro évinçait.
pub(crate) const BSM_ID: &str = "c6e5ad32-0600-4a98-a7cd-5854a1abcaaf";

pub(crate) fn has(src: &[u8], pat: &str) -> bool {
    src.windows(pat.len()).any(|w| w == pat.as_bytes())
}

pub(crate) fn find(src: &[u8], pat: &str) -> Vec<usize> {
    let p = pat.as_bytes();
    (0..src.len().saturating_sub(p.len() - 1)).filter(|&i| &src[i..i + p.len()] == p).collect()
}

// ---------------------------------------------------------------------------------------------
// Étape 1 : texte entier remplacé.

/// Le script entier à compiler à la place de celui de l'exe, et ce qu'on a fait (journal).
pub fn remplacer(r: &Reprises, chunk: &str, src: &[u8], jeu: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Option<Result<(Vec<u8>, String), String>> {
    let vide = |quoi: &str| Some(Ok((format!("-- BetterGameDLLs : {quoi}, neutralisé par le proxy.\r\n").into_bytes(), format!("{quoi} neutralisé"))));
    if is_file(chunk, "TeamPings.lua") && has(src, "TeamPingMarker")
        || is_file(chunk, "TeamPingVolume.lua") && has(src, "TeamPings_Volume")
    {
        return vide("Team Pings standalone");
    }
    if is_file(chunk, "TeamPingChat.lua") && has(src, "TeamPingChatEvents") {
        return Some(Ok((b"include(TeamPingChatSource or 'ChatPanel')".to_vec(), "chat pris en charge par BGE".into())));
    }
    if is_file(chunk, "TeamPingTracker.lua") && has(src, "TeamPingChatEvents") {
        let clean = String::from_utf8_lossy(src).replace("include(\"TeamPingChatEvents\")", "");
        return Some(Ok((clean.into_bytes(), "suivi du monde pris en charge par BGE".into())));
    }
    if r.rapports {
        if is_file(chunk, "ReportScreen.lua") {
            let quoi = if has(src, "Better Report Screen") && !has(src, "BetterGameDLLs") {
                "Better Report Screen du proxy (fichier du mod neutralisé)"
            } else {
                "Better Report Screen du proxy"
            };
            return Some(Ok((RAPPORTS_LUA.to_vec(), quoi.into())));
        }
        // Comme le ReplaceUIScript de BRS : les surcharges de XP1 et XP2 ne passent plus par-dessus.
        // Les include restent, pour les scripts (BSM) qui incluent la chaîne.
        if is_file(chunk, "ReportScreen_Expansion2.lua") {
            return Some(Ok((b"include(\"ReportScreen_Expansion1\");\r\n".to_vec(), "réduit à son include (Better Report Screen)".into())));
        }
        if is_file(chunk, "ReportScreen_Expansion1.lua") {
            return Some(Ok((b"include(\"ReportScreen\");\r\n".to_vec(), "réduit à son include (Better Report Screen)".into())));
        }
        if is_file(chunk, "ReportsListLoader.lua") && has(src, "ReportsList Loader") {
            return Some(Ok((b"include(\"ReportsList\");\r\n".to_vec(), "ReportsList Loader neutralisé, liste du proxy".into())));
        }
        if is_file(chunk, "RealModifierAnalysis.lua") && !has(src, "BetterGameDLLs") {
            return vide("Real Modifier Analysis du mod");
        }
    }
    if r.politiques && is_file(chunk, "GovernmentScreen.lua") && has(src, "-- ARISTOS") {
        return Some(jeu("Base/Assets/UI/Screens/GovernmentScreen.lua").map(|t| (t, "fichier d'Extended Policy Cards remplacé par celui du jeu".into())));
    }
    if r.bandeau {
        if is_file(chunk, "TopPanelExtension.lua") && has(src, "TPE_BASE_RefreshYields") {
            // Le script de BSM n'est pas importé (seulement donné par ReplaceUIScript, que TPE évince) :
            // include ne le trouve pas. On essaie donc chaque fichier jusqu'à ce que la chaîne soit
            // chargée (Initialize défini), comme TPE.
            let t = format!(
                "-- BetterGameDLLs : TopPanel Extension Pro neutralisé, script du contexte rendu.\r\n\
                 for _, f in ipairs({{ \"TopPanel_Spectator\", \"TopPanel_Expansion2\", \"TopPanel_Expansion1\", \"TopPanel\" }}) do\r\n\
                 \tif f ~= \"TopPanel_Spectator\" or Modding.IsModActive(\"{BSM_ID}\") then\r\n\
                 \t\tinclude(f);\r\n\
                 \t\tif Initialize then break; end\r\n\
                 \tend\r\n\
                 end\r\n"
            );
            return Some(Ok((t.into_bytes(), "TopPanel Extension Pro neutralisé".into())));
        }
        if is_file(chunk, "TopPanel_TT.lua") && has(src, "TopPanelToolTip_") {
            return vide("infobulles de TopPanel Extension Pro");
        }
    }
    if r.notifications && is_file(chunk, "NotificationPanel_QuickClear.lua") && has(src, "NPQC_") {
        return vide("NotificationClear");
    }
    if r.charges && is_file(chunk, "UnitFlagManager_BuilderCharges.lua") && has(src, "OnUnitChargesChanged") {
        // Le choix du fichier de base du mod, sans ses surcharges : notre bloc fait le reste.
        let t = "-- BetterGameDLLs : Better Builder Charges Tracking neutralisé.\r\n\
                 for _, file in ipairs({ \"UnitFlagManager_BarbarianClansMode.lua\", \"UnitFlagManager.lua\" }) do\r\n\
                 \tinclude(file);\r\n\
                 \tif Initialize then break; end\r\n\
                 end\r\n";
        return Some(Ok((t.as_bytes().to_vec(), "Better Builder Charges Tracking neutralisé".into())));
    }
    // Le ReplaceUIScript du mod : le contexte reprend la chaîne du jeu (ou le fichier de BSM, importé
    // sous le même nom), à laquelle notre bloc est ajouté.
    if r.ressources_equipe && is_file(chunk, "WorldViewIconsManager_STR.lua") && has(src, "m_TeamVisibleResources") {
        let t = "-- BetterGameDLLs : Team Resource Visibility Sharing neutralisé.\r\ninclude(\"WorldViewIconsManager\");\r\n";
        return Some(Ok((t.as_bytes().to_vec(), "Team Resource Visibility Sharing neutralisé".into())));
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Étape 3 : blocs ajoutés.

/// Le bloc de drapeaux, précédé de ses deux réglages.
pub fn patch_drapeaux(src: &[u8], charges: bool, routes: bool) -> Vec<u8> {
    let mut out = src.to_vec();
    out.extend_from_slice(format!("\r\nlocal BGD_Charges, BGD_Routes = {charges}, {routes};\r\n").as_bytes());
    out.extend_from_slice(DRAPEAUX.as_bytes());
    out
}

/// Le bloc des notifications, juste après le joker des fichiers NotificationPanel_.
pub fn patch_notifications(src: &[u8]) -> Result<Vec<u8>, String> {
    const JOKER: &str = "include(\"NotificationPanel_\", true);";
    let at = match find(src, JOKER).as_slice() {
        [at] => at + JOKER.len(),
        v => return Err(format!("{} include(\"NotificationPanel_\", true) au lieu de 1", v.len())),
    };
    let mut out = src[..at].to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(NOTIFS.as_bytes());
    out.extend_from_slice(&src[at..]);
    Ok(out)
}

/// L'effet de la carte : le bloc du proxy à la place de la dernière ligne de RealizePolicyCard.
pub fn patch_politiques(src: &[u8]) -> Result<Vec<u8>, String> {
    const ANCRE: &str = "cardInstance.Draggable:SetToolTipString(cardName .. \"[NEWLINE][NEWLINE]\" .. policy.Description);";
    let at = match find(src, ANCRE).as_slice() {
        [at] => *at,
        v => return Err(format!("{} infobulles de carte au lieu de 1", v.len())),
    };
    // L'en-tête après une éventuelle marque d'ordre d'octets, qui doit rester en tête du fichier.
    let bom = if src.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
    let mut out = src[..bom].to_vec();
    out.extend_from_slice(POL_ENTETE.as_bytes());
    out.extend_from_slice(&src[bom..at]);
    out.extend_from_slice(POL_CARTE.trim_start().as_bytes());
    out.extend_from_slice(&src[at + ANCRE.len()..]);
    Ok(out)
}

pub(crate) fn ajoute(src: &[u8], bloc: &str) -> Vec<u8> {
    let mut out = src.to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(bloc.as_bytes());
    out
}

/// Le script avec nos blocs, et ce qu'on a fait. `entree_bandeau` : c'est le script du contexte
/// TopPanel, le premier compilé après TopPanel.xml (voir `xml_lu`).
pub fn ajouter(r: &Reprises, chunk: &str, src: &[u8], entree_bandeau: bool) -> Option<Result<(Vec<u8>, String), String>> {
    if (r.charges || r.routes) && is_file(chunk, "UnitFlagManager.lua") {
        return Some(Ok((patch_drapeaux(src, r.charges, r.routes), "charges et routes sur les drapeaux".into())));
    }
    if r.routes && is_file(chunk, "TradeRouteChooser.lua") {
        if has(src, "proxy/src/mods/routes_choix.lua") {
            return Some(Err("déjà modifié".into()));
        }
        return Some(Ok((ajoute(src, ROUTES_CHOIX), "or reçu par la destination d'une route intérieure".into())));
    }
    if r.notifications && is_file(chunk, "NotificationPanel.lua") {
        return Some(patch_notifications(src).map(|t| (t, "bouton d'effacement des notifications".into())));
    }
    if r.bandeau && entree_bandeau {
        return Some(Ok((ajoute(src, BANDEAU_LUA), "bandeau de TopPanel Extension Pro".into())));
    }
    if r.politiques && is_file(chunk, "GovernmentScreen.lua") {
        return Some(patch_politiques(src).map(|t| (t, "effet des cartes de politique".into())));
    }
    if r.rapports && is_file(chunk, "ReportsList.lua") {
        return Some(Ok((ajoute(src, LISTE), "liste des rapports de Better Report Screen".into())));
    }
    if r.ressources_equipe && is_file(chunk, "WorldViewIconsManager.lua") {
        if has(src, "src/mods/ressources_equipe.lua") {
            return Some(Err("déjà modifié".into()));
        }
        return Some(Ok((ajoute(src, RESSOURCES_EQUIPE_LUA), "ressources vues par les coéquipiers".into())));
    }
    None
}

// ---------------------------------------------------------------------------------------------
// XML.

/// Les types d'infobulles du bandeau, avant la dernière balise </Context> de TopPanel.xml.
pub fn patch_xml_bandeau(src: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(src).map_err(|_| "texte non UTF-8".to_string())?;
    if text.contains("BGD_TooltipType_TopPanel_Food") {
        return Err("déjà modifié".into());
    }
    let end = text.rfind("</Context>").ok_or("balise </Context> introuvable")?;
    Ok([&text[..end], BANDEAU_XML, &text[end..]].concat().into_bytes())
}

/// Le cadre de l'effet sur la carte de politique, après le label NewIcon.
pub fn patch_xml_politiques(src: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(src).map_err(|_| "texte non UTF-8".to_string())?;
    if text.contains("ID=\"EffectContainer\"") {
        return Err("cadre déjà présent".into());
    }
    let label = match text.match_indices("ID=\"NewIcon\"").map(|(i, _)| i).collect::<Vec<_>>().as_slice() {
        [i] => *i,
        v => return Err(format!("{} labels NewIcon au lieu de 1", v.len())),
    };
    let close = text[label..].find("/>").ok_or("label NewIcon non fermé")? + label + 2;
    let line_end = text[close..].find('\n').map_or(text.len(), |i| close + i + 1);
    Ok([&text[..line_end], POL_XML, &text[line_end..]].concat().into_bytes())
}

/// Textes des mods (textes.tsv) : (clé, langue) → texte.
pub(crate) fn textes() -> &'static HashMap<(&'static str, &'static str), &'static str> {
    static T: OnceLock<HashMap<(&str, &str), &str>> = OnceLock::new();
    T.get_or_init(|| {
        TEXTES
            .lines()
            .filter_map(|l| {
                let mut it = l.splitn(3, '\t');
                Some(((it.next()?, it.next()?), it.next()?))
            })
            .collect()
    })
}

pub(crate) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Les valeurs d'attribut `"LOC_…"` connues des textes des mods, traduites dans `langue` (anglais
/// à défaut) : sans le mod, la base de localisation ne les a plus.
pub fn traduire_xml(text: &str, langue: &str) -> String {
    let t = textes();
    let mut out = String::with_capacity(text.len() + 1024);
    let mut rest = text;
    while let Some(i) = rest.find("\"LOC_") {
        out.push_str(&rest[..i + 1]);
        rest = &rest[i + 1..];
        let end = rest.find('"').unwrap_or(rest.len());
        let key = &rest[..end];
        match t.get(&(key, langue)).or_else(|| t.get(&(key, "en_US"))) {
            Some(s) => out.push_str(&xml_escape(s)),
            None => out.push_str(key),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Le XML à mettre à la place de celui que l'exe vient de lire, et ce qu'on a fait.
pub fn xml(r: &Reprises, name: &str, src: &[u8], langue: &dyn Fn() -> String, jeu: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Option<Result<(Vec<u8>, String), String>> {
    if r.rapports && is_file(name, "ReportScreen.xml") {
        let l = langue();
        return Some(Ok((traduire_xml(RAPPORTS_XML, &l).into_bytes(), format!("écran de Better Report Screen du proxy ({l})"))));
    }
    if r.bandeau && is_file(name, "TopPanel.xml") {
        return Some(patch_xml_bandeau(src).map(|t| (t, "infobulles de TopPanel Extension Pro".into())));
    }
    if r.politiques && is_file(name, "GovernmentScreen.xml") {
        let base = if has(src, "ARISTOS") {
            match jeu("Base/Assets/UI/Screens/GovernmentScreen.xml") {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            }
        } else {
            src.to_vec()
        };
        return Some(patch_xml_politiques(&base).map(|t| (t, "cadre de l'effet des cartes de politique".into())));
    }
    None
}
