//! Création sur place : le client crée les objets qui lui manquent et retire ceux que l'hôte n'a pas,
//! au lieu de demander un rechargement complet (`creation_sur_place=on`, par défaut). Jeu 1.0.12.74,
//! exes DX11 et DX12, Gathering Storm seulement : tout est trouvé par motif (tests
//! `sites_in_installed_exes` et `pieces_in_installed_gamecore`) ; les adresses citées ici viennent de
//! la 1.0.12.72.
//!
//! Au contrôle de fin de tour, l'hôte envoie des deltas, les données de création des archives que le
//! client n'a pas et la liste de celles que l'hôte n'a pas. Le client d'origine (`1407f1630`, DX11)
//! n'applique que les deltas : une seule archive d'un seul côté lui fait demander l'instantané complet.
//! GameCore inscrit pourtant, dans la fabrique d'archives de l'exe, une fonction de création et une de
//! destruction par type ; rien ne les appelle. Celles des types d'IA sont incomplètes à côté du
//! chargement d'une partie :
//!
//! - **`BehaviorTree`** (`1805637c0`) : ni abonnement de l'arbre aux événements du joueur
//!   (`180540460`), ni entrée de contrôle, celle qui relie l'arbre à ses unités (conteneur `+0x110` du
//!   gestionnaire de contrôle du joueur, `m_controlId` de l'arbre) ;
//! - **`AI::Operation`** (`1804ce250`) : pas de joueur (`+0x90`, que lit son destructeur), et des
//!   équipes refaites à vide (`1804de200`) par-dessus celles qui viennent d'être lues ;
//! - **`Control::Contract`** (`1803fe9f0`) : le numéro pris au compteur commun des contrats l'avance ;
//! - **`Unit`** (`18064fa80`) : le pointeur de l'unité vers les données de son type (`+0x98`, posé par
//!   `180067b80` au chargement) reste vide, et l'IA du joueur plante en comptant ses unités ;
//! - **`Trade::Edge`** (`18038df60`) : le tronçon copié n'a pas de clé, donc n'est pas inscrit ;
//! - **`District::Instance`** (`1801412c0`, `180141e00`) : l'affichage lit la ville du propriétaire du
//!   lieu avant que les deltas aient mis le lieu à jour ; un quartier détruit reste affiché ;
//! - **`DynamicModifier`** (`18094bc70`) : le compteur des modificateurs (`+0xb0`, hors de toute archive)
//!   ne bouge pas. Ce compteur est commun à toute la partie : un objet en trop décale le numéro de tous
//!   les modificateurs créés après lui, et le retirer emporte les siens, dont l'hôte a donné les numéros à
//!   d'autres (voir « Modificateurs renumérotés ») ;
//! - **toutes** : le conteneur garde son compteur de numéros (`+0x28`). Le prochain objet aurait un
//!   autre numéro que chez l'hôte, donc une autre archive, encore d'un seul côté.
//!
//! Ce module refait ces créations avec les pièces du jeu (fonctions appelées par celles de la fabrique,
//! dont tous les octets sont vérifiés) et les étapes manquantes, et se sert de la fabrique pour le reste.
//!
//! Pas pris en charge : `City` (la fabrique l'appelle « City::Instance », et l'hôte n'envoie sa loyauté
//! qu'avec `loyaute`) et `AI::CityBuild`, qui naît et meurt avec sa ville. Les autres archives ont
//! la durée de la partie ou d'un joueur.
//!
//! **Tout ou rien.** L'entrée du gestionnaire dans sa table virtuelle est remplacée. Si tous les objets
//! d'un seul côté de l'instantané sont pris en charge, ils sont retirés et créés *avant* l'appel au
//! gestionnaire d'origine, qui n'en voit plus aucun et applique le reste. Sinon, ou si une étape échoue,
//! le gestionnaire voit l'objet et demande le rechargement, comme sans ce module. De même pour un objet
//! encore d'un seul côté après `MAX_SUITE` réparations de suite.
//!
//! Ordre : retraits (arbres, opérations, contrats, unités, formations, quartiers, tronçons,
//! modificateurs ; les derniers numéros d'abord, pour défaire le compteur et la liste des places libres du
//! conteneur dans l'ordre inverse), puis créations (unités, formations, quartiers, tronçons, contrats,
//! opérations, arbres, modificateurs, dont le propriétaire doit exister ; dans l'ordre des numéros, donc
//! celui où l'hôte les a créés). Un contrat en trop peut encore être tenu par un arbre qui reste : il
//! n'est que désinscrit avant le gestionnaire d'origine, dont les deltas le lâchent, et détruit après.
//! Deux IA qui divergent signent souvent deux contrats de sous-types différents sous le même numéro, le
//! seul que connaît la liste du joueur : celui de l'hôte y prend la place du contrat en trop.
//!
//! **Modificateurs renumérotés.** À un client qui a le niveau de synchro, l'hôte envoie les modificateurs
//! qui diffèrent en données de création (`reparation_synchro`). Tous sont détruits après les retraits, en
//! même temps que ceux qu'un propriétaire retiré a emportés, puis refaits sous leur numéro avec le contenu
//! de l'hôte, à leur rang parmi les créations. Le delta d'origine les referait aussi (`18094d3f0`, rappel
//! de ses variables), mais en détachant l'ancien avec le contenu du nouveau, et il échoue pour ceux qui
//! viennent d'être emportés. Ceux que ces étapes font naître d'elles-mêmes sont retirés.
//!
//! Le client seulement, et seulement si l'hôte a une version de BGE qui compare la loyauté des villes
//! (`synchro_commune`) ; les autres joueurs ne comptent pas. Pas un correctif POL : il ne change que la
//! façon dont le client répare ce qui a déjà divergé.

use crate::pe::{find_pattern, pattern, Image};
use crate::{exe, log, motifs, win};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

// ------------------------------------------------------------------ exe

/// Gestionnaire de l'instantané : `mov [rsp+10h],rdx ; mov [rsp+8],rcx ; … ; mov byte [rcx+3bh],0 ;
/// mov edx,[rcx+8] ; mov r14,rcx ; mov rcx,[parties réseau]`, puis `call` la recherche de la sienne.
const HANDLER: &str = "48 89 54 24 10 48 89 4C 24 08 55 53 41 56 48 8D AC 24 ?? ?? ?? ?? 48 81 EC ?? ?? ?? ?? \
                       48 8B DA C6 41 3B 00 8B 51 08 4C 8B F1 48 8B 0D ?? ?? ?? ?? E8";
const HANDLER_NET: usize = 0x2d;
const HANDLER_FIND: usize = 0x31;
/// Branche « already exists on client » : flux sur les données de création (constructeur, écriture,
/// retour au début), relecture, destructeur.
const FLUX: &str = "48 8D 4D ?? E8 ?? ?? ?? ?? 45 8B 44 24 18 48 8D 4D ?? 49 8B 54 24 08 E8 ?? ?? ?? ?? \
                    33 D2 48 8D 4D ?? E8 ?? ?? ?? ?? 48 8B 4F 08 48 8D 55 ?? E8 ?? ?? ?? ?? 48 8D 4D ?? E8";
const FLUX_CALLS: [usize; 4] = [4, 23, 34, 56];
/// `mov rcx,[fabrique] ; lea rdx,[rsp+..] ; call connaît ; test al,al ; jz`.
const FACTORY: &str = "48 8B 0D ?? ?? ?? ?? 48 8D 54 24 ?? E8 ?? ?? ?? ?? 84 C0 74 ?? 48 8B 07 48 8D 95";
const FACTORY_DISP: usize = 3;
/// Entrée « est l'hôte » de la table virtuelle de la partie réseau.
const NET_IS_HOST: usize = 0x1c0;
/// Le flux tient en 0x30 octets.
const FLUX_SIZE: usize = 0x100;

/// En adresses relatives.
#[derive(Debug, PartialEq)]
pub struct Sites {
    pub handler: u32,
    pub slot: u32,
    pub net: u32,
    pub net_find: u32,
    pub flux: [u32; 4],
    pub factory: u32,
}

pub fn locate(img: &Image) -> Result<Sites, String> {
    let text = img.section(".text").ok_or(".text not found")?;
    let code = img.data(&text);
    let one = |p: &str, what: &str| -> Result<u32, String> {
        match find_pattern(code, &pattern(p))[..] {
            [h] => Ok(text.rva + h as u32),
            ref hits => Err(format!("{what}: {} matches instead of 1", hits.len())),
        }
    };
    // Adresse désignée par le disp32 en `at`, dernier champ de son instruction.
    let rip = |at: u32| -> Result<u32, String> {
        let b = img.at(at, 4).ok_or("unreadable disp32")?;
        Ok((at as i64 + 4 + i32::from_le_bytes(b.try_into().unwrap()) as i64) as u32)
    };
    let handler = one(HANDLER, "snapshot handler")?;
    let slots = img.pointers_to(".rdata", handler);
    let [slot] = slots[..] else { return Err(format!("snapshot handler: {} table entries instead of 1", slots.len())) };
    let h = one(FLUX, "creation data stream")?;
    let mut flux = [0; 4];
    for (f, o) in flux.iter_mut().zip(FLUX_CALLS) {
        *f = img.rel32_target(h + o as u32).ok_or("unreadable stream call")?;
    }
    Ok(Sites {
        handler,
        slot,
        net: rip(handler + HANDLER_NET as u32)?,
        net_find: img.rel32_target(handler + HANDLER_FIND as u32).ok_or("unreadable network game call")?,
        flux,
        factory: rip(one(FACTORY, "archive factory")? + FACTORY_DISP as u32)?,
    })
}

// ------------------------------------------------------------------ GameCore

// Fonctions de la fabrique, en entier : seuls leurs rel32 et leurs adresses relatives sont libres.
const TREE_CREATE: &str = "48 89 5C 24 10 48 89 74 24 18 57 48 83 EC 20 48 8B 01 48 8B F2 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? \
     8B 54 24 34 48 8B B8 A8 06 00 00 48 8D 8F 50 03 00 00 E8 ?? ?? ?? ?? 48 8B D8 48 85 C0 74 2D 48 8B D6 48 8B C8 E8 ?? ?? ?? ?? \
     48 8B CB 48 89 BB 28 02 00 00 E8 ?? ?? ?? ?? 48 8B C3 48 8B 5C 24 38 48 8B 74 24 40 48 83 C4 20 5F C3";
const TREE_DESTROY: &str = "48 83 EC 28 48 8B 01 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 A8 06 00 00 48 81 C1 50 03 00 00 \
     83 FA FF 74 47 4C 8B 11 48 8B 41 08 49 2B C2 44 0F B7 CA 45 8B C1 48 C1 F8 03 41 C1 E8 03 44 3B C0 73 29 42 8D 04 C5 00 00 00 00 \
     44 2B C8 41 8B C0 4F 8B 04 C2 4F 8D 0C 49 4B 83 3C C8 00 74 0C E8 ?? ?? ?? ?? B0 01 48 83 C4 28 C3";
const OPERATION_CREATE: &str = "48 89 5C 24 10 57 48 83 EC 20 48 8B 01 48 8B FA 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 80 06 00 00 \
     48 81 C1 B8 01 00 00 E8 ?? ?? ?? ?? 48 8B D8 48 85 C0 74 21 48 8B D7 48 8B C8 E8 ?? ?? ?? ?? 48 8B CB E8 ?? ?? ?? ?? 48 8B C3";
const OPERATION_DESTROY: &str = "48 83 EC 28 48 8B 01 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 80 06 00 00 48 81 C1 B8 01 00 00 \
     83 FA FF 74 47 4C 8B 11 48 8B 41 08 49 2B C2 44 0F B7 CA 45 8B C1 48 C1 F8 03 41 C1 E8 03 44 3B C0 73 29 42 8D 04 C5 00 00 00 00 \
     44 2B C8 41 8B C0 4F 8B 04 C2 4F 8D 0C 49 4B 83 3C C8 00 74 0C E8 ?? ?? ?? ?? B0 01 48 83 C4 28 C3";
const CONTRACT_CREATE: &str = "48 89 6C 24 18 48 89 74 24 20 57 48 83 EC 20 48 8B 01 48 8B F2 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 48 8B 0D ?? ?? ?? ?? \
     48 8B E8 48 8B 89 50 02 00 00 48 81 C1 68 01 00 00 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B C8 C1 EA 10 E8 ?? ?? ?? ?? 48 8B F8 48 85 C0 74 39 \
     48 8B D6 48 89 5C 24 38 48 8D 48 08 E8 ?? ?? ?? ?? 48 8B 8D B0 06 00 00 48 8B D7 E8 ?? ?? ?? ?? 48 8B 5C 24 38 48 8D 47 08";
const CONTRACT_DESTROY: &str = "48 83 EC 28 48 8B 01 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 0F B7 54 24 34 48 8B 88 B0 06 00 00 E8 ?? ?? ?? ?? \
     48 85 C0 74 0E 4C 8B 00 BA 01 00 00 00 48 8B C8 41 FF 10 B0 01 48 83 C4 28 C3";
