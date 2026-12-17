//! Sync check notes shared by Windows (sync_notes.rs) and macOS (macos_sync_notes.rs): what
//! differed for a client at a turn-end check, for `partie.lua`, and the check's repair volume.

use std::collections::HashMap;

/// Notes kept while `partie.lua` does not read them.
pub(crate) const MAX_NOTES: usize = 64;

/// The `sync_notes` setting (last occurrence wins; `on` by default).
pub(crate) fn enabled(cfg: &str) -> bool {
    cfg.lines().filter_map(|l| l.trim().strip_prefix("sync_notes=")).last().map(str::trim) != Some("off")
}

/// What a differing archive is called in the chat, or `None` for those the game repairs silently
/// all the time (AI caches, visibility, modifiers).
pub fn category(type_name: &str) -> Option<&'static str> {
    if type_name.starts_with("AI::") || type_name.starts_with("Visibility") || type_name.starts_with("DynamicModifier") {
        return None;
    }
    Some(match type_name {
        "Unit" | "Formation" | "Player::Units" => "units",
        "Control::Contract" => "contracts",
        "Map" => "map",
        t if t.starts_with("City") || t.starts_with("District") || t == "Player::Cities" => "cities",
        t if t.starts_with("Player") => "players",
        _ => "game state",
    })
}

/// The check being handled.
pub(crate) struct Check {
    player: i32,
    major: u32,
    categories: Vec<&'static str>,
    /// Objects the host has and the client not, and the other way round.
    missing: u32,
    extra: u32,
    /// Every repaired archive (silent ones included) and the bytes of their deltas.
    archives: u32,
    bytes: u64,
}

#[derive(Default)]
pub(crate) struct Notes {
    current: Option<Check>,
    /// Per client, checks in a row with a difference.
    streaks: HashMap<i32, u32>,
    /// For `partie.lua`: "player|major archives|checks in a row|missing|extra|category, category".
    notes: Vec<String>,
}

impl Notes {
    pub(crate) fn begin(&mut self, player: i32) {
        self.current = Some(Check { player, major: 0, categories: Vec::new(), missing: 0, extra: 0, archives: 0, bytes: 0 });
    }

    /// One archive's delta added to the repair.
    pub(crate) fn repaired(&mut self, bytes: u64) {
        let Some(c) = self.current.as_mut() else { return };
        c.archives += 1;
        c.bytes += bytes;
    }

    pub(crate) fn differs(&mut self, type_name: &str) {
        let Some(c) = self.current.as_mut() else { return };
        if let Some(name) = category(type_name) {
            c.major += 1;
            if !c.categories.contains(&name) {
                c.categories.push(name);
            }
        }
    }

    /// An object on one side only: `missing` on the client, otherwise extra on it.
    pub(crate) fn one_sided(&mut self, missing: bool) {
        let Some(c) = self.current.as_mut() else { return };
        if missing {
            c.missing += 1;
        } else {
            c.extra += 1;
        }
    }

    /// The check is over; `handled` is false when the handler kept it queued (nothing compared).
    /// Returns (player, repaired archives, bytes) of a handled check.
    pub(crate) fn end(&mut self, handled: bool) -> Option<(i32, u32, u64)> {
        let c = self.current.take()?;
        if !handled {
            return None;
        }
        let volume = Some((c.player, c.archives, c.bytes));
        if c.major == 0 && c.missing == 0 && c.extra == 0 {
            self.streaks.remove(&c.player);
            return volume;
        }
        let streak = self.streaks.entry(c.player).or_insert(0);
        *streak += 1;
        if self.notes.len() < MAX_NOTES {
            self.notes.push(format!("{}|{}|{streak}|{}|{}|{}", c.player, c.major, c.missing, c.extra, c.categories.join(", ")));
        }
        volume
    }

    pub(crate) fn take(&mut self) -> String {
        std::mem::take(&mut self.notes).join(";")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_and_major_archives() {
        for silent in ["AI::CityBuild", "AI::CultureAi", "Visibility::Instance", "DynamicModifier"] {
            assert_eq!(category(silent), None, "{silent}");
        }
        assert_eq!(category("Unit"), Some("units"));
        assert_eq!(category("Player::Units"), Some("units"));
        assert_eq!(category("Control::Contract"), Some("contracts"));
        assert_eq!(category("City"), Some("cities"));
        assert_eq!(category("PlayerCulture"), Some("players"));
        assert_eq!(category("Game::Instance"), Some("game state"));
    }

    #[test]
    fn notes_only_major_differences() {
        let mut n = Notes::default();
        n.begin(3);
        n.differs("AI::CityBuild");
        n.differs("Visibility::Instance");
        n.end(true);
        assert_eq!(n.take(), "", "silent repairs are not noted");
        n.begin(3);
        n.differs("Unit");
        n.differs("Unit");
        n.differs("Control::Contract");
        n.differs("AI::Operation");
        n.end(true);
        n.begin(3);
        n.differs("City");
        n.end(true);
        assert_eq!(n.take(), "3|3|1|0|0|units, contracts;3|1|2|0|0|cities");
        n.begin(3);
        n.differs("Unit");
        n.end(false);
        assert_eq!(n.take(), "", "a check kept queued was not compared");
        n.begin(3);
        n.end(true);
        n.begin(3);
        n.differs("Unit");
        n.end(true);
        assert_eq!(n.take(), "3|1|1|0|0|units", "a clean check ends the streak");
    }

    /// Every repaired archive counts in the volume, silent ones too; a check kept queued gives none.
    #[test]
    fn volume_of_a_check() {
        let mut n = Notes::default();
        n.begin(6);
        n.differs("AI::CityBuild");
        n.repaired(70_000);
        n.differs("Unit");
        n.repaired(1_000);
        assert_eq!(n.end(true), Some((6, 2, 71_000)));
        n.begin(6);
        n.repaired(5);
        assert_eq!(n.end(false), None);
        n.begin(2);
        assert_eq!(n.end(true), Some((2, 0, 0)), "a clean check still reports");
        n.repaired(9);
        assert_eq!(n.end(true), None, "outside a check nothing is counted");
    }

    #[test]
    fn objects_on_one_side_are_noted() {
        let mut n = Notes::default();
        n.begin(1);
        n.differs("AI::Operation");
        n.one_sided(true);
        n.one_sided(true);
        n.one_sided(false);
        n.end(true);
        assert_eq!(n.take(), "1|0|1|2|1|", "noted even without a major repair");
        n.one_sided(true);
        assert_eq!(n.take(), "", "outside a check nothing is counted");
    }

    #[test]
    fn setting() {
        assert!(enabled(""));
        assert!(!enabled("sync_notes=off\r\n"));
        assert!(enabled("sync_notes=off\nsync_notes=on\n"), "the last occurrence wins");
    }
}
