//! Signaux d'équipe sous macOS, le pendant de proxy/src/pings.rs : mêmes blocs Lua et mêmes
//! contrôles de GenVFX.xml (proxy/src/pings_texte.rs), posés quand les correctifs POL sont actifs
//! pour la partie (`BgdPolActifs`, comme `pol::actifs()` sous Windows) :
//! - GenVFX.xml : les contrôles de la roue et des marqueurs (macos_ui.rs, `xml`) ;
//! - GenVFX.lua (carte), ChatPanel.lua (discussion), WorldTracker.lua (filtre) : `compose`, à la
//!   place des reprises de mods comme sous Windows (macos_ui.rs, `finir`).
//!
//! Natives à une seule chaîne (macos_options.rs dit pourquoi), rendues par la cale `CALE` sous les
//! noms qu'attendent les blocs :
//! - `Civ6Proxy_PingSound(nom, pourcentage, muet_sans_focus)` : le WAV du proxy (les mêmes que sous
//!   Windows), joué par `NSSound` au volume `pourcentage` ; `nil` arrête le son en cours. Un son
//!   chasse le précédent, comme `PlaySound` asynchrone ;
//! - `Civ6Proxy_PingPref(clé)` et `Civ6Proxy_PingPrefsSave(lignes)` : les `ping_*` de
//!   rollover_proxy.cfg (dossier de BetterGameExperience), même fusion que sous Windows.
//!
//! Pas d'images ni de sons de banque : le mod de médias (`DLC/BGEPings`, startup_proxy/src/medias.rs)
//! n'est pas posé sous macOS, `Civ6Proxy_MediasPings` y manque, et l'hôte ne l'ajoute pas à une
//! partie où joue un Mac. La cale pose `BGD_PingsSansMedias` : catalog.lua garde alors les glyphes
//! de police et les WAV du proxy au lieu des textures et des évènements Wwise du mod (fond de la
//! roue et ondes sans image).
//!
//! Le son passe par une réserve d'autorelease à lui (les objets de `dataWithBytes:` et de NSSound
//! ne s'accumulent pas si le fil de Lua n'en vide pas) ; le premier son joué note dans le journal
//! s'il l'est du fil principal et ce que `play` a rendu (`pings : son joué …`).

use super::journal::log;
use super::options::{argument_n, lire, publier, rendre, LuaCFn};
use super::pings_texte::{compose, merge_prefs, pref, CFG_NAME};
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Les WAV embarqués, ceux de `catalog.lua` (test `sons_du_catalogue`).
const SONS: [(&str, &[u8]); 5] = [
    ("assist", include_bytes!("../../proxy/src/mods/pings/audio/assist.wav")),
    ("coming", include_bytes!("../../proxy/src/mods/pings/audio/coming.wav")),
    ("danger", include_bytes!("../../proxy/src/mods/pings/audio/danger.wav")),
    ("look", include_bytes!("../../proxy/src/mods/pings/audio/look.wav")),
    ("missing", include_bytes!("../../proxy/src/mods/pings/audio/missing.wav")),
];

/// Les scripts qui reçoivent un bloc (nom en minuscules) : carte, discussion, et le filtre seul.
pub fn concerne(nom: &str) -> bool {
    matches!(nom, "genvfx.lua" | "chatpanel.lua" | "worldtracker.lua")
}

pub fn actifs() -> bool {
    super::pol::BgdPolActifs() != 0
}

const CALE: &str = r#"
-- macOS : pas de mod de médias, glyphes et WAV du proxy (catalog.lua) ; natives à une seule
-- chaîne (startup_proxy/src/macos_signaux.rs).
BGD_PingsSansMedias = true;
if Civ6Proxy_MacPingSound ~= nil then
	Civ6Proxy_PingSound = function(nom, pourcentage, muet)
		local m = (muet == true or (type(muet) == "number" and muet ~= 0)) and "1" or "0";
		Civ6Proxy_MacPingSound(nom ~= nil and tostring(nom) or "", tostring(pourcentage or 0), m);
	end
	Civ6Proxy_PingPref = function(cle) return tonumber(Civ6Proxy_MacPingPref(tostring(cle))); end
	Civ6Proxy_PingPrefsSave = function(lignes)
		if Civ6Proxy_MacPingPrefsSave(tostring(lignes)) == "1" then return 1; end
	end
end
"#;