const FORMATION_CREATE: &str = "48 89 5C 24 10 57 48 83 EC 20 48 8B 01 48 8B FA 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 28 07 00 00 \
     E8 ?? ?? ?? ?? 48 8B D8 48 85 C0 74 21 48 8B D7 48 8B C8 E8 ?? ?? ?? ?? 48 8B CB E8 ?? ?? ?? ?? 48 8B C3";
const FORMATION_DESTROY: &str = "40 53 48 83 EC 20 48 8B 01 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 98 28 07 00 00 48 8B CB E8 ?? ?? ?? ?? \
     48 85 C0 74 13 48 8B D0 48 8B CB E8 ?? ?? ?? ?? B0 01 48 83 C4 20 5B C3";
const UNIT_CREATE: &str = "48 89 74 24 18 57 48 83 EC 20 48 8B 01 48 8B F2 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 C8 06 00 00 \
     E8 ?? ?? ?? ?? 48 8B F8 48 85 C0 74 35 48 8B D6 48 89 5C 24 38 48 8D 48 08 E8 ?? ?? ?? ?? 48 8B CF E8 ?? ?? ?? ?? 48 8B CF E8 ?? ?? ?? ??";
const UNIT_DESTROY: &str = "40 53 48 83 EC 20 48 8B 01 48 89 44 24 30 E8 ?? ?? ?? ?? 48 8D 4C 24 30 E8 ?? ?? ?? ?? 48 8B D8 48 85 C0 74 67 \
     48 89 7C 24 38 8B 3D ?? ?? ?? ?? E8 ?? ?? ?? ?? 4C 8B 40 08 48 8B 48 10 48 B8 39 8E E3 38 8E E3 38 0E 49 2B C8 48 F7 E9 48 C1 FA 04 \
     48 8B C2 48 C1 E8 3F 48 03 D0 3B FA 73 0E 48 8D 0C FF 48 C1 E1 05 4A 8B 0C 01 EB 02 33 C9 48 8B 01 41 83 C9 FF 45 33 C0 48 8B D3 FF 50 60";
const DISTRICT_CREATE: &str = "48 89 5C 24 10 57 48 83 EC 20 48 8B 01 48 8B FA 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 48 8B 88 E8 06 00 \
     00 E8 ?? ?? ?? ?? 48 8B D8 48 85 C0 74 21 48 8B D7 48 8B C8 E8 ?? ?? ?? ?? 48 8B CB E8 ?? ?? ?? ?? 48 8B C3 48 8B 5C \
     24 38 48 83 C4 20 5F C3";
const DISTRICT_DESTROY: &str = "40 53 48 83 EC 20 48 8B 01 0F BF C8 48 89 44 24 30 E8 ?? ?? ?? ?? 48 8D 4C 24 30 48 8B 98 E8 06 00 00 E8 ?? ?? ?? ?? \
     48 85 C0 74 13 48 8B D0 48 8B CB E8 ?? ?? ?? ?? B0 01 48 83 C4 20 5B C3";
const ROUTE_CREATE: &str = "48 89 5C 24 08 48 89 74 24 10 57 48 83 EC 20 8B 1D ?? ?? ?? ?? 48 8B FA 48 8B F1 E8 ?? ?? ?? ?? 4C 8B 48 08 4C 8B 40 \
     10 48 B8 39 8E E3 38 8E E3 38 0E 4D 2B C1 49 F7 E8 48 C1 FA 04 48 8B C2 48 C1 E8 3F 48 03 D0 3B DA 73 0E 48 8D 0C DB \
     48 C1 E1 05 4A 8B 0C 09 EB 02 33 C9 48 81 C1 C0 00 00 00 4C 8B C7 48 8B D6 48 8B 5C 24 30 48 8B 74 24 38 48 83 C4 20 \
     5F E9 ?? ?? ?? ??";
const ROUTE_DESTROY: &str = "48 89 5C 24 08 57 48 83 EC 20 8B 1D ?? ?? ?? ?? 48 8B F9 E8 ?? ?? ?? ?? 4C 8B 40 08 48 8B 50 10 48 B8 39 8E E3 38 8E \
     E3 38 0E 49 2B D0 48 F7 EA 48 C1 FA 04 48 8B C2 48 C1 E8 3F 48 03 D0 3B DA 73 0E 48 8D 0C DB 48 C1 E1 05 4A 8B 0C 01 \
     EB 02 33 C9 48 81 C1 C0 00 00 00 48 8B D7 48 8B 5C 24 30 48 83 C4 20 5F E9 ?? ?? ?? ??";
/// Début : création d'un modificateur provisoire, lecture, puis création du vrai par la fonction du jeu
/// (`180945f10`), celle du chargement d'une partie et de la réparation d'un modificateur désynchronisé.
const MODIFIER_CREATE: &str = "48 89 5C 24 08 48 89 74 24 10 55 57 41 54 41 56 41 57 48 8D AC 24 E0 FB FF FF 48 81 EC 20 05 00 00 48 8B 0D ?? ?? ?? \
     ?? 48 8B DA E8 ?? ?? ?? ?? 44 0F B6 85 60 04 00 00 48 8D 4D E0 48 8B D0 E8 ?? ?? ?? ?? 48 8B D3 48 8D 4D 28 E8 ?? ?? \
     ?? ?? BA FF FF FF FF 48 8D 4D 28 E8 ?? ?? ?? ?? 48 8B 95 70 01 00 00 48 8D 4C 24 50 48 2B 95 68 01 00 00 0F 57 C0 8B \
     B5 C8 00 00 00 45 33 E4 44 0F B6 B5 F8 00 00 00 44 0F B6 BD E0 00 00 00 48 C1 FA 04 F3 0F 7F 44 24 50 4C 89 64 24 60 \
     E8 ?? ?? ?? ?? 84 C0 74 22 4C 8B 44 24 50 4C 8D 4C 24 50 48 8B 95 70 01 00 00 48 8B 8D 68 01 00 00 E8 ?? ?? ?? ?? 48 \
     89 44 24 58 4C 8B 85 50 01 00 00 0F 57 C0 48 8B 95 48 01 00 00 F3 0F 7F 45 98 4D 85 C0 74 05 F0 41 FF 40 08 48 8D 4D \
     98 E8 ?? ?? ?? ?? 48 8B 0D ?? ?? ?? ?? E8 ?? ?? ?? ?? 48 8D 55 A8 48 8D 4D E0 48 8B 38 E8 ?? ?? ?? ?? 48 8D 55 C0 48 \
     8B D8 48 8D 4D E0 E8 ?? ?? ?? ?? 89 74 24 48 4C 8D 4D 98 44 88 74 24 40 4C 8D 85 28 01 00 00 44 88 7C 24 38 48 8D 55 \
     80 48 89 5C 24 30 48 8B CF 48 89 44 24 28 48 8D 44 24 50 48 89 44 24 20";
const MODIFIER_DESTROY: &str = "40 57 48 83 EC 20 48 8B 01 48 8B 0D ?? ?? ?? ?? 48 89 44 24 30 E8 ?? ?? ?? ?? 8B 54 24 34 4C 8B 08 4D 8B 41 60 49 8B \
     C8 49 8B 40 08 80 78 19 00 75 17 39 50 20 7D 06 48 8B 40 10 EB 06 48 8B C8 48 8B 00 80 78 19 00 74 E9 49 3B C8 74 05 \
     3B 51 20 7D 03 49 8B C8 48 89 5C 24 38 48 89 74 24 40 49 3B C8 74 48 48 8B 79 30 48 8B 71 28 48 85 FF 74 04 F0 FF 47 \
     08 48 85 F6 74 34 48 8B 06 48 8B CE FF 90 A0 00 00 00 48 8B 0D ?? ?? ?? ?? E8 ?? ?? ?? ?? 48 8B CE 48 8B 18 48 8B 06 \
     FF 50 08 8B D0 48 8B CB E8 ?? ?? ?? ?? B3 01 EB 04 33 FF 32 DB 48 85 FF 74 2A 83 CE FF 8B C6 F0 0F C1 47 08 83 E8 01 \
     75 1B 48 8B 17 48 8B CF FF 12 F0 0F C1 77 0C 83 FE 01 75 09 48 8B 17 48 8B CF FF 52 08 48 8B 74 24 40 0F B6 C3 48 8B \
     5C 24 38 48 83 C4 20 5F C3";
/// Dernière étape de la création d'un quartier : événements d'affichage (`180192ae0`).
const DISTRICT_SHOW: &str = "48 89 5C 24 10 48 89 74 24 18 57 48 83 EC 40 80 B9 F8 03 00 00 00 48 8B F9 74 07 BE 64 00 00 00 EB 59 8B 99 F0 00 00 \
     00 E8 ?? ?? ?? ?? 48 8D 97 C0 00 00 00 48 8B C8 4C 8B 00 41 FF 50 50 48 8B C8 48 8B 10 FF 52 30 0F BE 48 1C 83 F9 FF \
     74 19 E8 ?? ?? ?? ?? 8B 97 D8 00 00 00 48 8B 88 D0 06 00 00 E8 ?? ?? ?? ?? EB 02 33 C0 48 8D 88 D0 10 00 00 8B D3 E8 \
     ?? ?? ?? ?? 8B F0 E8 ?? ?? ?? ?? 48 8D 97 C0 00 00 00 48 8B C8 4C 8B 00 41 FF 50 50 48 8B C8 48 8B 10 FF 52 30 C7 44 \
     24 30 02 39 18 C3 4C 8D 87 C0 00 00 00 C7 44 24 34 00 00 00 00 48 8D 54 24 50 44 8B CE C7 44 24 20 00 00 00 00 0F BE \
     48 1C B8 03 00 00 00 66 89 44 24 52 8B 87 A0 00 00 00 66 89 4C 24 50 48 8B 4C 24 30 89 44 24 54 E8 ?? ?? ?? ?? 48 8B \
     CF E8 ?? ?? ?? ?? 48 8B 5C 24 58 B0 01 48 8B 74 24 60 48 83 C4 40 5F C3";
/// Ce vers quoi sautent la création et la destruction d'un tronçon (`180384710`, `180384850`).
const ROUTE_BUILD: &str = "48 89 5C 24 08 48 89 6C 24 10 48 89 74 24 18 48 89 7C 24 20 41 56 48 81 EC 50 02 00 00 48 8B F1 49 8B D8 48 8D 4C 24 \
     40 E8 ?? ?? ?? ?? 48 8B D3 48 8D 4C 24 40 E8 ?? ?? ?? ?? F2 0F 10 84 24 20 02 00 00 48 8D 8E F0 00 00 00 8B 84 24 28 \
     02 00 00 48 8D 54 24 30 F2 0F 11 44 24 30 F2 0F 10 84 24 40 02 00 00 89 44 24 38 8B 84 24 48 02 00 00 F2 0F 11 44 24 \
     20 89 44 24 28 E8 ?? ?? ?? ?? 48 8D 8E 18 01 00 00 48 8B E8 48 8D 54 24 20 E8 ?? ?? ?? ?? 48 8D BE A8 00 00 00 4C 8B \
     F0 48 83 7F 10 00 75 08 48 8B CF E8 ?? ?? ?? ?? 48 8B 5F 10 48 8B 0B FF 07 48 89 4F 10 48 85 DB 74 08 48 8B CB E8 ?? \
     ?? ?? ?? 48 8D 54 24 40 48 8B CB E8 ?? ?? ?? ?? 4C 8B C3 48 8D 54 24 20 48 8B CD E8 ?? ?? ?? ?? 4C 8B C3 48 8D 54 24 \
     30 49 8B CE E8 ?? ?? ?? ?? 8B 93 A0 00 00 00 48 8D 8E C8 00 00 00 4C 8B C3 E8 ?? ?? ?? ?? 48 8D 4C 24 40 E8 ?? ?? ?? \
     ?? 4C 8D 9C 24 50 02 00 00 48 8B C3 49 8B 5B 10 49 8B 6B 18 49 8B 73 20 49 8B 7B 28 49 8B E3 41 5E C3";
const ROUTE_REMOVE: &str = "48 8B 12 48 C1 EA 20 E9 ?? ?? ?? ?? CC";
/// Abonnement d'un arbre aux événements de son joueur (`180540460`).
const SUBSCRIBE: &str = "48 89 5C 24 08 57 48 83 EC 70 48 89 4C 24 20 48 8D 05 ?? ?? ?? ?? 48 89 44 24 28 48 8B F9 0F 10 44 24 20 48 8D 05 ?? ?? ?? ?? \
     48 89 44 24 30 48 8D 44 24 30 48 89 44 24 68 48 8B 81 28 02 00 00 0F 11 44 24 38 48 8B 90 30 03 00 00 48 8B 9A 98 07 00 00 FF 83 D8 01 00 00";
