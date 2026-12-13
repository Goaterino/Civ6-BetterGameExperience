//! Mods d'interface du Workshop repris sous macOS, le pendant de mods_ui.rs : mêmes textes et mêmes
//! réglages (proxy/src/mods_texte.rs), posés par l'accroche de `luaL_loadbuffer` (macos_lua.rs) et
//! de la lecture XML (macos_xml.rs).
//!
//! - `Civ6Proxy_Charger(nom)` compile un fichier embarqué par le `luaL_loadbuffer` de HavokScript
//!   (celui que macos_lua.rs a détourné, appelé directement) : la fonction compilée, ou le message
//!   d'erreur, reste sur la pile et est rendue, comme sous Windows. C'est la seule native du
//!   chargeur qui ne rend pas une chaîne.
//! - `Civ6Proxy_FinRoute` (tours des routes commerciales) : la native `Civ6Proxy_MacFinRoute` rend
//!   « départ,fin » (BgdFinRoute du proxy GameCore, avancement_mac.rs), que la cale ajoutée au
//!   script redécoupe en deux valeurs, comme la native Windows.
//! - La langue de l'écran des rapports est lue par `Localization::GetCurrentLanguage`, exportée par
//!   GameCore ; les fichiers du jeu sont relus dans `Civ6.app/Contents/Assets`.

use super::journal::log;
use super::mods_texte::{self, Reprises, EMBARQUES};
use super::options::{argument_n, lire, publier, LuaCFn};
use super::ui::reglage;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// Les reprises actives, lues dans rollover_proxy.cfg (on par défaut, comme sous Windows).
pub fn reprises_de(cfg: &str) -> Reprises {
    Reprises {
        charges: reglage(cfg, "ui_charges", true),
        routes: reglage(cfg, "ui_routes", true),
        notifications: reglage(cfg, "ui_notifications", true),
        bandeau: reglage(cfg, "ui_bandeau", true),
        politiques: reglage(cfg, "ui_politiques", true),
        rapports: reglage(cfg, "ui_rapports", true),
        ressources_equipe: reglage(cfg, "ui_ressources_equipe", true),
    }
}

fn reprises() -> Reprises {
    reprises_de(&lire().unwrap_or_default())
}

/// Un fichier du jeu, `rel` sous `Civ6.app/Contents/Assets` (l'exe est dans `Contents/MacOS`).
fn fichier_du_jeu(rel: &str) -> Result<Vec<u8>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("exe introuvable : {e}"))?;
    let assets = exe.parent().and_then(|p| p.parent()).ok_or("dossier du jeu introuvable")?.join("Assets");
    let p = assets.join(rel);
    std::fs::read(&p).map_err(|e| format!("{} illisible : {e}", p.display()))
}

/// Langue du jeu (`fr_FR`…), `en_US` à défaut.
fn langue() -> String {
    unsafe {
        let courante = dlsym(RTLD_DEFAULT, c"_ZN12Localization18GetCurrentLanguageEv".as_ptr());
        let type_ = dlsym(RTLD_DEFAULT, c"_ZNK12Localization8Language7GetTypeEv".as_ptr());
        if courante.is_null() || type_.is_null() {
            return "en_US".into();
        }
        let courante: unsafe extern "C" fn() -> *const c_void = std::mem::transmute(courante);
        let type_: unsafe extern "C" fn(*const c_void) -> *const c_char = std::mem::transmute(type_);
        let l = courante();
        let t = if l.is_null() { std::ptr::null() } else { type_(l) };
        if t.is_null() {
            return "en_US".into();
        }
        let s = CStr::from_ptr(t).to_string_lossy().into_owned();
        if s.len() == 5 && s.as_bytes()[2] == b'_' { s } else { "en_US".into() }
    }
}

// ---------------------------------------------------------------------------------------------
// Natives.

/// `Civ6Proxy_Charger(nom)` : la fonction compilée du fichier embarqué, ou le texte d'erreur.
unsafe extern "C-unwind" fn mac_charger(l: *mut c_void) -> c_int {
    let nom = argument_n(l, 1);
    let Some(&(_, texte)) = EMBARQUES.iter().find(|(n, _)| n.eq_ignore_ascii_case(&nom)) else {
        return super::options::rendre(l, &format!("fichier embarqué inconnu : {nom}"));
    };
    let chunk = CString::new(format!("@BetterGameDLLs/{nom}.lua")).unwrap_or_default();
    // Fonction compilée, ou texte d'erreur : l'un ou l'autre reste sur la pile.
    super::lua::compiler(l, texte, &chunk);
    1
}

