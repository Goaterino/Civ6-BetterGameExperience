# Version Epic Games de Civilization VI

Analyse du 2026-12-14, sans correctif : que faudrait-il pour que BetterGameExperience marche sur la
version Epic du jeu, côté netcode et côté installeur ?

Fichiers étudiés : `GameCore_XP2_FinalRelease.zip`, reçu d'un joueur Epic, avec trois fichiers :
`CivilizationVI.exe`, `CivilizationVI_DX12.exe` et `GameCore_XP2_FinalRelease.dll`. Epic n'est
pas installé sur la machine de l'analyse : le dossier d'installation et le manifeste Epic n'ont pas
pu être vus (voir « Inconnues »).

## Version

| Fichier | Version | Date PE | Comparaison |
|---|---|---|---|
| `CivilizationVI.exe` | 1.0.12.54 (build 951533) | 2023-08-30 | .58 : 2023-11-10, .74 : 2026-11-10 |
| `CivilizationVI_DX12.exe` | 1.0.12.54 (build 951533) | 2023-08-30 | |
| `GameCore_XP2_FinalRelease.dll` | — | 2023-08-30 | même taille que celui de la .58 (12 925 440 octets), autre empreinte |

**La 1.0.12.54 est plus ancienne que les versions prises en charge** (1.0.12.58 et 1.0.12.74,
`BUILDS` de `proxy/src/patch.rs`). Aujourd'hui, BetterGameExperience posé sur ce jeu ne pose aucun
correctif et dit au joueur que sa version n'est pas prise en charge (même chemin que la 1.0.12.72,
`patch::unsupported_game`) : sans risque, mais sans effet.

À vérifier : Epic est-il vraiment resté à la .54, ou seule l'installation de ce joueur est-elle en
retard ? Si Epic est à la .54, les parties mixtes Steam/Epic sont impossibles de toute façon : les
versions doivent être identiques.

## Netcode

### Transport

Les deux exe passent par la bibliothèque réseau FireWire de Firaxis, mais pas avec les mêmes
transports :

- **Steam (.58 et .74)** : transport Steam (`FSteamTransportThread`, `SteamNetworking005`,
  `FNetLobbySteam*`, `NetIntroductionSteam`, `NetPeerInfoSteam`) pour les salons Steam, **et**
  transport EOS (`FNetEOSTransportThread`, `FNetLobbyEOS`) pour le crossplay.
- **Epic (.54)** : transport EOS seul. Ni `steam_api64.dll` dans les imports, ni `SteamNetworking`,
  ni SteamID. Les fonctions `EOS_P2P_*` importées sont les mêmes 12 que celles de l'exe Steam
  (`SendPacket`, `ReceivePacket`, `GetNextReceivedPacketSize`, `AcceptConnection`,
  `CloseConnection(s)`, notifications de demande et de fermeture, `QueryNATType`…). L'exe Epic
  importe en plus les services Epic : succès, amis, présence, invitations de salon, propriété du
  jeu (`EOS_Ecom_QueryOwnership`), statistiques.

Chaînes propres à l'exe Epic : `EOSAchievementsEventHandler`, `EOSOwnershipEventHandler`,
`AppEOSFriends.cpp`, « EOS API failed to initialize. Internet Multiplayer will not be available. »,
« No EOS Login parameters found ». Le build s'appelle `GameWindowsDX12FinalReleaseEOS`.

### Correctifs de BetterGameExperience, un par un

Les sites de la .58 (DX12) ont été cherchés dans l'exe Epic DX12, d'abord octet pour octet, puis
avec les déplacements relatifs masqués (`call`/`jmp` rel32 et opérandes `[rip+…]`).

| Module | Site | Dans l'exe Epic |
|---|---|---|
| `absent_turn` | send, controller | trouvés (masqués) : `1400d88a0`, `1400d5d80` |
| `rejoin` | update, turn_end, round_complete | trouvés : `1400d91e0`, `1400d7550`, `1400d6ee0` |
| `messages` | lecture, 5 fonctions | trouvés : `14095b170`, `140773b20`, `1407750b0`, `14077fd00`, `14077f640`, `14023a200` |
| `sync_notes` | check_call, handler, repair_call | trouvés : `1407ccc56`, `1407c9510`, `1407ca0dd` |
| `reload_all` | process, ctor | trouvés : `1407db100`, `1407d8060` |
| `snapshots` | f0, in_game | trouvés (masqués) : `1407d8570`, `1400d2d10` |
| `flush` | call, factory | trouvés : `1408043b9`, `1407ce840` |
| `debit_steam` | setter, reset | trouvés : `1407d00e0`, `1407cfdb0` (réglage de la taille des morceaux, commun) |
| `debit_steam` | `recv_lea` (tampon de réception) | **absent** : il est dans `FSteamTransportThread::Update` |
| `pings` | saut « réponse en attente » | **absent** : motif introuvable, même assoupli ; il est dans `FSteamTransportThread` |
| `relink` | intro, relay | **non trouvés** : `intro` passe par le message `NetIntroductionSteam`, absent de l'exe Epic |
| `wmd` | CombatVisBegin/End | non trouvés par cette recherche : prologues à relever à la main |