/// Pose le pointeur de l'unité vers les données de son type (`180067b80`).
const UNIT_TYPE: &str = "48 89 5C 24 08 57 48 83 EC 20 8B 99 C8 00 00 00 48 8B F9 E8 ?? ?? ?? ?? 8B D3 48 8B C8 E8 ?? ?? ?? ?? 48 8D 8F B8 00 00 00      48 85 C0 74 1C 48 89 87 98 00 00 00 8B 58 14 E8 ?? ?? ?? ?? 89 18 48 8B 5C 24 30 48 83 C4 20 5F C3 48 C7 87 98 00 00 00 00 00 00 00      E8 ?? ?? ?? ?? 48 8B 5C 24 30 C7 00 FF FF FF FF 48 83 C4 20 5F C3";
/// Entrée de contrôle à une place donnée (`180400200`) : la fonction de ce conteneur, les autres en
/// diffèrent par la taille de l'objet.
const ENTRY_ALLOC: &str = "48 89 5C 24 20 56 48 83 EC 20 0F B7 F2 48 8B D9 8D 56 01 E8 ?? ?? ?? ?? 4C 8B 1B 44 8B C6 41 C1 E8 03 8B D6 4B 8B 0C C3 \
     42 8D 04 C5 00 00 00 00 2B D0 48 8D 14 52 48 8B 04 D1 48 85 C0 0F 85 C2 01 00 00 44 8B 43 2C 41 83 C9 FF 48 89 6C 24 30 48 89 7C 24 38 41 8B F8 \
     4C 89 74 24 40 41 3B F0 74 2F 0F 1F 40 00 66 66 0F 1F 84 00 00 00 00 00 8B CF 44 8B CF C1 E9 03 8D 04 CD 00 00 00 00 49 8B 0C CB 2B F8 \
     48 8D 14 7F 8B 7C D1 08 3B F7 75 DF 8B D7 8B CF C1 EA 03 8D 04 D5 00 00 00 00 2B C8 49 8B 04 D3 48 8D 0C 49 4C 8D 14 C8 41 3B F8 75 19 44 3B 43 30 \
     75 0A 48 C7 43 2C FF FF FF FF EB 36 41 8B 42 08 89 43 2C EB 2D 41 8B C9 45 8B C1 41 C1 E8 03 42 8D 04 C5 00 00 00 00 2B C8 41 8B 42 08 48 8D 14 49 \
     4B 8B 0C C3 89 44 D1 08 3B 7B 30 75 04 44 89 4B 30 49 8D AA C0 00 00 00 49 89 2A";

/// Types pris en charge, dans l'ordre des créations.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Genre {
    Unite,
    Formation,
    Quartier,
    Route,
    Contrat,
    Operation,
    Arbre,
    Modificateur,
}

const GENRES: [Genre; 8] = [
    Genre::Unite,
    Genre::Formation,
    Genre::Quartier,
    Genre::Route,
    Genre::Contrat,
    Genre::Operation,
    Genre::Arbre,
    Genre::Modificateur,
];

impl Genre {
    /// Nom du type d'archive, celui de la fabrique et de l'en-tête des données de création.
    fn nom(self) -> &'static str {
        match self {
            Genre::Unite => "Unit",
            Genre::Formation => "Formation",
            Genre::Quartier => "District::Instance",
            Genre::Route => "Trade::Edge",
            Genre::Contrat => "Control::Contract",
            Genre::Operation => "AI::Operation",
            Genre::Arbre => "BehaviorTree",
            Genre::Modificateur => "DynamicModifier",
        }
    }

    /// Une archive de ce type, d'après son nom.
    pub fn est(self, nom: &str) -> bool {
        self.nom() == nom
    }

    fn de(nom: &str) -> Option<Genre> {
        GENRES.into_iter().find(|g| g.nom() == nom)
    }

    /// Rang parmi les retraits.
    fn rang_retrait(self) -> u32 {
        match self {
            Genre::Arbre => 0,
            Genre::Operation => 1,
            Genre::Contrat => 2,
            Genre::Unite => 3,
            Genre::Formation => 4,
            Genre::Quartier => 5,
            Genre::Route => 6,
            Genre::Modificateur => 7,
        }
    }

    fn motifs(self) -> (&'static str, &'static str) {
        match self {
            Genre::Unite => (UNIT_CREATE, UNIT_DESTROY),
            Genre::Formation => (FORMATION_CREATE, FORMATION_DESTROY),
            Genre::Quartier => (DISTRICT_CREATE, DISTRICT_DESTROY),
            Genre::Route => (ROUTE_CREATE, ROUTE_DESTROY),
            Genre::Contrat => (CONTRACT_CREATE, CONTRACT_DESTROY),
            Genre::Operation => (OPERATION_CREATE, OPERATION_DESTROY),
            Genre::Arbre => (TREE_CREATE, TREE_DESTROY),
            Genre::Modificateur => (MODIFIER_CREATE, MODIFIER_DESTROY),
        }
    }

    /// Fonctions appelées par la création ou la destruction, vérifiées aussi : (par la destruction,
    /// décalage de l'appel, motif).
    fn suites(self) -> &'static [(bool, usize, &'static str)] {
        match self {
            Genre::Quartier => &[(false, 0x43, DISTRICT_SHOW)],
            Genre::Route => &[(false, 0x76, ROUTE_BUILD), (true, 0x66, ROUTE_REMOVE)],
            _ => &[],
        }
    }

    /// Conteneur des objets de ce type chez un joueur : champ du joueur, décalage dans ce qu'il
    /// désigne. Les contrats sont dans une liste, pas dans un conteneur à places ; les tronçons et les
    /// modificateurs n'ont pas de joueur.
    fn conteneur(self) -> Option<(usize, usize)> {
        match self {
            Genre::Unite => Some((PLAYER_UNITS, 0x98)),
            Genre::Formation => Some((0x728, 0x08)),
            Genre::Quartier => Some((PLAYER_DISTRICTS, 0x98)),
            Genre::Contrat | Genre::Route | Genre::Modificateur => None,
            Genre::Operation => Some((0x680, 0x1b8)),
            Genre::Arbre => Some((0x6a8, 0x350)),
        }
    }
}

// Joueur, son gestionnaire de contrôle : entrées de contrôle, contrats et leur nombre.
const PLAYER_TREES: usize = 0x6a8;
const PLAYER_CONTROL: usize = 0x6b0;
const CONTROL_ENTRIES: usize = 0x110;
const CONTROL_CONTRACTS: usize = 0x170;
const CONTROL_CONTRACT_COUNT: usize = 0x180;
// Arbre : identifiant de contrôle, priorité demandée, partie contrôleur, gestionnaire du joueur.
const TREE_CONTROL_ID: usize = 0x1b0;
const TREE_PRIORITY: usize = 0x1e0;
const TREE_CONTROLLER: usize = 0x218;
const TREE_MANAGER: usize = 0x228;
// Entrée de contrôle : identifiant, deux priorités, contrôleur.
const ENTRY_ID: usize = 0x00;
const ENTRY_PRIORITIES: [usize; 2] = [0x04, 0x08];
const ENTRY_CONTROLLER: usize = 0x10;
// Opération : joueur, définitions d'équipes et leur nombre, équipes et leur nombre, arbre.
const OP_PLAYER: usize = 0x90;
const OP_DEFS: usize = 0xf0;
const OP_DEF_COUNT: usize = 0x100;
const OP_DEF_SIZE: usize = 0x30;
const OP_TEAMS: usize = 0x150;
const OP_TEAM_COUNT: usize = 0x160;
const OP_TEAM_SIZE: usize = 0x118;
const OP_TREE: usize = 0x2f8;
// Unités d'un joueur ; unité : son archive, les données de son type.
const PLAYER_UNITS: usize = 0x6c8;
const UNIT_ARCHIVE: usize = 0x08;
const UNIT_TYPE_DATA: usize = 0x98;
// Quartiers et villes d'un joueur ; quartier : son lieu, sa ville, « affiché sans sa ville » ; lieu : son
// propriétaire.
const PLAYER_DISTRICTS: usize = 0x6e8;
const PLAYER_CITIES: usize = 0x6d0;
const CITIES_POOL: usize = 0x98;
const DISTRICT_PLACE: usize = 0xc0;
const DISTRICT_CITY: usize = 0xd8;
const DISTRICT_NO_CITY: usize = 0x3f8;
const MAP_PLOT: usize = 0x50;
const PLOT_DATA: usize = 0x30;
const PLOT_OWNER: usize = 0x1c;
/// Événement « quartier retiré de la carte ».
const DISTRICT_REMOVED: usize = 0xfdf1_2323;
// Gestionnaire des modificateurs : prochain numéro, enregistré avec la partie hors de toute archive.
const MODIFIER_COUNTER: usize = 0xb0;
// Contrat : son archive, son numéro, son joueur, le nombre de ses références ; compteur commun.
const CONTRACT_ARCHIVE: usize = 0x08;
const CONTRACT_ID: usize = 0x110;
const CONTRACT_OWNER: usize = 0x140;
const CONTRACT_REFS: usize = 0x160;
const GAME_FACTORIES: usize = 0x250;
const CONTRACT_COUNTER: usize = 0x168;
// Conteneur à places : morceaux de huit places, compteur de numéros ; place {objet, suivante, précédente}.
const POOL_CHUNKS: usize = 0x00;
const POOL_CHUNKS_END: usize = 0x08;
const POOL_SERIAL: usize = 0x28;
const SLOT_SIZE: usize = 0x18;
// Fabrique : table ; nœud : création, destruction, nom, suivant.
const FACTORY_TABLE: usize = 0x10;
const FACTORY_CREATE: usize = 0x08;
const FACTORY_DESTROY: usize = 0x10;
const FACTORY_NAME: usize = 0x18;
const FACTORY_NAME_END: usize = 0x20;
const FACTORY_NEXT: usize = 0x38;
// Archive, et archives inscrites du gestionnaire (voir `relecture_sur_place`).
const AR_REGISTERED: usize = 0x48;
const AR_MGR: usize = 0x50;
const AR_TYPE: usize = 0x60;
const AR_TYPE_END: usize = 0x68;
const MGR_BUCKETS: usize = 0x18;
const MGR_BUCKET_COUNT: usize = 0x20;
const MGR_NODE_ARCHIVE: usize = 0x08;
const MGR_NODE_NEXT: usize = 0x10;
const MGR_REGISTER: usize = 0x00;
const MGR_UNREGISTER: usize = 0x08;
// Instantané : archives absentes chez l'hôte (nœud {clé, …, suivant}), données de création (nœud {clé,
// octets, …, taille, suivant}), drapeaux des essais du jeu.
const SNAP_DELETES: usize = 0x68;
const SNAP_CREATES: usize = 0x90;
const SNAP_NEXT: usize = 0x20;
const SNAP_DATA: usize = 0x08;
const SNAP_DATA_SIZE: usize = 0x18;
const SNAP_UNIT_TEST: usize = 0x128;
const SNAP_TEST_SYNC: usize = 0x129;

/// Au-delà, le rechargement complet est plus sûr.
const MAX_OBJETS: usize = 64;
/// Réparations de suite d'un même objet avant de laisser le rechargement se faire.
const MAX_SUITE: u32 = 3;
const MAX_SEAUX: u32 = 1 << 20;

type Fn1 = unsafe extern "system-unwind" fn(usize) -> usize;
type Fn2 = unsafe extern "system-unwind" fn(usize, usize) -> usize;
type FnU32 = unsafe extern "system-unwind" fn(usize, u32) -> usize;
type FnEcrire = unsafe extern "system-unwind" fn(usize, usize, u32) -> usize;
type FnJoueur = unsafe extern "system-unwind" fn(i32) -> usize;
type FnBool = unsafe extern "system-unwind" fn(usize) -> u8;
type Fn0 = unsafe extern "system-unwind" fn() -> usize;
type FnCle = unsafe extern "system-unwind" fn(usize, u64);
type FnEvenement = unsafe extern "system-unwind" fn(usize, usize, usize, u32, u32) -> u32;

static HANDLER_FN: AtomicUsize = AtomicUsize::new(0);
static NET: AtomicUsize = AtomicUsize::new(0);
static NET_FIND: AtomicUsize = AtomicUsize::new(0);
static FACTORY_PTR: AtomicUsize = AtomicUsize::new(0);
static FLUX_FNS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
/// Le réglage ; le détour reste posé sans lui, pour `loyaute`.
static ACTIVE: AtomicBool = AtomicBool::new(false);
static LOGS: AtomicU32 = AtomicU32::new(0);
const MAX_LOGS: u32 = 1000;

fn log_limited(msg: &str) {
    if LOGS.fetch_add(1, Ordering::Relaxed) < MAX_LOGS {
        log(&format!("in-place creation: {msg}"));
    }
}

/// Le réglage `creation_sur_place` (dernière occurrence ; `on` par défaut).
pub fn enabled(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("creation_sur_place=")).last().map(str::trim) != Some("off")
}