/// `Civ6Proxy_MacFinRoute(6 entiers)` : « départ,fin » de la route, ou "".
unsafe extern "C-unwind" fn mac_fin_route(l: *mut c_void) -> c_int {
    if APPELS_ROUTE.fetch_add(1, Ordering::Relaxed) < 5 {
        log("mods : Civ6Proxy_MacFinRoute appelée");
    }
    let a: [i32; 6] = std::array::from_fn(|i| argument_n(l, i as c_int + 1).trim().parse::<f64>().map(|v| v as i32).unwrap_or(-1));
    let mut sortie = [0i32; 2];
    let lu = super::ui::export("BgdFinRoute")
        .map(|f| std::mem::transmute::<usize, unsafe extern "C" fn(*const i32, *mut i32) -> i32>(f)(a.as_ptr(), sortie.as_mut_ptr()) == 1)
        .unwrap_or(false);
    super::options::rendre(l, &if lu { format!("{},{}", sortie[0], sortie[1]) } else { String::new() })
}

/// Rend `Civ6Proxy_FinRoute` (fin, départ) comme sous Windows ; ajoutée aux scripts repris.
const CALE_FIN_ROUTE: &str = r#"
-- macOS : natives à une seule chaîne (startup_proxy/src/macos_mods.rs).
if Civ6Proxy_MacFinRoute ~= nil and Civ6Proxy_FinRoute == nil then
	Civ6Proxy_FinRoute = function(...)
		local a = {...};
		for i = 1, 6 do a[i] = string.format("%.0f", tonumber(a[i]) or -1); end
		local s = Civ6Proxy_MacFinRoute(a[1], a[2], a[3], a[4], a[5], a[6]);
		if s == nil or s == "" then return nil; end
		local depart, fin = string.match(s, "^(-?%d+),(-?%d+)$");
		if depart == nil then return nil; end
		return tonumber(fin), tonumber(depart);
	end
end
"#;

const NATIVES: [(LuaCFn, &str); 2] = [(mac_charger, "Civ6Proxy_Charger\0"), (mac_fin_route, "Civ6Proxy_MacFinRoute\0")];

static APPELS_ROUTE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PUBLIE_LOG: AtomicBool = AtomicBool::new(false);

unsafe fn publier_natives(l: *mut c_void) {
    let ok = publier(l, &NATIVES);
    if !PUBLIE_LOG.swap(true, Ordering::Relaxed) {
        log(if ok { "mods : Civ6Proxy_Charger et Civ6Proxy_MacFinRoute posées" } else { "mods : natives non posées, fichiers embarqués et tours des routes indisponibles" });
    }
}

// ---------------------------------------------------------------------------------------------
// Aiguillage.

/// Étape 1 (avant les correctifs) : le texte entier à compiler à la place de l'original.
pub fn remplacer(chunk: &str, src: &[u8]) -> Option<(Vec<u8>, String)> {
    match mods_texte::remplacer(&reprises(), chunk, src, &fichier_du_jeu)? {
        Ok((t, quoi)) => Some((t, quoi)),
        Err(e) => {
            log(&format!("mods : {chunk} : reprise laissée de côté : {e}"));
            None
        }
    }
}

/// Étape 3 (après les correctifs) : nos blocs ajoutés. Pose les natives dans le contexte.
pub unsafe fn ajouter(l: *mut c_void, chunk: &str, src: &[u8], entree_bandeau: bool) -> Option<(Vec<u8>, String)> {
    match mods_texte::ajouter(&reprises(), chunk, src, entree_bandeau)? {
        Ok((mut t, quoi)) => {
            publier_natives(l);
            if t.windows(18).any(|w| w == b"Civ6Proxy_FinRoute") {
                t.extend_from_slice(CALE_FIN_ROUTE.as_bytes());
            }
            Some((t, quoi))
        }
        Err(e) => {
            log(&format!("mods : {chunk} : reprise laissée de côté : {e}"));
            None
        }
    }
}

/// Le contexte reçoit-il un script remplacé (texte du proxy) ? Les natives y sont posées aussi.
pub unsafe fn apres_remplacement(l: *mut c_void) {
    publier_natives(l);
}