Les décalages vont d'environ −0x1A000 (début de `.text`) à −0x30000 (réseau) par rapport à la .58.
Les adresses ci-dessus sont des candidates : elles sont à confirmer par le test de motifs de chaque
module avant d'aller dans une table.

En résumé :

- **Couche commune** (messages, synchro, renvois, tours d'absent, rechargements) : présente.
  Il suffirait d'ajouter des lignes « DX12 1.0.12.54 » et « DX11 1.0.12.54 » aux tables `EXES`,
  plus la ligne de la .54 dans `BUILDS`.
- **Propre au transport Steam** : `pings.rs` (pings à 0 ms), le tampon de réception et la trace de
  `debit_steam.rs`, l'entrée de `relink.rs` par `NetIntroductionSteam`. Ces correctifs sont
  à refaire pour `FNetEOSTransportThread` : il faut d'abord savoir si le transport EOS a les mêmes
  défauts (mesure du ping, taille du tampon de `EOS_P2P_ReceivePacket`).
- **Morceaux de 16 Ko** : `partie.lua` passe des SteamID à `Civ6Proxy_MorceauxReseau`. Sur Epic, il
  faut un autre identifiant de pair (ProductUserID EOS) : sans lui, la fonctionnalité reste coupée.
- **Négociation de version dans le salon** (`salon.rs`, verdict de l'hôte) : passe par la config des
  joueurs, sans dépendre du transport.
- **Rapports de bug** : pas de SteamID sur Epic ; `EOS.log` est déjà exclu des rapports.

### GameCore

Celui d'Epic est presque identique à celui de la .58 : 59 082 fonctions contre 59 083 (table
`.pdata`), `.text` plus court de 0xF0 octets, code décalé. Une comparaison grossière, déplacements
relatifs masqués, trouve 57 369 fonctions identiques ; les 1 714 restantes sont surtout du bruit de
masquage (tables de sauts, immédiats relogés) et restent à comparer pour de bon. Les sites du proxy
de GameCore (`executions.rs`, etc.) sont à relever pour ce build (horodatage PE `0x64efb90c`).

## Installeur

Trois choses bloquent :

1. **Détection du jeu** : `updater/src/windows/game.rs` (`find`) ne cherche que dans les
   bibliothèques Steam (`HKCU\Software\Valve\Steam\SteamPath`, puis `libraryfolders.vdf`).
2. **Dossier de l'exe codé en dur** : `TARGETS` (`updater/src/install.rs`) pose `winmm.dll` dans
   `Base/Binaries/Win64Steam`, comme le nettoyage des anciens `_orig`. Chez Epic, ce dossier porte
   probablement un autre nom (`Win64EOS` ?).
3. **Mise à jour au lancement** : elle enveloppe la commande de lancement Steam (`%command%`,
   `launch` de `windows/app.rs`). Epic permet seulement d'ajouter des arguments, pas d'envelopper
   la commande. Restent l'installeur et la notification du jeu.

Changements à prévoir :

- **Détection Epic** : lire les manifestes `*.item` (JSON) de
  `C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests` (dossier également donné par
  `HKLM\SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher`, valeur `AppDataPath`) ; garder l'entrée
  dont `InstallLocation` passe `is_game_dir`. Repli : `InstallationList` de
  `C:\ProgramData\Epic\UnrealEngineLauncher\LauncherInstalled.dat`. Se fier à `is_game_dir` plutôt
  qu'à l'`AppName` d'Epic, pas vérifié.
- **Dossier de l'exe** : remplacer `Win64Steam` par le dossier `Base/Binaries/Win64*` qui contient
  `CivilizationVI*.exe`, pour la pose, la désinstallation et les anciens `_orig`.
- **Steam et Epic installés tous les deux** : choisir lequel modifier, ou les deux.
- Textes : les messages qui parlent de Steam (« vérification des fichiers par Steam », jeu
  introuvable) sont à généraliser.

## Inconnues

À demander au joueur Epic qui a fourni le zip :

- `dir "<dossier du jeu>\Base\Binaries"` : nom du dossier de l'exe ;
- le `.item` de Civilization VI dans le dossier des manifestes : `AppName`, `InstallLocation`,
  `LaunchExecutable` ;
- la version affichée dans le menu principal du jeu ;
- un `EOS.log` d'une partie en ligne, pour voir si les pings et les gros envois posent les mêmes
  problèmes qu'avec Steam.