unsafe fn rd<T: Copy>(at: usize) -> T {
    exe::rd::<T>(at)
}

unsafe fn wr<T: Copy>(at: usize, v: T) {
    std::ptr::write_unaligned(at as *mut T, v)
}

unsafe fn vfn<F: Copy>(obj: usize, slot: usize) -> F {
    fonction(rd::<usize>(rd::<usize>(obj) + slot))
}

unsafe fn fonction<F: Copy>(at: usize) -> F {
    std::mem::transmute_copy::<usize, F>(&at)
}

// ------------------------------------------------------------------ clés et données

/// Clé d'archive : joueur (16 bits), type (16 bits), numéro de l'objet (32 bits).
fn joueur(cle: u64) -> i32 {
    cle as u16 as i16 as i32
}

fn numero(cle: u64) -> u32 {
    (cle >> 32) as u32
}

/// Numéro d'un contrat dans sa clé, suivi de son sous-type.
fn numero_contrat(cle: u64) -> u32 {
    numero(cle) & 0xffff
}

/// Nom du type dans l'en-tête de données de création : clé, priorité (un octet), longueur (u32), nom.
fn type_des_donnees(d: &[u8], cle: u64) -> Option<&str> {
    if u64::from_le_bytes(d.get(..8)?.try_into().ok()?) != cle {
        return None;
    }
    let n = u32::from_le_bytes(d.get(9..13)?.try_into().ok()?) as usize;
    if n > 128 {
        return None;
    }
    std::str::from_utf8(d.get(13..13 + n)?).ok().map(|s| s.trim_end_matches('\0'))
}

/// Texte {début, fin}.
unsafe fn texte(debut: usize, fin: usize) -> Option<String> {
    if debut == 0 || fin <= debut || fin - debut > 128 {
        return None;
    }
    let b = std::slice::from_raw_parts(debut as *const u8, fin - debut);
    Some(String::from_utf8_lossy(b).trim_end_matches('\0').to_string())
}

/// Nœuds d'une table de hachage du jeu : seaux en `[table]`, leur nombre (u32) en `[table+8]`, chaque
/// nœud donnant le suivant en `next`.
unsafe fn noeuds(table: usize, next: usize) -> Vec<usize> {
    let (seaux, n) = (rd::<usize>(table), rd::<u32>(table + 8));
    let mut out = Vec::new();
    if seaux == 0 || n > MAX_SEAUX {
        return out;
    }
    for k in 0..n as usize {
        let mut node = rd::<usize>(seaux + 8 * k);
        while node != 0 {
            out.push(node);
            node = rd::<usize>(node + next);
        }
    }
    out
}

/// L'archive inscrite sous `cle` dans le gestionnaire.
unsafe fn inscrite(mgr: usize, cle: u64) -> Option<usize> {
    let (seaux, n) = (rd::<usize>(mgr + MGR_BUCKETS), rd::<u32>(mgr + MGR_BUCKET_COUNT));
    if seaux == 0 || n == 0 {
        return None;
    }
    let mut node = rd::<usize>(seaux + ((cle as u32) % n) as usize * 8);
    while node != 0 {
        if rd::<u64>(node) == cle {
            return Some(rd::<usize>(node + MGR_NODE_ARCHIVE));
        }
        node = rd::<usize>(node + MGR_NODE_NEXT);
    }
    None
}

// ------------------------------------------------------------------ conteneurs

/// L'objet à la place de `id`, 0 si elle est libre ou au-delà du conteneur.
unsafe fn objet(pool: usize, id: u32) -> usize {
    let chunks = rd::<usize>(pool + POOL_CHUNKS);
    let n = (rd::<usize>(pool + POOL_CHUNKS_END) - chunks) / 8;
    let place = (id & 0xffff) as usize;
    if chunks == 0 || place / 8 >= n {
        return 0;
    }
    rd::<usize>(rd::<usize>(chunks + place / 8 * 8) + place % 8 * SLOT_SIZE)
}

/// Le compteur suit l'objet créé, comme si le client l'avait créé lui-même.
unsafe fn compteur_creation(pool: usize, id: u32) {
    let s = rd::<u32>(pool + POOL_SERIAL);
    wr::<u32>(pool + POOL_SERIAL, s.max(id & 0xffff_0000));
}

/// Compteur des modificateurs, qui donne le prochain numéro : créer l'un d'eux le pousse au-delà.
fn compteur_apres_creation(compteur: u32, id: u32) -> u32 {
    compteur.max(id.saturating_add(1))
}

/// Retirer les derniers créés défait leurs numéros.
fn compteur_apres_retraits(mut compteur: u32, retires: &[u32]) -> u32 {
    while compteur > 0 && retires.contains(&(compteur - 1)) {
        compteur -= 1;
    }
    compteur
}

/// Retirer le dernier objet créé défait son numéro.
unsafe fn compteur_retrait(pool: usize, id: u32) {
    let s = rd::<u32>(pool + POOL_SERIAL);
    if s != 0 && s == id & 0xffff_0000 {
        wr::<u32>(pool + POOL_SERIAL, s - 0x1_0000);
    }
}

// ------------------------------------------------------------------ pièces de GameCore

#[derive(Clone, Copy)]
struct Fabrique {
    creer: usize,
    detruire: usize,
}

struct Outils {
    fabrique: HashMap<Genre, Fabrique>,
    joueur: usize,
    lire: usize,
    unite: Unites,
    arbre: Arbres,
    operation_place: usize,
    contrat: Contrats,
    quartier: Quartiers,
    modificateur: Modificateurs,
}

struct Unites {
    place: usize,
    typer: usize,
    inscrire: usize,
    afficher: usize,
}

struct Arbres {
    place: usize,
    liens: usize,
    abonner: usize,
    entree: usize,
}

struct Contrats {
    partie: usize,
    variable: usize,
    neuf: usize,
    ajouter: usize,
}

struct Quartiers {
    place: usize,
    afficher: usize,
    carte: usize,
    evenement: usize,
}

struct Modificateurs {
    partie: usize,
    systeme: usize,
    cle: usize,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut usize) -> i32;
}
const FROM_ADDRESS: u32 = 4;
const UNCHANGED_REFCOUNT: u32 = 2;

/// Cherchées une fois par GameCore chargé.
const CHERCHES: [(&str, &str); 3] = [("tree subscription", SUBSCRIBE), ("control entry", ENTRY_ALLOC), ("unit type", UNIT_TYPE)];
/// (module, adresses de `CHERCHES`).
static CHERCHEES: Mutex<(usize, [usize; 3])> = Mutex::new((0, [0; 3]));

unsafe fn module_de(at: usize) -> Option<usize> {
    let mut m = 0usize;
    (at != 0 && GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, at as *const u16, &mut m) != 0 && m != 0).then_some(m)
}

unsafe fn cherchees(module: usize) -> Result<[usize; 3], String> {
    let mut c = CHERCHEES.lock().unwrap_or_else(|e| e.into_inner());
    // Un autre GameCore a pu être chargé à la même adresse.
    if c.0 != module || CHERCHES.iter().zip(c.1).any(|((_, m), at)| !motifs::correspond(at, &motifs::motif(m))) {
        let mut la = [0; 3];
        for (at, (nom, m)) in la.iter_mut().zip(CHERCHES) {
            match motifs::chercher(module, &motifs::motif(m))[..] {
                [h] => *at = h,
                ref hits => return Err(format!("{nom}: {} matches instead of 1", hits.len())),
            }
        }
        *c = (module, la);
    }
    Ok(c.1)
}

/// Ce que la fabrique a pour ce type.
unsafe fn dans_la_fabrique(fabrique: usize, nom: &str) -> Option<Fabrique> {
    noeuds(fabrique + FACTORY_TABLE, FACTORY_NEXT)
        .into_iter()
        .find(|&n| texte(rd::<usize>(n + FACTORY_NAME), rd::<usize>(n + FACTORY_NAME_END)).as_deref() == Some(nom))
        .map(|n| Fabrique { creer: rd::<usize>(n + FACTORY_CREATE), detruire: rd::<usize>(n + FACTORY_DESTROY) })
}

/// Les pièces, si la fabrique en service est bien celle attendue pour tous nos types.
unsafe fn outils() -> Result<Outils, String> {
    let f = rd::<usize>(FACTORY_PTR.load(Ordering::Relaxed));
    if f == 0 {
        return Err("no archive factory".into());
    }
    let mut fabrique = HashMap::new();
    let mut module = 0;
    for g in GENRES {
        let e = dans_la_fabrique(f, g.nom()).ok_or_else(|| format!("{} not in the archive factory", g.nom()))?;
        let m = module_de(e.creer)
            .filter(|&m| module_de(e.detruire) == Some(m) && (module == 0 || module == m))
            .ok_or_else(|| format!("{}: functions of another module", g.nom()))?;
        module = m;
        let (mc, md) = g.motifs();
        if !motifs::correspond(e.creer, &motifs::motif(mc)) || !motifs::correspond(e.detruire, &motifs::motif(md)) {
            return Err(format!("{}: unexpected bytes", g.nom()));
        }
        for &(detruire, o, m) in g.suites() {
            let f = motifs::cible_rel32(if detruire { e.detruire } else { e.creer } + o);
            if module_de(f) != Some(module) || !motifs::correspond(f, &motifs::motif(m)) {
                return Err(format!("{}: unexpected bytes in a called function", g.nom()));
            }
        }
        fabrique.insert(g, e);
    }
    Ok(pieces(fabrique, cherchees(module)?))
}

/// Les fonctions appelées par celles de la fabrique, dont les octets sont vérifiés.
unsafe fn pieces(fabrique: HashMap<Genre, Fabrique>, [abonner, entree, typer]: [usize; 3]) -> Outils {
    let appel = |g: Genre, o: usize| motifs::cible_rel32(fabrique[&g].creer + o);
    let globale = |g: Genre, o: usize| {
        let at = fabrique[&g].creer + o;
        (at as i64 + 4 + rd::<i32>(at) as i64) as usize
    };
    let afficher = appel(Genre::Quartier, 0x43);
    Outils {
        joueur: appel(Genre::Arbre, 0x1d),
        lire: appel(Genre::Arbre, 0x47),
        unite: Unites {
            place: appel(Genre::Unite, 0x28),
            typer,
            inscrire: appel(Genre::Unite, 0x49),
            afficher: appel(Genre::Unite, 0x51),
        },
        arbre: Arbres { place: appel(Genre::Arbre, 0x34), liens: appel(Genre::Arbre, 0x56), abonner, entree },
        operation_place: appel(Genre::Operation, 0x2f),
        contrat: Contrats {
            partie: globale(Genre::Contrat, 0x25),
            variable: appel(Genre::Contrat, 0x3a),
            neuf: appel(Genre::Contrat, 0x49),
            ajouter: appel(Genre::Contrat, 0x71),
        },
        quartier: Quartiers {
            place: appel(Genre::Quartier, 0x28),
            afficher,
            carte: motifs::cible_rel32(afficher + 0x28),
            evenement: motifs::cible_rel32(afficher + 0xe3),
        },
        modificateur: Modificateurs {
            partie: globale(Genre::Modificateur, 0x24),
            systeme: appel(Genre::Modificateur, 0x2b),
            cle: appel(Genre::Modificateur, 0x59),
        },
        fabrique,
    }
}

// ------------------------------------------------------------------ flux

/// Flux du jeu sur des octets reçus, détruit à la fin.
struct Flux {
    mem: Box<[u64; FLUX_SIZE / 8]>,
}

impl Flux {
    unsafe fn sur(donnees: usize, taille: u32) -> Flux {
        let mut f = Flux { mem: Box::new([0; FLUX_SIZE / 8]) };
        let s = f.ptr();
        fonction::<Fn1>(FLUX_FNS[0].load(Ordering::Relaxed))(s);
        fonction::<FnEcrire>(FLUX_FNS[1].load(Ordering::Relaxed))(s, donnees, taille);
        fonction::<FnU32>(FLUX_FNS[2].load(Ordering::Relaxed))(s, 0);
        f
    }

    fn ptr(&mut self) -> usize {
        self.mem.as_mut_ptr() as usize
    }
}

impl Drop for Flux {
    fn drop(&mut self) {
        let s = self.ptr();
        unsafe {
            fonction::<Fn1>(FLUX_FNS[3].load(Ordering::Relaxed))(s);
        }
    }
}

// ------------------------------------------------------------------ contrats d'un joueur

/// Tableau et nombre.
unsafe fn contrats(controle: usize) -> (usize, usize) {
    (rd::<usize>(controle + CONTROL_CONTRACTS), rd::<u32>(controle + CONTROL_CONTRACT_COUNT) as usize)
}

unsafe fn contrat(controle: usize, id: u32) -> Option<usize> {
    let (t, n) = contrats(controle);
    (0..n).map(|i| rd::<usize>(t + 8 * i)).find(|&c| c != 0 && rd::<u32>(c + CONTRACT_ID) == id)
}

