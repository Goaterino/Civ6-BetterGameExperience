# Bonus de production des cités-États

Question : les cités-États ont un bonus de 200 % de production sur les bâtisseurs ; quels autres
bonus de production ont-elles ? Relevé du 2026-12-14, lu dans la base de jeu (données, pas de
désassemblage) : `Base/Assets/Gameplay/Data/Leaders.xml` de l'installation Steam. Aucune extension
ni DLC ne modifie ces valeurs (seul `DLC/NubiaScenario/Data/NubiaScenario_GameplayData.xml` touche
au trait, et il ne s'applique qu'au scénario).

Les cités-États portent toutes le trait `MINOR_CIV_DEFAULT_TRAIT`, plus un trait selon leur type
(`MINOR_CIV_SCIENTIFIC_TRAIT`, `…_RELIGIOUS_…`, `…_TRADE_…`, `…_CULTURAL_…`, `…_MILITARISTIC_…`,
`…_INDUSTRIAL_…`).

## Toutes les cités-États

`TraitModifiers` de `MINOR_CIV_DEFAULT_TRAIT`, lignes 1097-1102 de `Leaders.xml` :

| Modificateur | Type | Effet | Valeur |
|---|---|---|---|
| `MINOR_CIV_PRODUCTION_PENALTY` | `MODIFIER_PLAYER_CITIES_ADJUST_CITY_YIELD_MODIFIER` | production de toutes leurs villes | **−50 %** |
| `MINOR_CIV_PRODUCTION_BUILDERS` | `MODIFIER_PLAYER_UNITS_ADJUST_UNIT_PRODUCTION` (`UNIT_BUILDER`) | bâtisseurs | **+200 %** |
| `MINOR_CIV_PRODUCTION_HARBORS` | `MODIFIER_PLAYER_CITIES_ADJUST_DISTRICT_PRODUCTION` (`DISTRICT_HARBOR`) | quartier Port | **+500 %** |
| `MINOR_CIV_PRODUCTION_MILITARY` | `MODIFIER_PLAYER_CITIES_ADJUST_MILITARY_UNITS_PRODUCTION` | unités militaires | **+200 %**, sous condition |
| `MINOR_CIV_PRODUCTION_WALLS` | `MODIFIER_PLAYER_CITIES_ADJUST_BUILDING_PRODUCTION` (`BUILDING_WALLS,BUILDING_CASTLE,BUILDING_STAR_FORT`) | Murailles, Château, Fort en étoile | **+200 %** |
| `MINOR_CIV_GOLD_MILITARY_UPGRADE` | `MODIFIER_PLAYER_ADJUST_UNIT_UPGRADE_DISCOUNT_PERCENT` | amélioration d'unités en or | **100 %** de remise, donc gratuite |

La condition du bonus militaire est `PLAYER_HAS_SMALL_MILITARY` : `REQUIRES_PLAYER_HAS_SMALL_MILITARY`
est un `REQUIREMENT_PLAYER_HAS_AT_LEAST_NUM_MILITARY_UNITS` avec `Amount` 10 et `Inverse` vrai. Le
bonus ne vaut donc que tant que la cité-État a **moins de 10 unités militaires**.

Le bonus bâtisseur n'est pas isolé : c'est un ensemble qui compense la pénalité globale de −50 %.
Net, un bâtisseur revient à environ ×0,5 × 3 = ×1,5 et un port à ×0,5 × 6 = ×3 par rapport à une
ville de majeur sans modificateur.

## Selon le type de cité-État

Chacune a un `MODIFIER_PLAYER_CITIES_ADJUST_DISTRICT_PRODUCTION` de **+500 %** sur son quartier de
spécialité, cumulé avec la pénalité de −50 % (lignes 1103-1143) :

| Trait | Modificateur | Quartier |
|---|---|---|
| scientifique | `MINOR_CIV_SCIENTIFIC_CAMPUS_PRODUCTION` | Campus |
| religieuse | `MINOR_CIV_RELIGIOUS_HOLY_SITE_PRODUCTION` | Site sacré |
| marchande | `MINOR_CIV_TRADE_COMMERCIAL_HUB_PRODUCTION` | Comptoir |
| culturelle | `MINOR_CIV_CULTURAL_THEATER_PRODUCTION` | Théâtre |
| militariste | `MINOR_CIV_MILITARISTIC_ENCAMPMENT_PRODUCTION` | Camp militaire |
| industrielle | `MINOR_CIV_INDUSTRIAL_INDUSTRIAL_ZONE_PRODUCTION` | Zone industrielle |

## À ne pas confondre : les bonus d'émissaires

Ces modificateurs-là vont au **suzerain**, pas à la cité-État :
`MINOR_CIV_INDUSTRIAL_BUILDING_PRODUCTION_FOR_CAPITAL` et `…_FOR_INDUSTRIAL_ZONE`,
`MINOR_CIV_MILITARISTIC_PRODUCTION_FOR_CAPITAL` et `…_FOR_ENCAMPMENT` (+2 chacun, +1 dans leur
variante `_PAPAL_PRIMACY`), `MINOR_CIV_BRUSSELS_WONDER_PRODUCTION_BONUS` (+15 % sur les merveilles)
et `MINOR_CIV_HONG_KONG_PROJECT_PRODUCTION_BONUS` (+20 % sur les projets).

## Dérive de conversion

−50, 200 et 500 sont tous des multiples de 25 : la conversion en virgule fixe 24.8 décrite dans
[modificateurs_production](../../modificateurs_production/README.md) tombe juste pour eux, à l'ajout
comme au retrait. Aucun de ces modificateurs ne dérive.

## À vérifier

- Les valeurs sont lues dans les données, pas observées en partie. L'ordre d'application
  (pénalité globale puis bonus ciblés, additifs entre eux) n'a pas été confirmé sur une partie.
