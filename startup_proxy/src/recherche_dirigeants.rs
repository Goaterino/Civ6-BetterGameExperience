//! Recherche dans les listes de dirigeants de la configuration solo et du salon.

pub(crate) const SCRIPT_SOLO: &str = "advancedsetup.lua";
pub(crate) const XML_SOLO: &str = "AdvancedSetup.xml";
pub(crate) const INSTANCE: &str = include_str!("recherche_dirigeants.xml");

/// Dans le salon, les textes sont déjà chargés par le bloc de salon_texte.rs.
pub(crate) fn patch_lua_solo(src: &[u8]) -> Vec<u8> {
    const BLOC: &str = concat!(
        include_str!("../../textes/bgd_textes.lua"),
        include_str!("../../textes/bgd_texte.lua"),
        include_str!("recherche_dirigeants.lua"),
    );
    let mut out = src.to_vec();
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(BLOC.as_bytes());
    out
}

pub(crate) fn patch_xml_solo(src: &[u8]) -> Result<Vec<u8>, String> {
    let mut texte = String::from_utf8(src.to_vec()).map_err(|_| "texte non UTF-8".to_string())?;
    if texte.contains("Name=\"BGD_RechercheDirigeants\"") {
        return Err("instance déjà présente".into());
    }
    let fin = super::xml_texte::fin_du_contexte(&texte)?;
    texte.insert_str(fin, INSTANCE);
    Ok(texte.into_bytes())
}