/// La liste est toujours dans l'ordre des numéros : le contrat ajouté à la fin prend sa place.
unsafe fn ranger_dernier_contrat(controle: usize) {
    let (t, n) = contrats(controle);
    for i in (1..n).rev() {
        let (a, b) = (rd::<usize>(t + 8 * (i - 1)), rd::<usize>(t + 8 * i));
        if a == 0 || b == 0 || rd::<i32>(a + CONTRACT_ID) <= rd::<i32>(b + CONTRACT_ID) {
            break;
        }
        wr::<usize>(t + 8 * (i - 1), b);
        wr::<usize>(t + 8 * i, a);
    }
}

/// Retire ce contrat de la liste, sans le détruire. Faux s'il n'y est pas.
unsafe fn oter_contrat(controle: usize, c: usize) -> bool {
    let (t, n) = contrats(controle);
    let Some(i) = (0..n).find(|&i| rd::<usize>(t + 8 * i) == c) else { return false };
    for j in i + 1..n {
        wr::<usize>(t + 8 * (j - 1), rd::<usize>(t + 8 * j));
    }
    wr::<u32>(controle + CONTROL_CONTRACT_COUNT, n as u32 - 1);
    true
}

/// Son destructeur retire de la liste de son joueur le premier contrat qui a son numéro, peut-être un
/// autre : sans joueur, il n'y touche pas.
unsafe fn detruire_contrat(controle: usize, c: usize) {
    oter_contrat(controle, c);
    wr::<i32>(c + CONTRACT_OWNER, -1);
    vfn::<FnU32>(c, 0)(c, 1);
}

// ------------------------------------------------------------------ créations et retraits

#[derive(Clone, Copy, Debug, PartialEq)]
struct Objet {
    genre: Genre,
    cle: u64,
    donnees: usize,
    taille: u32,
}

impl Objet {
    fn nom(&self) -> String {
        format!("{} {}-{:x}", self.genre.nom(), joueur(self.cle), numero(self.cle))
    }
}

/// Ce qui reste à faire après le gestionnaire d'origine.
#[derive(Default)]
struct Suite {
    arbres: Vec<u64>,
    operations: Vec<u64>,
    quartiers: Vec<u64>,
    contrats: Vec<(u64, usize)>,
    /// Ceux qu'un contrat créé a remplacés dans la liste du joueur.
    ecartes: HashSet<usize>,
}

struct Chantier<'a> {
    o: &'a Outils,
    mgr: usize,
}

impl Chantier<'_> {
    unsafe fn joueur(&self, cle: u64) -> Result<usize, String> {
        let j = joueur(cle);
        if !(0..64).contains(&j) {
            return Err(format!("player {j}"));
        }
        match fonction::<FnJoueur>(self.o.joueur)(j) {
            0 => Err(format!("no player {j}")),
            p => Ok(p),
        }
    }

    /// Champ du joueur, qui doit être posé.
    unsafe fn champ(&self, cle: u64, champ: usize) -> Result<usize, String> {
        match rd::<usize>(self.joueur(cle)? + champ) {
            0 => Err(format!("player field {champ:#x} empty")),
            p => Ok(p),
        }
    }

    unsafe fn conteneur(&self, g: Genre, cle: u64) -> Result<Option<usize>, String> {
        match g.conteneur() {
            Some((champ, o)) => Ok(Some(self.champ(cle, champ)? + o)),
            None => Ok(None),
        }
    }

    unsafe fn detruire(&self, g: Genre, cle: u64) {
        fonction::<FnBool>(self.o.fabrique[&g].detruire)(&cle as *const u64 as usize);
    }

    unsafe fn retirer(&self, x: &Objet, suite: &mut Suite) -> Result<(), String> {
        let id = numero(x.cle);
        let pool = self.conteneur(x.genre, x.cle)?;
        // Un retrait précédent a pu l'emporter (le contrat d'un arbre, la formation d'une unité).
        if let Some(archive) = inscrite(self.mgr, x.cle) {
            self.retirer_archive(x, archive, suite)?;
        }
        if let Some(p) = pool {
            if objet(p, id) == 0 {
                compteur_retrait(p, id);
            }
        }
        Ok(())
    }

    unsafe fn retirer_archive(&self, x: &Objet, archive: usize, suite: &mut Suite) -> Result<(), String> {
        match x.genre {
            Genre::Contrat => {
                let g = rd::<usize>(archive + AR_MGR);
                if g == 0 {
                    return Err("archive without manager".into());
                }
                vfn::<Fn2>(g, MGR_UNREGISTER)(g, archive);
                wr::<u8>(archive + AR_REGISTERED, 0);
                // Une référence de plus : il ne meurt pas avant `terminer`.
                let refs = archive - CONTRACT_ARCHIVE + CONTRACT_REFS;
                wr::<i32>(refs, rd::<i32>(refs) + 1);
                suite.contrats.push((x.cle, archive - CONTRACT_ARCHIVE));
            }
            Genre::Arbre => {
                let entrees = self.champ(x.cle, PLAYER_CONTROL)? + CONTROL_ENTRIES;
                let cid = rd::<u32>(archive + TREE_CONTROL_ID);
                let a_lui = cid != u32::MAX && {
                    let e = objet(entrees, cid);
                    e != 0 && rd::<u32>(e + ENTRY_ID) == cid && rd::<usize>(e + ENTRY_CONTROLLER) == archive + TREE_CONTROLLER
                };
                self.detruire(x.genre, x.cle);
                if a_lui && objet(entrees, cid) == 0 {
                    compteur_retrait(entrees, cid);
                }
            }
            Genre::Operation => {
                // Son destructeur marque son arbre à détruire ; s'il reste, c'est que l'hôte l'a encore.
                wr::<u32>(archive + OP_TREE, u32::MAX);
                if rd::<usize>(archive + OP_PLAYER) == 0 {
                    wr::<usize>(archive + OP_PLAYER, self.joueur(x.cle)?);
                }
                self.detruire(x.genre, x.cle);
            }
            Genre::Quartier => {
                // La destruction de la fabrique le laisserait affiché.
                fonction::<FnEvenement>(self.o.quartier.evenement)(
                    DISTRICT_REMOVED,
                    &x.cle as *const u64 as usize,
                    archive + DISTRICT_PLACE,
                    0,
                    0,
                );
                self.detruire(x.genre, x.cle);
            }
            Genre::Unite | Genre::Formation | Genre::Route | Genre::Modificateur => self.detruire(x.genre, x.cle),
        }
        if inscrite(self.mgr, x.cle).is_some() {
            return Err("still registered after its removal".into());
        }
        Ok(())
    }

    unsafe fn creer(&self, x: &Objet, suite: &mut Suite) -> Result<(), String> {
        let id = numero(x.cle);
        let pool = self.conteneur(x.genre, x.cle)?;
        if inscrite(self.mgr, x.cle).is_some() {
            return Err("already registered".into());
        }
        if pool.is_some_and(|p| objet(p, id) != 0) {
            return Err("its slot is taken".into());
        }
        let mut flux = Flux::sur(x.donnees, x.taille);
        let archive = match (x.genre, pool) {
            (Genre::Arbre, Some(p)) => self.creer_arbre(x, p, &mut flux)?,
            (Genre::Operation, Some(p)) => self.creer_operation(x, p, &mut flux)?,
            (Genre::Contrat, _) => self.creer_contrat(x, &mut flux, suite)?,
            (Genre::Unite, _) => self.creer_unite(x, &mut flux)?,
            (Genre::Quartier, _) => self.creer_quartier(x, &mut flux)?,
            (Genre::Route, _) => {
                let a = self.par_la_fabrique(x, &mut flux)?;
                // Le chargement d'une partie lui donne sa clé ; la fabrique l'oublie.
                fonction::<FnCle>(self.o.modificateur.cle)(a, x.cle);
                a
            }
            (Genre::Modificateur, _) => {
                let compteur = self.compteur_modificateurs()?;
                let a = self.par_la_fabrique(x, &mut flux)?;
                wr::<u32>(compteur, compteur_apres_creation(rd::<u32>(compteur), id));
                a
            }
            _ => self.par_la_fabrique(x, &mut flux)?,
        };
        if inscrite(self.mgr, x.cle) != Some(archive) {
            self.detruire(x.genre, x.cle);
            return Err("not registered after its creation".into());
        }
        if let Some(p) = pool {
            compteur_creation(p, id);
        }
        Ok(())
    }

    unsafe fn par_la_fabrique(&self, x: &Objet, flux: &mut Flux) -> Result<usize, String> {
        non_nul(fonction::<Fn2>(self.o.fabrique[&x.genre].creer)(&x.cle as *const u64 as usize, flux.ptr()))
    }

    /// Adresse du compteur des modificateurs.
    unsafe fn compteur_modificateurs(&self) -> Result<usize, String> {
        let m = &self.o.modificateur;
        let partie = rd::<usize>(m.partie);
        let s = if partie == 0 { 0 } else { fonction::<Fn1>(m.systeme)(partie) };
        match if s == 0 { 0 } else { rd::<usize>(s) } {
            0 => Err("no modifier system".into()),
            s => Ok(s + MODIFIER_COUNTER),
        }
    }

    /// Les retraits faits, dont ceux que leur propriétaire a emportés.
    unsafe fn defaire_compteur_modificateurs(&self, ids: &[u32]) -> Result<(), String> {
        if !ids.is_empty() {
            let compteur = self.compteur_modificateurs()?;
            wr::<u32>(compteur, compteur_apres_retraits(rd::<u32>(compteur), ids));
        }
        Ok(())
    }

    /// Modificateurs inscrits.
    unsafe fn modificateurs(&self) -> HashSet<u64> {
        let nom = Genre::Modificateur.nom().as_bytes();
        noeuds(self.mgr + MGR_BUCKETS, MGR_NODE_NEXT)
            .into_iter()
            .filter(|&n| {
                let a = rd::<usize>(n + MGR_NODE_ARCHIVE);
                a != 0 && rd::<usize>(a + AR_TYPE_END).wrapping_sub(rd::<usize>(a + AR_TYPE)) == nom.len() && {
                    let t = rd::<usize>(a + AR_TYPE);
                    t != 0 && std::slice::from_raw_parts(t as *const u8, nom.len()) == nom
                }
            })
            .map(|n| rd::<u64>(n))
            .collect()
    }

    /// Détruit des modificateurs, derniers numéros d'abord.
    unsafe fn detruire_modificateurs(&self, cles: impl IntoIterator<Item = u64>) -> Result<Vec<u32>, String> {
        let mut cles: Vec<u64> = cles.into_iter().collect();
        cles.sort_by_key(|&c| std::cmp::Reverse(numero(c)));
        for &c in &cles {
            // Un retrait précédent a pu l'emporter.
            if inscrite(self.mgr, c).is_some() {
                self.detruire(Genre::Modificateur, c);
                if inscrite(self.mgr, c).is_some() {
                    return Err(format!("DynamicModifier {:x} still registered after its removal", numero(c)));
                }
            }
        }
        Ok(cles.into_iter().map(numero).collect())
    }

    /// Retire les modificateurs inscrits hors de `attendus`, nés des étapes d'avant.
    unsafe fn retirer_imprevus(&self, attendus: &HashSet<u64>) -> Result<(), String> {
        let imprevus: Vec<u64> = self.modificateurs().difference(attendus).copied().collect();
        if !imprevus.is_empty() {
            log_limited(&format!("{} modifier(s) that the repair itself created removed", imprevus.len()));
            let ids = self.detruire_modificateurs(imprevus)?;
            self.defaire_compteur_modificateurs(&ids)?;
        }
        Ok(())
    }

    unsafe fn lire(&self, archive: usize, flux: &mut Flux) {
        fonction::<Fn2>(self.o.lire)(archive, flux.ptr());
    }

    unsafe fn creer_arbre(&self, x: &Objet, pool: usize, flux: &mut Flux) -> Result<usize, String> {
        let arbres = self.champ(x.cle, PLAYER_TREES)?;
        let entrees = self.champ(x.cle, PLAYER_CONTROL)? + CONTROL_ENTRIES;
        let arbre = non_nul(fonction::<FnU32>(self.o.arbre.place)(pool, numero(x.cle)))?;
        self.lire(arbre, flux);
        wr::<usize>(arbre + TREE_MANAGER, arbres);
        fonction::<Fn1>(self.o.arbre.abonner)(arbre);
        let cid = rd::<u32>(arbre + TREE_CONTROL_ID);
        if cid != u32::MAX {
            let mut e = objet(entrees, cid);
            if e != 0 && rd::<u32>(e + ENTRY_ID) != cid {
                self.detruire(x.genre, x.cle);
                return Err(format!("control entry {cid:x} is taken"));
            }
            if e == 0 {
                e = fonction::<FnU32>(self.o.arbre.entree)(entrees, cid);
                if e == 0 {
                    self.detruire(x.genre, x.cle);
                    return Err(format!("control entry {cid:x} not created"));
                }
                wr::<u32>(e + ENTRY_ID, cid);
                for p in ENTRY_PRIORITIES {
                    wr::<u32>(e + p, rd::<u32>(arbre + TREE_PRIORITY));
                }
                compteur_creation(entrees, cid);
            }
            wr::<usize>(e + ENTRY_CONTROLLER, arbre + TREE_CONTROLLER);
        }
        fonction::<Fn1>(self.o.arbre.liens)(arbre);
        Ok(arbre)
    }

    unsafe fn creer_operation(&self, x: &Objet, pool: usize, flux: &mut Flux) -> Result<usize, String> {
        let joueur = self.joueur(x.cle)?;
        let op = non_nul(fonction::<FnU32>(self.o.operation_place)(pool, numero(x.cle)))?;
        self.lire(op, flux);
        completer_operation(op, joueur);
        Ok(op)
    }

    /// Les étapes de la fabrique, et les données de son type avant les deux dernières.
    unsafe fn creer_unite(&self, x: &Objet, flux: &mut Flux) -> Result<usize, String> {
        let o = &self.o.unite;
        let unites = self.champ(x.cle, PLAYER_UNITS)?;
        let u = non_nul(fonction::<FnU32>(o.place)(unites, numero(x.cle)))?;
        self.lire(u + UNIT_ARCHIVE, flux);
        for f in [o.typer, o.inscrire, o.afficher] {
            fonction::<Fn1>(f)(u);
        }
        if rd::<usize>(u + UNIT_TYPE_DATA) == 0 {
            return Err("its type is unknown".into());
        }
        Ok(u + UNIT_ARCHIVE)
    }

    /// L'affichage attend que les deltas aient rendu son lieu à son propriétaire (`afficher_quartier`).
    unsafe fn creer_quartier(&self, x: &Objet, flux: &mut Flux) -> Result<usize, String> {
        let quartiers = self.champ(x.cle, PLAYER_DISTRICTS)?;
        let q = non_nul(fonction::<FnU32>(self.o.quartier.place)(quartiers, numero(x.cle)))?;
        self.lire(q, flux);
        Ok(q)
    }

    /// La dernière étape de la fabrique, qui lit sans les vérifier le propriétaire du lieu et sa ville.
    unsafe fn afficher_quartier(&self, q: usize, cle: u64) -> Result<(), String> {
        let o = &self.o.quartier;
        if rd::<u8>(q + DISTRICT_NO_CITY) == 0 {
            let carte = non_nul(fonction::<Fn0>(o.carte)())?;
            let lieu = non_nul(vfn::<Fn2>(carte, MAP_PLOT)(carte, q + DISTRICT_PLACE))?;
            let donnees = non_nul(vfn::<Fn1>(lieu, PLOT_DATA)(lieu))?;
            let proprietaire = rd::<i8>(donnees + PLOT_OWNER) as i32;
            if proprietaire != joueur(cle) {
                return Err(format!("its plot belongs to {proprietaire}"));
            }
            let villes = self.champ(cle, PLAYER_CITIES)? + CITIES_POOL;
            let ville = rd::<u32>(q + DISTRICT_CITY);
            if ville == u32::MAX || objet(villes, ville) == 0 {
                return Err(format!("its city {ville:x} is missing"));
            }
        }
        fonction::<Fn1>(o.afficher)(q);
        Ok(())
    }

    unsafe fn creer_contrat(&self, x: &Objet, flux: &mut Flux, suite: &mut Suite) -> Result<usize, String> {
        let controle = self.champ(x.cle, PLAYER_CONTROL)?;
        if let Some(c) = contrat(controle, numero_contrat(x.cle)) {
            if !suite.contrats.iter().any(|&(_, r)| r == c) {
                return Err("another contract has its number".into());
            }
            oter_contrat(controle, c);
            suite.ecartes.insert(c);
        }
        let partie = rd::<usize>(self.o.contrat.partie);
        let fabriques = if partie == 0 { 0 } else { rd::<usize>(partie + GAME_FACTORIES) };
        if fabriques == 0 {
            return Err("no contract counter".into());
        }
        let compteur = fonction::<Fn1>(self.o.contrat.variable)(fabriques + CONTRACT_COUNTER);
        let avant = rd::<u32>(compteur);
        let c = fonction::<FnU32>(self.o.contrat.neuf)(compteur, numero(x.cle) >> 16);
        // Le compteur est archivé : les deltas apportent celui de l'hôte.
        wr::<u32>(compteur, avant);
        let c = non_nul(c)?;
        self.lire(c + CONTRACT_ARCHIVE, flux);
        fonction::<Fn2>(self.o.contrat.ajouter)(controle, c);
        ranger_dernier_contrat(controle);
        Ok(c + CONTRACT_ARCHIVE)
    }

    /// Après le gestionnaire d'origine, qui a pu relire les objets créés.
    unsafe fn terminer(&self, suite: &Suite) {
        for &cle in &suite.arbres {
            if let Some(a) = inscrite(self.mgr, cle) {
                fonction::<Fn1>(self.o.arbre.liens)(a);
            }
        }
        for &cle in &suite.operations {
            if let (Some(a), Ok(j)) = (inscrite(self.mgr, cle), self.joueur(cle)) {
                completer_operation(a, j);
            }
        }
        for &cle in &suite.quartiers {
            if let Some(q) = inscrite(self.mgr, cle) {
                if let Err(e) = self.afficher_quartier(q, cle) {
                    log_limited(&format!("District::Instance {}-{:x}: not shown on the map ({e})", joueur(cle), numero(cle)));
                }
            }
        }
        for &(cle, c) in &suite.contrats {
            let Ok(controle) = self.champ(cle, PLAYER_CONTROL) else { continue };
            let ecarte = suite.ecartes.contains(&c);
            let (t, n) = contrats(controle);
            // Déjà détruit.
            if !ecarte && !(0..n).any(|i| rd::<usize>(t + 8 * i) == c) {
                continue;
            }
            let refs = rd::<i32>(c + CONTRACT_REFS) - 1;
            wr::<i32>(c + CONTRACT_REFS, refs);
            if refs <= 0 {
                detruire_contrat(controle, c);
                continue;
            }
            // Encore tenu : il redevient visible, le prochain contrôle décidera.
            if ecarte {
                fonction::<Fn2>(self.o.contrat.ajouter)(controle, c);
                ranger_dernier_contrat(controle);
            }
            let archive = c + CONTRACT_ARCHIVE;
            let g = rd::<usize>(archive + AR_MGR);
            if g != 0 && vfn::<Fn2>(g, MGR_REGISTER)(g, archive) as u8 != 0 {
                wr::<u8>(archive + AR_REGISTERED, 1);
            }
            log_limited(&format!("Control::Contract {}-{:x}: still held by {refs} reference(s), kept", joueur(cle), numero(cle)));
        }
    }
}

