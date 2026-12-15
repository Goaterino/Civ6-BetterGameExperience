//! Better Spectator Mod : ses deux retouches, communes à Windows (mods_ui.rs) et macOS
//! (startup_proxy/src/macos_bsm.rs). Correctifs POL : `Spectator.lua` (script de gameplay) change la
//! simulation, `Spectator_UI.lua` l'interface qui allait avec.

fn has(src: &[u8], pat: &str) -> bool {
    src.windows(pat.len()).any(|w| w == pat.as_bytes())
}

pub(crate) fn find(src: &[u8], pat: &str) -> Vec<usize> {
    let p = pat.as_bytes();
    (0..src.len().saturating_sub(p.len() - 1)).filter(|&i| &src[i..i + p.len()] == p).collect()
}

/// Le chunk appartient-il au mod BSM ? Le dossier varie : Workshop (identifiant numerique),
/// archive locale, ou copie de dev.
pub fn dans_bsm(chunk: &str) -> bool {
    const MARQUEURS: [&[u8]; 3] = [b"1916397407", b"betterspectatormod", b"spec_v1.2"];
    let p = chunk.as_bytes();
    MARQUEURS.iter().any(|m| p.windows(m.len()).any(|w| w.eq_ignore_ascii_case(*m)))
}

pub(crate) const SPEC_LAST_ID: &str = "Game:GetProperty(\"SPEC_LAST_ID\")";

/// Bloc mis en tête de Spectator_UI.lua : le dernier joueur observé, retenu à chaque
/// `UIDoObserverPlayer` (l'événement que Spectator.lua écoute).
pub(crate) const SPECTATEUR_UI_BLOC: &str = "-- BetterGameDLLs : dernier joueur observé gardé dans l'interface. BSM le mettait dans une\r\n\
-- propriété de partie (SPEC_LAST_ID), écrite par la seule machine du spectateur : désynchro.\r\n\
local BGD_SpecDernier = nil;\r\n\
if ExposedMembers ~= nil and ExposedMembers.LuaEvents ~= nil then\r\n\
\tExposedMembers.LuaEvents.UIDoObserverPlayer.Add(function(id)\r\n\
\t\tif type(id) == \"number\" then BGD_SpecDernier = id; end\r\n\
\tend);\r\n\
end\r\n";

/// Bloc mis en fin de Spectator_UI.lua : BSM ne passe le tour du spectateur qu'à
/// `LocalPlayerTurnBegin`. Pendant une pause (celle de MPH est la pause du jeu), la demande
/// n'aboutit pas et rien ne la refait : le spectateur devait passer son tour à la main. On la refait
/// à la sortie de la pause, avec les mêmes règles (hors congrès, `BSM_SP` absent ou vrai).
pub(crate) const SPECTATEUR_UI_PAUSE: &str = "\r\n-- BetterGameDLLs : tour du spectateur repassé à la sortie d'une pause.\r\n\
do\r\n\
\tlocal enPause = GameConfiguration.IsPaused();\r\n\
\tlocal function BGD_SpecRepasser()\r\n\
\t\tlocal ok, err = pcall(function()\r\n\
\t\t\tlocal pause = GameConfiguration.IsPaused();\r\n\
\t\t\tlocal sortie = enPause and not pause;\r\n\
\t\t\tenPause = pause;\r\n\
\t\t\tif not sortie or not UI.IsInGame() then return; end\r\n\
\t\t\tlocal id = Game.GetLocalPlayer();\r\n\
\t\t\tlocal pc, p = PlayerConfigurations[id], Players[id];\r\n\
\t\t\tif pc == nil or p == nil or pc:GetLeaderTypeName() ~= \"LEADER_SPECTATOR\" or not p:IsTurnActive() then return; end\r\n\
\t\t\tlocal sp = GameConfiguration.GetValue(\"BSM_SP\");\r\n\
\t\t\tif sp ~= nil and sp ~= true then return; end\r\n\
\t\t\tlocal segment = Game.GetCurrentTurnSegment();\r\n\
\t\t\tif (WORLD_CONGRESS_STAGE_1 ~= nil and segment == WORLD_CONGRESS_STAGE_1)\r\n\
\t\t\t\tor (WORLD_CONGRESS_STAGE_2 ~= nil and segment == WORLD_CONGRESS_STAGE_2) then return; end\r\n\
\t\t\tUI.RequestAction(ActionTypes.ACTION_ENDTURN, { REASON = \"UserForced\" });\r\n\
\t\t\tprint(\"BGE : tour du spectateur repasse apres la pause\");\r\n\
\t\tend);\r\n\
\t\tif not ok then print(\"BGE : repasser le tour : \" .. tostring(err)); end\r\n\
\tend\r\n\
\tEvents.GameConfigChanged.Add(BGD_SpecRepasser);\r\n\
\tEvents.PlayerInfoChanged.Add(BGD_SpecRepasser);\r\n\
end\r\n";

