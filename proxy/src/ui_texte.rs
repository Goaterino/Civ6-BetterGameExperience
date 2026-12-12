//! Correctifs d'interface en texte seul (Lua et XML du jeu), communs à Windows (ui.rs, proxy de
//! GameCore) et macOS (startup_proxy/src/macos_ui.rs, chargeur). Les natives qu'ils appellent sont
//! posées par chaque système.

/// Bloc du réglage `ui_avancement` (WorldTracker.lua), et son libellé (WorldTrackerResearch.xml,
/// WorldTrackerCivic.xml).
pub(crate) const AVANCEMENT_BLOCK: &str = include_str!("ui_avancement.lua");
pub(crate) const AVANCEMENT_XML: &str = "<Label ID=\"BGD_Avancement\" Anchor=\"R,T\" Offset=\"0,6\" Style=\"FontNormal14\" String=\"\" Hidden=\"1\" />";

pub(crate) fn append_blocks(src: &[u8], blocks: &[&str]) -> Vec<u8> {
    let mut out = src.to_vec();
    for b in blocks {
        out.extend_from_slice(b"
");
        out.extend_from_slice(b.as_bytes());
    }
    out
}

/// WorldTrackerResearch.xml / WorldTrackerCivic.xml : libellé `BGD_Avancement` dans l'en-tête du
/// panneau, après le bouton du nom (`ui_avancement.lua` le remplit).
pub fn patch_avancement_xml(src: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(src).map_err(|_| "texte non UTF-8".to_string())?;
    if text.contains("BGD_Avancement") {
        return Err("déjà corrigé".into());
    }
    let at = text.find("ID=\"TitleButton\"").ok_or("TitleButton introuvable")?;
    let end = text[at..].find("/>").ok_or("TitleButton non fermé")? + at + 2;
    let mut out = String::with_capacity(text.len() + AVANCEMENT_XML.len() + 8);
    out.push_str(&text[..end]);
    out.push_str("\r\n\t\t\t\t");
    out.push_str(AVANCEMENT_XML);
    out.push_str(&text[end..]);
    Ok(out.into_bytes())
}

/// WorldTracker.lua (jeu ou BSM) suivi de `ui_avancement.lua`.
pub fn patch_avancement(src: &[u8]) -> Result<Vec<u8>, String> {
    let has = |pat: &str| src.windows(pat.len()).any(|w| w == pat.as_bytes());
    if has("Civ6RolloverProxy (src/ui_avancement.lua)") {
        return Err("déjà corrigé".into());
    }
    for pat in ["function UpdateResearchPanel(", "function UpdateCivicsPanel(", "m_researchInstance", "m_civicsInstance"] {
        if !has(pat) {
            return Err(format!("{pat} introuvable"));
        }
    }
    Ok(append_blocks(src, &[AVANCEMENT_BLOCK]))
}