fn non_nul(p: usize) -> Result<usize, String> {
    if p == 0 {
        Err("nothing created".into())
    } else {
        Ok(p)
    }
}

/// Ce que fait le chargement d'une partie : le joueur, et pour chaque équipe son joueur et sa
/// définition.
unsafe fn completer_operation(op: usize, joueur: usize) {
    wr::<usize>(op + OP_PLAYER, joueur);
    let (defs, equipes) = (rd::<usize>(op + OP_DEFS), rd::<usize>(op + OP_TEAMS));
    let n = rd::<u32>(op + OP_TEAM_COUNT).min(rd::<u32>(op + OP_DEF_COUNT)) as usize;
    for i in 0..n {
        wr::<usize>(equipes + i * OP_TEAM_SIZE, joueur);
        wr::<usize>(equipes + i * OP_TEAM_SIZE + 8, defs + i * OP_DEF_SIZE);
    }
}

// ------------------------------------------------------------------ plan

/// Ordre des retraits : par type, derniers numéros d'abord.
fn trier_retraits(v: &mut [Objet]) {
    v.sort_by_key(|x| (x.genre.rang_retrait(), std::cmp::Reverse(numero(x.cle)), x.cle));
}

/// Ordre des créations : par type, dans l'ordre des numéros.
fn trier_creations(v: &mut [Objet]) {
    v.sort_by_key(|x| (x.genre, numero(x.cle), x.cle));
}

/// Réparations de suite par clé.
#[derive(Default)]
struct Historique(HashMap<u64, u32>);

impl Historique {
    /// Compte les clés de cet instantané (les autres repartent de zéro) et rend la première vue plus de
    /// `MAX_SUITE` fois de suite.
    fn compter(&mut self, cles: &[u64]) -> Option<u64> {
        let avant = std::mem::take(&mut self.0);
        self.0 = cles.iter().map(|&c| (c, avant.get(&c).copied().unwrap_or(0) + 1)).collect();
        cles.iter().copied().find(|c| self.0[c] > MAX_SUITE)
    }
}

static HISTORIQUE: Mutex<Option<Historique>> = Mutex::new(None);

/// Ce que l'instantané demande : objets d'un seul côté, et modificateurs des deux à refaire.
#[derive(Default, Debug, PartialEq)]
struct Releve {
    retraits: Vec<Objet>,
    creations: Vec<Objet>,
    remplaces: Vec<Objet>,
}

/// Ou pourquoi les objets d'un seul côté ne peuvent pas être réparés.
unsafe fn relever(mgr: usize, snap: usize) -> Result<Releve, String> {
    let mut r = Releve::default();
    for n in noeuds(snap + SNAP_DELETES, SNAP_NEXT) {
        let cle = rd::<u64>(n);
        let Some(archive) = inscrite(mgr, cle) else { continue };
        let nom = texte(rd::<usize>(archive + AR_TYPE), rd::<usize>(archive + AR_TYPE_END)).unwrap_or_default();
        let genre = Genre::de(&nom).ok_or_else(|| format!("{nom} {cle:x} (not on the host) is not supported"))?;
        r.retraits.push(Objet { genre, cle, donnees: 0, taille: 0 });
    }
    for n in noeuds(snap + SNAP_CREATES, SNAP_NEXT) {
        let cle = rd::<u64>(n);
        let (donnees, taille) = (rd::<usize>(n + SNAP_DATA), rd::<u32>(n + SNAP_DATA_SIZE));
        if inscrite(mgr, cle).is_some() {
            if donnees != 0 && (13..1 << 24).contains(&taille) {
                let d = std::slice::from_raw_parts(donnees as *const u8, taille as usize);
                if type_des_donnees(d, cle).is_some_and(|t| Genre::Modificateur.est(t)) {
                    r.remplaces.push(Objet { genre: Genre::Modificateur, cle, donnees, taille });
                }
            }
            continue;
        }
        if donnees == 0 || !(13..1 << 24).contains(&taille) {
            return Err(format!("{cle:x} (not on the client) has no creation data"));
        }
        let nom = type_des_donnees(std::slice::from_raw_parts(donnees as *const u8, taille as usize), cle).unwrap_or("?");
        let genre = Genre::de(nom).ok_or_else(|| format!("{nom} {cle:x} (not on the client) is not supported"))?;
        r.creations.push(Objet { genre, cle, donnees, taille });
    }
    Ok(r)
}

