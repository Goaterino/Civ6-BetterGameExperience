//! La mémoire de la réécriture de « ce joueur peut-il construire cette amélioration ? » : table
//! amélioration → traits (le parcours par `strcmp` de l'originale, fait une fois) et lignes de
//! civilisation et de dirigeant par joueur. Commune au module Windows (`improvements.rs`) et au
//! module macOS (`improvements_mac.rs`) : la liste (nom en +0x20, trait en +0x28), le nom de
//! l'amélioration (+0x30) et les traits des lignes sont aux mêmes offsets dans les deux jeux.

use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::Mutex;

unsafe fn rd<T: Copy>(addr: usize) -> T {
    std::ptr::read_unaligned(addr as *const T)
}

/// Une amélioration et ses traits, dans l'ordre de la liste. Jamais libérée : une entrée publiée peut
/// être lue sans verrou par tous les threads.
struct Entry {
    improvement: usize,
    /// Pointeur du nom de l'amélioration au moment du calcul, revérifié à chaque appel.
    name: usize,
    traits: Box<[usize]>,
}

/// Lignes de civilisation et de dirigeant d'un joueur, valables pour sa configuration `pc`.
pub struct PlayerRows {
    pub pc: usize,
    pub civ: usize,
    pub leader: usize,
}

const SLOTS: usize = 1024; // puissance de 2, bien plus que les ~110 améliorations vues en partie
const MAX_ENTRIES: usize = SLOTS / 2;
const PLAYERS: usize = 64;

/// Mémoires d'une partie, lues sans verrou. On en crée une nouvelle quand la liste des entrées
/// (nom, trait) change d'adresse ou de taille, ou à chaque nouvelle partie ; l'ancienne est
/// abandonnée sans être libérée, puisqu'un autre thread peut encore la lire.
pub struct Memo {
    list: (usize, usize),
    slots: [AtomicPtr<Entry>; SLOTS],
    pub entries: AtomicUsize,
    pub players: [AtomicPtr<PlayerRows>; PLAYERS],
}

pub static MEMO: AtomicPtr<Memo> = AtomicPtr::new(std::ptr::null_mut());
/// Sérialise les écritures (rares) ; les lectures n'en ont pas besoin.
static WRITE: Mutex<()> = Mutex::new(());

fn write_lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Abandonne les mémoires : appelé à chaque nouvelle partie (DllCreateGameContext).
pub fn reset() {
    let _w = write_lock();
    MEMO.store(std::ptr::null_mut(), Ordering::Release);
}

pub fn memo(list: (usize, usize)) -> &'static Memo {
    let m = MEMO.load(Ordering::Acquire);
    if !m.is_null() && unsafe { (*m).list } == list {
        return unsafe { &*m };
    }
    let _w = write_lock();
    let m = MEMO.load(Ordering::Acquire);
    if !m.is_null() && unsafe { (*m).list } == list {
        return unsafe { &*m };
    }
    let fresh: &'static Memo = Box::leak(Box::new(Memo {
        list,
        slots: [const { AtomicPtr::new(std::ptr::null_mut()) }; SLOTS],
        entries: AtomicUsize::new(0),
        players: [const { AtomicPtr::new(std::ptr::null_mut()) }; PLAYERS],
    }));
    MEMO.store(fresh as *const Memo as *mut Memo, Ordering::Release);
    fresh
}

fn slot(improvement: usize) -> usize {
    (improvement >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - SLOTS.trailing_zeros())
}

unsafe fn same_cstr(a: usize, b: usize) -> bool {
    let (a, b) = (a as *const u8, b as *const u8);
    let mut i = 0;
    loop {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
        i += 1;
    }
}

/// Le parcours par `strcmp` de l'originale : traits des entrées dont le nom est celui de l'amélioration.
unsafe fn scan(list: (usize, usize), name: usize) -> Vec<usize> {
    let mut traits = Vec::new();
    let mut e = list.0;
    while e != list.1 {
        let entry = rd::<usize>(e);
        if same_cstr(rd::<usize>(entry + 0x20), name) {
            traits.push(rd::<usize>(entry + 0x28));
        }
        e += 8;
    }
    traits
}

pub enum Traits {
    Cached(&'static [usize]),
    Fresh(Vec<usize>),
}

impl std::ops::Deref for Traits {
    type Target = [usize];
    fn deref(&self) -> &[usize] {
        match self {
            Traits::Cached(t) => t,
            Traits::Fresh(t) => t,
        }
    }
}

pub unsafe fn traits_of(m: &'static Memo, improvement: usize) -> Traits {
    let name = rd::<usize>(improvement + 0x30);
    let mut i = slot(improvement);
    loop {
        let e = m.slots[i].load(Ordering::Acquire);
        if e.is_null() {
            break;
        }
        let e = &*e;
        if e.improvement == improvement {
            if e.name == name {
                return Traits::Cached(&e.traits);
            }
            // Même adresse, autre nom : objet réutilisé sans changement de liste. On ne mémorise pas.
            return Traits::Fresh(scan(m.list, name));
        }
        i = (i + 1) & (SLOTS - 1);
    }
    let traits = scan(m.list, name);
    let _w = write_lock();
    if m.entries.load(Ordering::Relaxed) >= MAX_ENTRIES {
        return Traits::Fresh(traits);
    }
    let mut i = slot(improvement);
    loop {
        let e = m.slots[i].load(Ordering::Acquire);
        if e.is_null() {
            let e: &'static Entry = Box::leak(Box::new(Entry { improvement, name, traits: traits.into() }));
            m.slots[i].store(e as *const Entry as *mut Entry, Ordering::Release);
            m.entries.fetch_add(1, Ordering::Relaxed);
            return Traits::Cached(&e.traits);
        }
        if (*e).improvement == improvement {
            return Traits::Fresh(traits); // inséré entre-temps par un autre thread
        }
        i = (i + 1) & (SLOTS - 1);
    }
}

/// La valeur est-elle dans le vecteur `[begin, end)` de pointeurs ?
pub unsafe fn contains(begin: usize, end: usize, value: usize) -> bool {
    let mut p = begin;
    while p != end {
        if rd::<usize>(p) == value {
            return true;
        }
        p += 8;
    }
    false
}
