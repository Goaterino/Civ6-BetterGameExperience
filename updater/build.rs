//! Ressources de l'exe (ressources/BetterGameExperience.rc) : manifeste (pas d'élévation au
//! lancement, comctl32 v6, versions de Windows, DPI) et informations de version. Un exe sans
//! manifeste ni description ressemble davantage, pour un antivirus, à un logiciel malveillant.
//!
//! La version est celle de la crate (Cargo.toml), pas celle de la release : un installeur dont le
//! code ne change pas reste le même fichier, au même hash, d'une release à l'autre, et garde la
//! réputation acquise auprès des antivirus (updater/README.md, « Hash stable »).
//!
//! Le compilateur de ressources est rc.exe pour la chaîne MSVC, celle de la release, qui l'exige ;
//! windres pour la chaîne GNU, qui peut ne pas l'avoir : l'exe s'en passe alors (gui.rs active
//! comctl32 v6 autrement).

fn main() {
    println!("cargo:rerun-if-changed=ressources");
    // Ressources Windows seulement : le binaire Linux n'en a pas, et sous macOS c'est l'Info.plist du
    // bundle (macos/Info.plist).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env!("CARGO_PKG_VERSION");
    let numbers: Vec<u16> = version.split('.').take(3).map_while(|n| n.parse().ok()).collect();
    let [major, minor, patch] = numbers[..] else { panic!("version de la crate illisible : {version}") };
    let macros = [
        format!("VER_MAJOR={major}"),
        format!("VER_MINOR={minor}"),
        format!("VER_PATCH={patch}"),
        format!("VER_STR=\"{version}\""),
    ];
    // Aussi dans l'exe des tests : sous MSVC, gui.rs importe TaskDialogIndirect, que seul comctl32
    // v6 (le manifeste) exporte ; sans lui, l'exe ne se lancerait pas.
    let result = embed_resource::compile_for_everything("ressources/BetterGameExperience.rc", &macros);

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // Le manifeste vient des ressources, pas de celui que link.exe écrirait à côté de l'exe.
        println!("cargo:rustc-link-arg=/MANIFEST:NO");
        // Compilation reproductible : ni date ni identifiant aléatoire dans l'en-tête PE et le
        // répertoire de débogage. Mêmes sources, même chaîne d'outils : mêmes octets.
        println!("cargo:rustc-link-arg=/Brepro");
        result.manifest_required().unwrap();
    } else {
        result.manifest_optional().unwrap();
    }
}