/// Spectator_UI.lua de BSM relit au début du tour du spectateur le dernier joueur qu'il observait,
/// dans la propriété de partie SPEC_LAST_ID. Spectator.lua l'écrivait à la demande de cette
/// interface, sur la seule machine du spectateur : la propriété divergeait des autres machines.
/// La valeur est désormais gardée dans l'interface (`BGD_SpecDernier`). En fin de fichier, le tour
/// du spectateur est repassé à la sortie d'une pause (`SPECTATEUR_UI_PAUSE`).
pub fn patch_spectateur_ui(src: &[u8]) -> Result<Vec<u8>, String> {
    if has(src, "BGD_SpecDernier") {
        return Err("déjà corrigé".into());
    }
    let pos = find(src, SPEC_LAST_ID);
    if pos.is_empty() {
        return Err("SPEC_LAST_ID introuvable".into());
    }
    // Octets remplacés tels quels : le fichier n'est pas forcément en UTF-8.
    let mut out = SPECTATEUR_UI_BLOC.as_bytes().to_vec();
    let mut debut = 0;
    for p in pos {
        out.extend_from_slice(&src[debut..p]);
        out.extend_from_slice(b"BGD_SpecDernier");
        debut = p + SPEC_LAST_ID.len();
    }
    out.extend_from_slice(&src[debut..]);
    out.extend_from_slice(SPECTATEUR_UI_PAUSE.as_bytes());
    Ok(out)
}

/// Écriture de SPEC_LAST_ID dans Data/Spectator.lua de BSM (deux fois : dans `DoObserverPlayer`,
/// et dans `OnTurnStarted`, jamais branchée, avec un `id` non défini).
const SPEC_LAST_ID_ECRIT: &str = "Game:SetProperty(\"SPEC_LAST_ID\",id)";

/// Data/Spectator.lua de BSM est un script de gameplay : il tourne sur chaque machine. Mais
/// `DoObserverPlayer` n'est appelé que par l'interface du spectateur (`UIDoObserverPlayer`), sur sa
/// seule machine, et y écrivait la propriété de partie SPEC_LAST_ID : m_kProperties divergeait des
/// autres machines (désynchro au contrôle de fin de tour, vue le 2026-11-10). On retire seulement
/// cette écriture ; le reste du script de BSM est compilé tel quel. Spectator_UI.lua garde le dernier
/// joueur observé de son côté (`patch_spectateur_ui`).
pub fn patch_spectateur_data(src: &[u8]) -> Result<Vec<u8>, String> {
    let pos = find(src, SPEC_LAST_ID_ECRIT);
    if has(src, "BGE : SPEC_LAST_ID") {
        return Err("déjà corrigé".into());
    }
    if pos.is_empty() {
        return Err("écriture de SPEC_LAST_ID introuvable".into());
    }
    // Octets remplacés tels quels : le fichier n'est pas forcément en UTF-8. L'instruction devient un
    // commentaire jusqu'à la fin de sa ligne : les numéros de ligne ne changent pas.
    let mut out = Vec::with_capacity(src.len() + 48 * pos.len());
    let mut debut = 0;
    for p in pos {
        out.extend_from_slice(&src[debut..p]);
        out.extend_from_slice(b"-- BGE : SPEC_LAST_ID plus ecrit (desynchro) : ");
        debut = p;
    }
    out.extend_from_slice(&src[debut..]);
    Ok(out)
}