/// Retire et crée les objets d'un seul côté. Rend ce qui reste à faire après le gestionnaire d'origine.
unsafe fn reparer(mgr: usize, snap: usize) -> Option<(Outils, Suite)> {
    let Releve { mut retraits, mut creations, remplaces } = match relever(mgr, snap) {
        Ok(x) => x,
        Err(e) => {
            log_limited(&format!("{e}, left to the full reload"));
            return None;
        }
    };
    let total = retraits.len() + creations.len();
    let cles: Vec<u64> = retraits.iter().chain(&creations).map(|x| x.cle).collect();
    let insiste = HISTORIQUE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Historique::default).compter(&cles);
    if total == 0 && remplaces.is_empty() {
        return None;
    }
    if total > MAX_OBJETS {
        log_limited(&format!("{total} objects on one side only, left to the full reload"));
        return None;
    }
    if let Some(c) = insiste {
        log_limited(&format!("{c:x} still on one side only after {MAX_SUITE} repairs in a row, left to the full reload"));
        return None;
    }
    let o = match outils() {
        Ok(o) => o,
        Err(e) => {
            log_limited(&format!("GameCore not recognised ({e}), left to the full reload"));
            return None;
        }
    };
    let absents = creations.len();
    creations.extend(&remplaces);
    trier_retraits(&mut retraits);
    trier_creations(&mut creations);
    // Les modificateurs sont les derniers.
    let (creations, modificateurs) = creations.split_at(creations.partition_point(|x| x.genre != Genre::Modificateur));
    let cles = |v: &[Objet]| v.iter().filter(|x| x.genre == Genre::Modificateur).map(|x| x.cle).collect::<HashSet<u64>>();
    let mut suite = Suite::default();
    let fait = (|| -> Result<(), String> {
        let ch = Chantier { o: &o, mgr };
        let (retires, refaits) = (cles(&retraits), cles(&remplaces));
        let mut attendus: HashSet<u64> = ch.modificateurs().into_iter().filter(|c| !retires.contains(c) && !refaits.contains(c)).collect();
        for x in &retraits {
            ch.retirer(x, &mut suite).map_err(|e| format!("{} not removed: {e}", x.nom()))?;
            log_limited(&format!("{} removed (not on the host)", x.nom()));
        }
        // Tous avant d'en refaire un : le jeu refuse plus d'exemplaires d'une définition qu'elle n'en permet.
        ch.detruire_modificateurs(refaits.iter().copied())?;
        ch.defaire_compteur_modificateurs(&retires.iter().copied().map(numero).collect::<Vec<_>>())?;
        for x in creations {
            ch.creer(x, &mut suite).map_err(|e| format!("{} not created: {e}", x.nom()))?;
            log_limited(&format!("{} created ({} bytes)", x.nom(), x.taille));
            match x.genre {
                Genre::Arbre => suite.arbres.push(x.cle),
                Genre::Operation => suite.operations.push(x.cle),
                Genre::Quartier => suite.quartiers.push(x.cle),
                _ => {}
            }
        }
        ch.retirer_imprevus(&attendus)?;
        for x in modificateurs {
            ch.creer(x, &mut suite).map_err(|e| format!("{} not created: {e}", x.nom()))?;
            let quoi = if refaits.contains(&x.cle) { "built again" } else { "created" };
            log_limited(&format!("{} {quoi} ({} bytes)", x.nom(), x.taille));
            attendus.insert(x.cle);
        }
        ch.retirer_imprevus(&attendus)?;
        let perdus = attendus.difference(&ch.modificateurs()).count();
        if perdus != 0 {
            log_limited(&format!("{perdus} modifier(s) on both sides lost, left to the next check"));
        }
        Ok(())
    })();
    log_limited(&format!(
        "{} object(s) not on the host, {absents} not on the client, {} modifier(s) with other content: {}",
        retraits.len(),
        remplaces.len(),
        match fait {
            Ok(()) => "repaired in place".to_string(),
            Err(e) => format!("left to the full reload ({e})"),
        }
    ));
    Some((o, suite))
}

/// Un client, hors essais du jeu.
unsafe fn concerne(mgr: usize, snap: usize) -> bool {
    if mgr == 0 || snap == 0 || rd::<u8>(snap + SNAP_UNIT_TEST) != 0 || rd::<u8>(snap + SNAP_TEST_SYNC) != 0 {
        return false;
    }
    let parties = rd::<usize>(NET.load(Ordering::Relaxed));
    let net = fonction::<FnU32>(NET_FIND.load(Ordering::Relaxed))(parties, rd::<u32>(mgr + 8));
    net != 0 && vfn::<FnBool>(net, NET_IS_HOST)(net) == 0
}

unsafe extern "system-unwind" fn gestionnaire(mgr: usize, snap: usize) -> usize {
    let mut suite = None;
    let concerne = concerne(mgr, snap);
    if concerne {
        crate::loyaute::instantane(mgr, snap);
        if ACTIVE.load(Ordering::Relaxed) && crate::synchro_commune::avec_hote(mgr) {
            suite = reparer(mgr, snap);
        }
    }
    let r = fonction::<Fn2>(HANDLER_FN.load(Ordering::Relaxed))(mgr, snap);
    if let Some((o, s)) = suite {
        Chantier { o: &o, mgr }.terminer(&s);
    }
    if concerne {
        crate::loyaute::apres_instantane(mgr);
    }
    r
}

/// Détour posé : où trouver les parties réseau, et la recherche de celle d'un gestionnaire.
pub fn partie_reseau() -> Option<(usize, usize)> {
    let (net, find) = (NET.load(Ordering::Relaxed), NET_FIND.load(Ordering::Relaxed));
    (net != 0 && find != 0).then_some((net, find))
}