/// Le script avec les blocs des signaux, la cale devant (après une éventuelle marque UTF-8).
pub unsafe fn lua(l: *mut c_void, nom: &str, src: &[u8]) -> Vec<u8> {
    let natives = publier(l, &NATIVES);
    if !natives {
        log(&format!("pings : {nom} : natives non posées, signaux sans son ni préférences enregistrées"));
    }
    let t = compose(nom == "genvfx.lua", nom == "chatpanel.lua", src);
    if !natives {
        return t;
    }
    let bom = if t.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };
    let mut out = t[..bom].to_vec();
    out.extend_from_slice(CALE.as_bytes());
    out.extend_from_slice(&t[bom..]);
    out
}

// ---------------------------------------------------------------------------------------------
// Préférences.

unsafe extern "C-unwind" fn mac_ping_pref(l: *mut c_void) -> c_int {
    let cle = argument_n(l, 1);
    let v = lire().ok().and_then(|cfg| pref(&cfg, &cle));
    rendre(l, &v.map(|v| v.to_string()).unwrap_or_default())
}

unsafe extern "C-unwind" fn mac_ping_prefs_save(l: *mut c_void) -> c_int {
    let changes = argument_n(l, 1);
    let r = lire().and_then(|existant| {
        let texte = merge_prefs(&existant, &changes)?;
        if texte != existant {
            super::options::ecrire(&texte)?;
            log(&format!("pings : {CFG_NAME} saved ({})", changes.lines().collect::<Vec<_>>().join(", ")));
        }
        Ok(())
    });
    match r {
        Ok(()) => rendre(l, "1"),
        Err(e) => {
            log(&format!("pings : {e}"));
            rendre(l, "")
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sons : NSSound par le runtime Objective-C, trouvé par dlsym (rien à lier : le jeu charge AppKit).

extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

/// Le son en cours (un NSSound retenu), 0 sans lui.
static EN_COURS: AtomicUsize = AtomicUsize::new(0);

struct Objc {
    envoi: usize,
    classe: unsafe extern "C" fn(*const c_char) -> usize,
    selecteur: unsafe extern "C" fn(*const c_char) -> usize,
}

unsafe fn objc() -> Option<Objc> {
    let f = |n: &str| {
        let c = CString::new(n).ok()?;
        let p = dlsym(RTLD_DEFAULT, c.as_ptr());
        (!p.is_null()).then_some(p as usize)
    };
    Some(Objc {
        envoi: f("objc_msgSend")?,
        classe: std::mem::transmute(f("objc_getClass")?),
        selecteur: std::mem::transmute(f("sel_registerName")?),
    })
}

impl Objc {
    unsafe fn sel(&self, n: &str) -> usize {
        let c = CString::new(n).unwrap();
        (self.selecteur)(c.as_ptr())
    }
    unsafe fn classe(&self, n: &str) -> usize {
        let c = CString::new(n).unwrap();
        (self.classe)(c.as_ptr())
    }
    unsafe fn id(&self, o: usize, s: &str) -> usize {
        let f: unsafe extern "C" fn(usize, usize) -> usize = std::mem::transmute(self.envoi);
        f(o, self.sel(s))
    }
    unsafe fn booleen(&self, o: usize, s: &str) -> bool {
        let f: unsafe extern "C" fn(usize, usize) -> u8 = std::mem::transmute(self.envoi);
        f(o, self.sel(s)) != 0
    }
}

/// Arrête et lâche le son en cours.
unsafe fn arreter(o: &Objc) {
    let s = EN_COURS.swap(0, Ordering::Relaxed);
    if s != 0 {
        o.id(s, "stop");
        o.id(s, "release");
    }
}

/// Volume de `NSSound` pour un pourcentage de Lua (`1` à `100`), None hors bornes.
fn volume(pourcentage: &str) -> Option<f32> {
    let p = pourcentage.trim().parse::<f64>().ok()?.round();
    (1.0..=100.0).contains(&p).then_some((p / 100.0) as f32)
}

/// Réserve d'autorelease vidée à la sortie de `jouer`, quel que soit le chemin.
struct Reserve(usize, usize);

impl Drop for Reserve {
    fn drop(&mut self) {
        if self.0 != 0 {
            let pop: unsafe extern "C" fn(usize) = unsafe { std::mem::transmute(self.0) };
            unsafe { pop(self.1) };
        }
    }
}

unsafe fn reserve() -> Reserve {
    let f = |n: &str| {
        let c = CString::new(n).unwrap();
        dlsym(RTLD_DEFAULT, c.as_ptr()) as usize
    };
    let (push, pop) = (f("objc_autoreleasePoolPush"), f("objc_autoreleasePoolPop"));
    if push == 0 || pop == 0 {
        return Reserve(0, 0);
    }
    let push: unsafe extern "C" fn() -> usize = std::mem::transmute(push);
    Reserve(pop, push())
}

extern "C" {
    fn pthread_main_np() -> c_int;
}

static PREMIER: std::sync::Once = std::sync::Once::new();

unsafe fn jouer(nom: &str, pourcentage: &str, muet_sans_focus: bool) {
    let Some(o) = objc() else { return };
    let _reserve = reserve();
    if nom.is_empty() {
        arreter(&o);
        return;
    }
    let (Some(v), Some((_, wav))) = (volume(pourcentage), SONS.iter().find(|(n, _)| *n == nom)) else {
        return;
    };
    if muet_sans_focus {
        let app = o.id(o.classe("NSApplication"), "sharedApplication");
        if app != 0 && !o.booleen(app, "isActive") {
            return;
        }
    }
    let (nsdata, nssound) = (o.classe("NSData"), o.classe("NSSound"));
    if nsdata == 0 || nssound == 0 {
        return;
    }
    let avec_octets: unsafe extern "C" fn(usize, usize, *const u8, usize) -> usize = std::mem::transmute(o.envoi);
    let donnees = avec_octets(nsdata, o.sel("dataWithBytes:length:"), wav.as_ptr(), wav.len());
    let avec_donnees: unsafe extern "C" fn(usize, usize, usize) -> usize = std::mem::transmute(o.envoi);
    let son = avec_donnees(o.id(nssound, "alloc"), o.sel("initWithData:"), donnees);
    if son == 0 {
        return;
    }
    let regler: unsafe extern "C" fn(usize, usize, f32) = std::mem::transmute(o.envoi);
    regler(son, o.sel("setVolume:"), v);
    arreter(&o);
    EN_COURS.store(son, Ordering::Relaxed);
    let joue = o.booleen(son, "play");
    PREMIER.call_once(|| {
        let principal = if pthread_main_np() == 1 { "oui" } else { "non" };
        log(&format!("pings : son joué ({nom}, volume {v}, fil principal : {principal}, play={})", joue as u8));
    });
}

unsafe extern "C-unwind" fn mac_ping_sound(l: *mut c_void) -> c_int {
    let nom = argument_n(l, 1);
    if nom.is_empty() || super::signaux::actifs() {
        jouer(&nom, &argument_n(l, 2), argument_n(l, 3) == "1");
    }
    rendre(l, "")
}

const NATIVES: [(LuaCFn, &str); 3] = [
    (mac_ping_sound, "Civ6Proxy_MacPingSound\0"),
    (mac_ping_pref, "Civ6Proxy_MacPingPref\0"),
    (mac_ping_prefs_save, "Civ6Proxy_MacPingPrefsSave\0"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sons_du_catalogue() {
        let catalogue = include_str!("../../proxy/src/mods/pings/catalog.lua");
        let mut noms: Vec<&str> = catalogue.split("sound=\"").skip(1).map(|s| s.split('"').next().unwrap()).collect();
        noms.sort();
        noms.dedup();
        assert_eq!(noms, SONS.iter().map(|(n, _)| *n).collect::<Vec<_>>());
        let dossier = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../proxy/src/mods/pings/audio");
        let mut wav: Vec<String> = std::fs::read_dir(dossier).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        wav.sort();
        assert_eq!(wav, SONS.iter().map(|(n, _)| format!("{n}.wav")).collect::<Vec<_>>());
        for (_, w) in SONS {
            assert_eq!(&w[..4], b"RIFF");
        }
    }

    #[test]
    fn volumes() {
        assert_eq!(volume("100"), Some(1.0));
        assert_eq!(volume("50.0"), Some(0.5));
        assert_eq!(volume("0"), None);
        assert_eq!(volume("101"), None);
        assert_eq!(volume(""), None);
    }

    #[test]
    fn cale_devant_le_bloc() {
        assert!(concerne("genvfx.lua") && concerne("chatpanel.lua") && concerne("worldtracker.lua"));
        assert!(!concerne("options.lua"));
        let t = compose(false, true, b"\xef\xbb\xbf--StockChat");
        assert!(t.starts_with(b"\xef\xbb\xbf"));
        for nom in ["Civ6Proxy_PingSound", "Civ6Proxy_PingPref", "Civ6Proxy_PingPrefsSave"] {
            assert!(CALE.contains(&format!("{nom} = function")));
        }
        assert!(CALE.contains("BGD_PingsSansMedias = true"));
        assert!(include_str!("../../proxy/src/mods/pings/catalog.lua").contains("if call.skin and not BGD_PingsSansMedias then"));
        for (_, n) in NATIVES {
            assert!(CALE.contains(n.trim_end_matches('\0')));
        }
    }
}
