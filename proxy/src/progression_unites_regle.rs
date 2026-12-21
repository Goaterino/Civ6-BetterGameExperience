//! Progression des unités après une amélioration en file, règle commune à Windows
//! (progression_unites.rs) et macOS (progression_unites_mac.rs) : la reconnaissance de la
//! conversion à ce qu'elle laisse. Voir l'en-tête de progression_unites.rs.

/// Progression à écrire sur l'unité de tête après l'appel, si la conversion vient d'y laisser son
/// reste : `avant` (avant l'appel), `apres` (après), `produite` (`sortie[1]`, progression de
/// l'unité produite). Conversion : `apres = avant - total` et `produite = total`. Chemin
/// ordinaire : `apres == produite`. Rien produit : `apres == avant`.
pub fn corrigee(avant: i32, apres: i32, produite: i32) -> Option<i32> {
    (apres != avant && apres != produite && apres == avant.wrapping_sub(produite)).then_some(0)
}

/// 24.8 lisible pour le journal.
pub fn lisible(v: i32) -> f64 {
    v as f64 / 256.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_reconnue() {
        // BGE-FB6F10, Pella au T60 : Hetairoi à 0, ajout 183,7 (47027/256), converti en chevalier.
        let ajout = 47027;
        assert_eq!(corrigee(0, -ajout, ajout), Some(0));
        // Progression déjà commencée sur l'ancienne unité : elle passe entière à la nouvelle.
        assert_eq!(corrigee(5000, 5000 - (5000 + ajout), 5000 + ajout), Some(0));
    }

    #[test]
    fn chemins_ordinaires_intacts() {
        // Production ordinaire : la sortie relit la même entrée.
        assert_eq!(corrigee(5000, 5000 + 2560, 5000 + 2560), None);
        // Rien produit (pas d'amélioration, ou elle non plus ne peut être formée) : sortie quelconque.
        for produite in [0, 7, -3, i32::MAX] {
            assert_eq!(corrigee(5000, 5000, produite), None);
            assert_eq!(corrigee(0, 0, produite), None);
        }
        // Production nulle : rien ne change.
        assert_eq!(corrigee(0, 0, 0), None);
    }
}