pub use mods_texte::prendre_entree_bandeau;

/// XML lu : le texte de remplacement et ce qui est fait, ou None.
pub fn xml(chemin: &str, texte: &[u8]) -> Option<(Result<Vec<u8>, String>, String)> {
    let r = reprises();
    mods_texte::xml_lu(&r, chemin);
    mods_texte::xml(&r, chemin, texte, &langue, &fichier_du_jeu).map(|res| match res {
        Ok((t, quoi)) => (Ok(t), quoi),
        Err(e) => (Err(e), "mods".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reglages_par_defaut() {
        let r = reprises_de("");
        assert!(r.charges && r.routes && r.notifications && r.bandeau && r.politiques && r.rapports && r.ressources_equipe);
        let r = reprises_de("ui_bandeau=off\nui_rapports=off\n");
        assert!(!r.bandeau && !r.rapports && r.charges);
    }

    /// La cale de la fin de route compile et redécoupe « départ,fin » en (fin, départ).
    #[test]
    fn cale_fin_route() {
        let lua = format!("{CALE_FIN_ROUTE}\nlocal f, d = Civ6Proxy_FinRoute(0, 1, 2, 3, 0, 65536)\nassert(f == 42 and d == 12)\nCivx = 1\n");
        let pilote = format!("Civ6Proxy_MacFinRoute = function(a,b,c,d,e,f) assert(f == '65536'); return '12,42' end\n{lua}");
        let f = std::env::temp_dir().join(format!("bge_route_{}.lua", std::process::id()));
        std::fs::write(&f, pilote).unwrap();
        if let Ok(o) = std::process::Command::new("lua").arg(&f).output() {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let _ = std::fs::remove_file(&f);
    }

    fn assets() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        let p = std::path::Path::new(&home).join("Library/Application Support/Steam/steamapps/common/Sid Meier's Civilization VI/Civ6.app/Contents/Assets");
        p.is_dir().then_some(p)
    }

    /// Les reprises sur les fichiers du jeu Mac : chaque bloc s'applique, et le résultat passe
    /// `luac -p` quand l'original le passe.
    #[test]
    fn fichiers_du_jeu() {
        let Some(a) = assets() else { return };
        let r = reprises_de("");
        let lit = |rel: &str| std::fs::read(a.join(rel)).unwrap_or_else(|e| panic!("{rel} : {e}"));
        let compile = |t: &[u8]| {
            let f = std::env::temp_dir().join(format!("bge_mods_{}.lua", std::process::id()));
            std::fs::write(&f, t).unwrap();
            let ok = std::process::Command::new("luac").arg("-p").arg(&f).output().map(|o| o.status.success()).unwrap_or(true);
            let _ = std::fs::remove_file(&f);
            ok
        };
        for (rel, bandeau) in [
            ("Base/Assets/UI/Panels/NotificationPanel.lua", false),
            ("Base/Assets/UI/Screens/GovernmentScreen.lua", false),
            ("Base/Assets/UI/PartialScreens/ReportsList.lua", false),
            ("Base/Assets/UI/WorldViewIconsManager.lua", false),
            ("Base/Assets/UI/TopPanel.lua", true),
            ("Base/Assets/UI/UnitFlagManager.lua", false),
            ("Base/Assets/UI/Choosers/TradeRouteChooser.lua", false),
        ] {
            let src = lit(rel);
            let (t, quoi) = mods_texte::ajouter(&r, rel, &src, bandeau).unwrap_or_else(|| panic!("{rel} : rien")).unwrap_or_else(|e| panic!("{rel} : {e}"));
            assert!(!quoi.is_empty());
            if compile(&src) {
                assert!(compile(&t), "{rel} ne compile plus");
            }
        }
        let xml = lit("Base/Assets/UI/Screens/GovernmentScreen.xml");
        mods_texte::patch_xml_politiques(&xml).unwrap();
        let top = lit("Base/Assets/UI/TopPanel.xml");
        mods_texte::patch_xml_bandeau(&top).unwrap();
        // Les fichiers embarqués (rapports) sont en syntaxe HavokScript, que luac refuse : ceux de
        // Windows, compilés par le jeu.
        assert!(EMBARQUES.iter().all(|(_, t)| !t.is_empty()));
    }
}
