//! La mémoire du rendement d'une case (voir l'en-tête de `rendements.rs`) : table à adressage
//! direct, clé (case, rendement, joueur, drapeau) et génération. Commune au module Windows
//! (`rendements.rs`) et au module macOS (`rendements_mac.rs`).

use std::sync::atomic::{fence, AtomicU64, Ordering};

// Mémoire : table à adressage direct, une case par empreinte, protégée par un compteur de version
// (pair : stable, impair : écriture en cours). Une écriture concurrente sur la même case est
// abandonnée : ce n'est qu'une mémoire.
const SLOTS: usize = 1 << 16;

struct Slot {
    version: AtomicU64,
    key: AtomicU64,
    /// Résultat (32 bits bas) et génération (32 bits hauts).
    value: AtomicU64,
}

static TABLE: [Slot; SLOTS] =
    [const { Slot { version: AtomicU64::new(0), key: AtomicU64::new(0), value: AtomicU64::new(0) } }; SLOTS];

/// Clé complète sur 64 bits, ou None si un argument sort des bornes prévues.
pub fn key(plot: usize, yield_type: usize, player: usize, flag: usize) -> Option<u64> {
    let (yield_type, player) = (yield_type as u32, player as u32);
    let player = if player == u32::MAX { 0x7f } else { player };
    if plot & 7 != 0 || plot >> 47 != 0 || yield_type >= 16 || player >= 0x7f {
        return None;
    }
    Some(((plot as u64 >> 3) << 12 | (yield_type as u64) << 8 | (player as u64) << 1 | ((flag as u8 != 0) as u64)) + 1)
}

fn slot(key: u64) -> &'static Slot {
    &TABLE[(key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SLOTS.trailing_zeros())) as usize]
}

pub fn lookup(key: u64, generation: u32) -> Option<u32> {
    let s = slot(key);
    let v1 = s.version.load(Ordering::Acquire);
    if v1 & 1 != 0 {
        return None;
    }
    let k = s.key.load(Ordering::Relaxed);
    let value = s.value.load(Ordering::Relaxed);
    fence(Ordering::Acquire);
    if s.version.load(Ordering::Relaxed) != v1 || k != key || (value >> 32) as u32 != generation {
        return None;
    }
    Some(value as u32)
}

pub fn store(key: u64, generation: u32, result: u32) {
    let s = slot(key);
    let v = s.version.load(Ordering::Relaxed);
    if v & 1 != 0 || s.version.compare_exchange(v, v + 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        return;
    }
    fence(Ordering::Release);
    s.key.store(key, Ordering::Relaxed);
    s.value.store((generation as u64) << 32 | result as u64, Ordering::Relaxed);
    s.version.store(v + 2, Ordering::Release);
}