/// Appelé par DllMain : aucun code de l'exe n'a encore tourné.
pub fn install() {
    let cfg = crate::options::read_config().map(|(t, _)| t).unwrap_or_default();
    if crate::salon::actif_off(&cfg) {
        log("in-place creation: not installed (actif=off)");
        return;
    }
    let on = enabled(&cfg);
    unsafe {
        let module = win::GetModuleHandleW(std::ptr::null()) as usize;
        let Some(img) = Image::mapped(module) else { return };
        let s = match locate(&img) {
            Ok(s) => s,
            Err(e) => {
                log(&format!("in-place creation: unknown exe ({e}), not installed"));
                return;
            }
        };
        let at = |r: u32| module + r as usize;
        ACTIVE.store(on, Ordering::Relaxed);
        HANDLER_FN.store(rd::<usize>(at(s.slot)), Ordering::Relaxed);
        FACTORY_PTR.store(at(s.factory), Ordering::Relaxed);
        for (f, r) in FLUX_FNS.iter().zip(s.flux) {
            f.store(at(r), Ordering::Relaxed);
        }
        if !exe::write_slot(at(s.slot), gestionnaire as Fn2 as usize) {
            log("in-place creation: handler table not writable, not installed");
            return;
        }
        NET.store(at(s.net), Ordering::Relaxed);
        NET_FIND.store(at(s.net_find), Ordering::Relaxed);
        if !on {
            log("in-place creation: an object on one side only needs a full reload (creation_sur_place=off)");
            return;
        }
        log(&format!(
            "in-place creation: objects on one side only are built or removed on the client (handler {:#x}, slot {:#x})",
            s.handler as usize + 0x1_4000_0000,
            s.slot as usize + 0x1_4000_0000
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setting() {
        assert!(enabled(""));
        assert!(!enabled("creation_sur_place=off\n"));
        assert!(enabled("creation_sur_place=off\ncreation_sur_place=on\n"));
    }

    fn cle(joueur: u16, genre: u16, numero: u32) -> u64 {
        joueur as u64 | (genre as u64) << 16 | (numero as u64) << 32
    }

    fn objet_de(genre: Genre, joueur: u16, numero: u32) -> Objet {
        Objet { genre, cle: cle(joueur, 0x3f, numero), donnees: 0, taille: 0 }
    }

    #[test]
    fn keys() {
        let c = cle(62, 0x3f, 0x0012_0003);
        assert_eq!((joueur(c), numero(c), numero_contrat(c)), (62, 0x0012_0003, 3));
        assert_eq!(joueur(cle(0xffff, 1, 0)), -1);
    }

    /// Clé, priorité, longueur, nom ; une autre clé ou des octets trop courts : rien.
    #[test]
    fn creation_data_type() {
        let mut d = 0x1234u64.to_le_bytes().to_vec();
        d.push(5);
        d.extend_from_slice(&12u32.to_le_bytes());
        d.extend_from_slice(b"BehaviorTree\x01\x02");
        assert_eq!(type_des_donnees(&d, 0x1234), Some("BehaviorTree"));
        assert_eq!(type_des_donnees(&d, 0x1235), None);
        assert_eq!(type_des_donnees(&d[..20], 0x1234), None);
        assert_eq!(Genre::de("BehaviorTree"), Some(Genre::Arbre));
        assert_eq!(Genre::de("City"), None);
    }

    /// Conteneur de deux morceaux : place libre, place prise, place au-delà ; compteur.
    #[test]
    fn pool() {
        let mut morceaux = [[0usize; 24]; 2];
        morceaux[1][3 * 2] = 0x9999;
        let table = [morceaux[0].as_ptr() as usize, morceaux[1].as_ptr() as usize];
        let mut pool = [0usize; 9];
        pool[0] = table.as_ptr() as usize;
        pool[1] = pool[0] + 16;
        let p = pool.as_mut_ptr() as usize;
        unsafe {
            assert_eq!(objet(p, 0x0005_000a), 0x9999);
            assert_eq!(objet(p, 0x0005_0002), 0);
            assert_eq!(objet(p, 0x0005_0010), 0);
            let compteur = || rd::<u32>(p + POOL_SERIAL);
            wr::<u32>(p + POOL_SERIAL, 0x0005_0000);
            compteur_creation(p, 0x0007_000a);
            assert_eq!(compteur(), 0x0007_0000);
            compteur_creation(p, 0x0006_0001);
            assert_eq!(compteur(), 0x0007_0000);
            compteur_retrait(p, 0x0006_0001);
            assert_eq!(compteur(), 0x0007_0000);
            compteur_retrait(p, 0x0007_000a);
            assert_eq!(compteur(), 0x0006_0000);
        }
    }

    #[test]
    fn order() {
        let (u, f, c, o, a) = (Genre::Unite, Genre::Formation, Genre::Contrat, Genre::Operation, Genre::Arbre);
        let (q, t, m) = (Genre::Quartier, Genre::Route, Genre::Modificateur);
        let v = [
            objet_de(m, 0xffff, 40),
            objet_de(a, 1, 0x2_0000),
            objet_de(u, 1, 0x9_0000),
            objet_de(c, 1, 7),
            objet_de(q, 1, 0x1_0000),
            objet_de(a, 1, 0x1_0003),
            objet_de(m, 0xffff, 39),
            objet_de(f, 1, 1),
            objet_de(t, 0xffff, 5),
            objet_de(o, 1, 2),
        ];
        let genres = |v: &[Objet]| v.iter().map(|x| (x.genre, numero(x.cle))).collect::<Vec<_>>();
        let mut r = v;
        trier_retraits(&mut r);
        assert_eq!(
            genres(&r),
            [(a, 0x2_0000), (a, 0x1_0003), (o, 2), (c, 7), (u, 0x9_0000), (f, 1), (q, 0x1_0000), (t, 5), (m, 40), (m, 39)]
        );
        let mut k = v;
        trier_creations(&mut k);
        assert_eq!(
            genres(&k),
            [(u, 0x9_0000), (f, 1), (q, 0x1_0000), (t, 5), (c, 7), (o, 2), (a, 0x1_0003), (a, 0x2_0000), (m, 39), (m, 40)]
        );
    }

    /// Le compteur suit les créations et défait les derniers numéros retirés, pas ceux d'avant un numéro
    /// resté en place.
    #[test]
    fn modifier_counter() {
        assert_eq!(compteur_apres_creation(40, 38), 40);
        assert_eq!(compteur_apres_creation(40, 40), 41);
        assert_eq!(compteur_apres_creation(40, 44), 45);
        assert_eq!(compteur_apres_creation(40, u32::MAX), u32::MAX);
        assert_eq!(compteur_apres_retraits(40, &[38, 39]), 38);
        assert_eq!(compteur_apres_retraits(40, &[37, 39]), 39);
        assert_eq!(compteur_apres_retraits(40, &[38]), 40);
        assert_eq!(compteur_apres_retraits(2, &[0, 1]), 0);
    }

    /// `MAX_SUITE` réparations de suite sont permises ; un instantané sans l'objet remet à zéro.
    #[test]
    fn repairs_in_a_row() {
        let mut h = Historique::default();
        for _ in 0..MAX_SUITE {
            assert_eq!(h.compter(&[1, 2]), None);
        }
        assert_eq!(h.compter(&[2]), Some(2));
        assert_eq!(h.compter(&[1]), None);
        assert_eq!(h.compter(&[]), None);
        assert_eq!(h.compter(&[2]), None);
    }

    /// Le contrat ajouté à la fin prend sa place dans l'ordre des numéros.
    #[test]
    fn contract_list() {
        let mut objets = [[0u8; 0x200]; 4];
        for (o, id) in objets.iter_mut().zip([3u32, 8, 9, 5]) {
            unsafe { wr::<u32>(o.as_mut_ptr() as usize + CONTRACT_ID, id) };
        }
        let at = |i: usize| objets[i].as_ptr() as usize;
        let mut liste = [at(0), at(1), at(2), at(3)];
        let mut controle = [0u8; 0x190];
        let c = controle.as_mut_ptr() as usize;
        unsafe {
            wr::<usize>(c + CONTROL_CONTRACTS, liste.as_mut_ptr() as usize);
            wr::<u32>(c + CONTROL_CONTRACT_COUNT, 4);
            ranger_dernier_contrat(c);
            let (t, n) = contrats(c);
            assert_eq!((0..n).map(|i| rd::<u32>(rd::<usize>(t + 8 * i) + CONTRACT_ID)).collect::<Vec<_>>(), [3, 5, 8, 9]);
            assert_eq!(contrat(c, 8), Some(at(1)));
            assert_eq!(contrat(c, 4), None);
            assert!(oter_contrat(c, at(1)));
            assert!(!oter_contrat(c, at(1)));
            let (t, n) = contrats(c);
            assert_eq!((0..n).map(|i| rd::<u32>(rd::<usize>(t + 8 * i) + CONTRACT_ID)).collect::<Vec<_>>(), [3, 5, 9]);
        }
    }

    thread_local! {
        static DETRUITS: std::cell::RefCell<Vec<(usize, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    unsafe extern "system-unwind" fn faux_destructeur(c: usize, libere: u32) -> usize {
        assert_eq!(rd::<i32>(c + CONTRACT_OWNER), -1);
        DETRUITS.with_borrow_mut(|d| d.push((c, libere)));
        c
    }

    /// Le contrat détruit quitte la liste, pas celui de l'hôte, qui a le même numéro.
    #[test]
    fn contract_with_a_shared_number() {
        let vt = [faux_destructeur as *const () as usize];
        let mut objets = [[0u64; 0x40]; 2];
        let at: Vec<usize> = objets.iter_mut().map(|o| o.as_mut_ptr() as usize).collect();
        let mut liste = [at[0], at[1]];
        let mut controle = [0u64; 0x32];
        let c = controle.as_mut_ptr() as usize;
        unsafe {
            for &x in &at {
                wr::<usize>(x, vt.as_ptr() as usize);
                wr::<u32>(x + CONTRACT_ID, 7);
                wr::<i32>(x + CONTRACT_OWNER, 2);
            }
            wr::<usize>(c + CONTROL_CONTRACTS, liste.as_mut_ptr() as usize);
            wr::<u32>(c + CONTROL_CONTRACT_COUNT, 2);
            detruire_contrat(c, at[1]);
            assert_eq!(contrats(c).1, 1);
            assert_eq!(contrat(c, 7), Some(at[0]));
            assert_eq!(rd::<i32>(at[0] + CONTRACT_OWNER), 2);
        }
        DETRUITS.with_borrow(|d| assert_eq!(*d, [(at[1], 1)]));
    }

    /// Deux équipes pour trois définitions ; chacune a son joueur et sa définition.
    #[test]
    fn operation_teams() {
        let mut equipes = [0u8; 2 * OP_TEAM_SIZE];
        let mut op = [0u8; 0x300];
        let (o, e) = (op.as_mut_ptr() as usize, equipes.as_mut_ptr() as usize);
        unsafe {
            wr::<usize>(o + OP_DEFS, 0x1000);
            wr::<u32>(o + OP_DEF_COUNT, 3);
            wr::<usize>(o + OP_TEAMS, e);
            wr::<u32>(o + OP_TEAM_COUNT, 2);
            completer_operation(o, 0x77);
            assert_eq!(rd::<usize>(o + OP_PLAYER), 0x77);
            assert_eq!([rd::<usize>(e), rd::<usize>(e + 8)], [0x77, 0x1000]);
            assert_eq!([rd::<usize>(e + OP_TEAM_SIZE), rd::<usize>(e + OP_TEAM_SIZE + 8)], [0x77, 0x1030]);
        }
    }

    /// Instantané et gestionnaire factices : seules les archives d'un seul côté sont relevées, et un
    /// type inconnu arrête tout.
    #[test]
    fn snapshot_reading() {
        let nom = b"AI::Operation";
        let mut archive = [0u8; 0x90];
        let a = archive.as_mut_ptr() as usize;
        let (connue, en_trop, absente) = (cle(1, 0x38, 1), cle(1, 0x38, 2), cle(1, 0x3f, 3));
        let mut donnees = absente.to_le_bytes().to_vec();
        donnees.push(5);
        donnees.extend_from_slice(&12u32.to_le_bytes());
        donnees.extend_from_slice(b"BehaviorTree");
        // Nœuds {clé, octets, …, taille, suivant} et {clé, archive, suivant}.
        let creation2 = [absente as usize, donnees.as_ptr() as usize, 0, donnees.len(), 0];
        let creation1 = [connue as usize, 0, 0, 0, creation2.as_ptr() as usize];
        let retrait = [en_trop as usize, 0, 0, 0, 0];
        let retrait_absent = [cle(1, 0x38, 9) as usize, 0, 0, 0, retrait.as_ptr() as usize];
        let inscrite2 = [en_trop as usize, a, 0];
        let inscrite1 = [connue as usize, a, inscrite2.as_ptr() as usize];
        let seaux = [[creation1.as_ptr() as usize, 1], [retrait_absent.as_ptr() as usize, 1], [inscrite1.as_ptr() as usize, 1]];
        let (mut snap, mut mgr) = ([0u8; 0x130], [0u8; 0x30]);
        let (s, m) = (snap.as_mut_ptr() as usize, mgr.as_mut_ptr() as usize);
        unsafe {
            wr(a + AR_TYPE, nom.as_ptr() as usize);
            wr(a + AR_TYPE_END, nom.as_ptr() as usize + nom.len());
            for (table, b) in [(s + SNAP_CREATES, 0), (s + SNAP_DELETES, 1), (m + MGR_BUCKETS, 2)] {
                wr(table, seaux[b].as_ptr() as usize);
                wr::<u32>(table + 8, 1);
            }
            let r = relever(m, s).unwrap();
            assert_eq!(r.retraits, [Objet { genre: Genre::Operation, cle: en_trop, donnees: 0, taille: 0 }]);
            assert_eq!(
                r.creations,
                [Objet { genre: Genre::Arbre, cle: absente, donnees: donnees.as_ptr() as usize, taille: donnees.len() as u32 }]
            );
            assert_eq!(r.remplaces, []);
            let autre = b"City";
            wr(a + AR_TYPE, autre.as_ptr() as usize);
            wr(a + AR_TYPE_END, autre.as_ptr() as usize + autre.len());
            assert!(relever(m, s).unwrap_err().contains("City"));
        }
    }

    /// Un modificateur des deux côtés envoyé en données de création est à refaire ; une autre archive des
    /// deux côtés, ou un modificateur sans ses données, non.
    #[test]
    fn modifiers_on_both_sides() {
        let cle = |n: u32| cle(0xffff, 0x45, n);
        let donnees = |c: u64, nom: &[u8]| {
            let mut d = c.to_le_bytes().to_vec();
            d.push(5);
            d.extend_from_slice(&(nom.len() as u32).to_le_bytes());
            d.extend_from_slice(nom);
            d
        };
        let (a, b, c) = (donnees(cle(1), b"DynamicModifier"), donnees(cle(2), b"AI::Operation"), donnees(cle(4), b"DynamicModifier"));
        let creation4 = [cle(4) as usize, c.as_ptr() as usize, 0, c.len(), 0];
        let creation3 = [cle(3) as usize, 0, 0, 0, creation4.as_ptr() as usize];
        let creation2 = [cle(2) as usize, b.as_ptr() as usize, 0, b.len(), creation3.as_ptr() as usize];
        let creation1 = [cle(1) as usize, a.as_ptr() as usize, 0, a.len(), creation2.as_ptr() as usize];
        let inscrite3 = [cle(3) as usize, 1, 0];
        let inscrite2 = [cle(2) as usize, 1, inscrite3.as_ptr() as usize];
        let inscrite1 = [cle(1) as usize, 1, inscrite2.as_ptr() as usize];
        let seaux = [[creation1.as_ptr() as usize, 1], [inscrite1.as_ptr() as usize, 1]];
        let (mut snap, mut mgr) = ([0u8; 0x130], [0u8; 0x30]);
        let (s, m) = (snap.as_mut_ptr() as usize, mgr.as_mut_ptr() as usize);
        unsafe {
            for (table, b) in [(s + SNAP_CREATES, 0), (m + MGR_BUCKETS, 1)] {
                wr(table, seaux[b].as_ptr() as usize);
                wr::<u32>(table + 8, 1);
            }
            let r = relever(m, s).unwrap();
            let objet = |c: u64, d: &[u8]| Objet { genre: Genre::Modificateur, cle: c, donnees: d.as_ptr() as usize, taille: d.len() as u32 };
            assert_eq!(r, Releve { retraits: vec![], creations: vec![objet(cle(4), &c)], remplaces: vec![objet(cle(1), &a)] });
        }
    }

    const EXE_DIR: &str = r"C:\Program Files (x86)\Steam\steamapps\common\Sid Meier's Civilization VI\Base\Binaries\Win64Steam";
    /// Attendus, dans l'ordre de `crate::test_exe` (1.0.12.74 puis 1.0.12.58, DX12 puis DX11) ; `None` :
    /// non relevés.
    const EXPECTED: [(&str, Option<Sites>); 4] = [
        (
            "CivilizationVI_DX12.exe",
            Some(Sites {
                handler: 0x7f_3550,
                slot: 0x104_eb20,
                net: 0x239_2ef8,
                net_find: 0x7f_b770,
                flux: [0x99_fef0, 0x9a_00a0, 0xf1_fe20, 0x99_ff80],
                factory: 0xfca_3968,
            }),
        ),
        (
            "CivilizationVI.exe",
            Some(Sites {
                handler: 0x7f_2340,
                slot: 0x103_f5e0,
                net: 0x235_b878,
                net_find: 0x7f_a670,
                flux: [0x99_1580, 0x99_1730, 0x99_18d0, 0x99_1610],
                factory: 0x355_3fe8,
            }),
        ),
        ("CivilizationVI_DX12.exe", None),
        ("CivilizationVI.exe", None),
    ];

    #[test]
    fn sites_in_installed_exes() {
        let mut seen = 0;
        for (i, (name, sites)) in EXPECTED.iter().enumerate() {
            let path = crate::test_exe(EXE_DIR, i, name);
            let Ok(file) = std::fs::read(&path) else {
                eprintln!("{path} missing, skipped");
                continue;
            };
            seen += 1;
            let found = Image::file(&file).ok_or_else(|| "not a PE file".to_string()).and_then(|img| locate(&img));
            let found = found.unwrap_or_else(|e| panic!("{path}: {e}"));
            eprintln!("{path}: {found:x?}");
            if let Some(sites) = sites {
                assert_eq!(&found, sites, "{path}");
            }
        }
        if seen == 0 {
            eprintln!("no game exe found, test skipped");
        }
    }

    /// Chaque motif est unique dans le GameCore de Gathering Storm installé.
    #[test]
    fn pieces_in_installed_gamecore() {
        let path = r"C:\Program Files (x86)\Steam\steamapps\common\Sid Meier's Civilization VI\DLC\Expansion2\Binaries\Win64\GameCore_XP2_FinalRelease.dll";
        let Ok(file) = std::fs::read(path) else {
            eprintln!("{path} missing, skipped");
            return;
        };
        let img = Image::file(&file).unwrap();
        let text = img.section(".text").unwrap();
        let code = img.data(&text);
        let uniques = |m: &str| find_pattern(code, &pattern(m)).len();
        let mut motifs: Vec<&str> = CHERCHES.iter().map(|c| c.1).collect();
        for g in GENRES {
            motifs.push(g.motifs().0);
            if g != Genre::Route {
                motifs.push(g.motifs().1);
            }
        }
        for m in motifs {
            assert_eq!(uniques(m), 1, "{m}");
        }
        // La destruction d'un tronçon a les octets d'une autre fonction, qui saute ailleurs.
        let vers = |h: &usize, o: usize, m: &str| {
            let m = pattern(m);
            let cible = img.rel32_target(text.rva + (h + o) as u32).unwrap();
            let octets = img.at(cible, m.len()).unwrap();
            m.iter().zip(octets).all(|(p, b)| p.is_none_or(|p| p == *b))
        };
        for g in GENRES {
            for &(detruire, o, m) in g.suites() {
                let hits = find_pattern(code, &pattern(if detruire { g.motifs().1 } else { g.motifs().0 }));
                assert_eq!(hits.iter().filter(|h| vers(h, o, m)).count(), 1, "{g:?} {o:#x}");
            }
        }
        // Les décalages lus par `pieces` tombent sur des `call`.
        for (g, o) in [
            (Genre::Unite, 0x28),
            (Genre::Unite, 0x49),
            (Genre::Unite, 0x51),
            (Genre::Arbre, 0x1d),
            (Genre::Arbre, 0x34),
            (Genre::Arbre, 0x47),
            (Genre::Arbre, 0x56),
            (Genre::Operation, 0x2f),
            (Genre::Contrat, 0x3a),
            (Genre::Contrat, 0x49),
            (Genre::Contrat, 0x71),
            (Genre::Quartier, 0x28),
            (Genre::Quartier, 0x43),
            (Genre::Modificateur, 0x2b),
            (Genre::Modificateur, 0x59),
        ] {
            let p = pattern(g.motifs().0);
            assert_eq!(&p[o..o + 5], &[Some(0xe8), None, None, None, None], "{g:?} {o:#x}");
        }
        let p = pattern(DISTRICT_SHOW);
        for o in [0x28, 0xe3] {
            assert_eq!(&p[o..o + 5], &[Some(0xe8), None, None, None, None], "{o:#x}");
        }
        for (m, o) in [(CONTRACT_CREATE, 0x22), (MODIFIER_CREATE, 0x21)] {
            let p = pattern(m);
            assert_eq!(&p[o..o + 7], &[Some(0x48), Some(0x8b), Some(0x0d), None, None, None, None], "{o:#x}");
        }
    }
}
