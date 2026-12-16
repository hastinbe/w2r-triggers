//! The runtime (spec §1, §2): each player's copies of the triggers, checked in cycles.
//!
//! Everything the engine reads from or writes to the game goes through [`Game`], so the same code
//! runs in the game and in tests. It follows DET-01/02: the only inputs are the document and the
//! game state it asks for, and the order is fixed (players 0 to 7, then document order).

use crate::doc::{
    Action, Condition, Document, Location, Mod, NEUTRAL, Players, Resource, SwitchDo, UnitFilter,
    Units,
};

/// The three stored resources, in the order [`Game::resource`] numbers them.
pub const GOLD: usize = 0;
pub const LUMBER: usize = 1;
pub const OIL: usize = 2;

/// A living unit (not dying or dead), as the engine sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Its place in the game's unit array.
    pub slot: u16,
    /// Its unit type id.
    pub kind: u8,
    /// 0 to 7, or 15 for the neutral player.
    pub owner: u8,
    /// Its tile: the top-left of its footprint (UNI-03).
    pub x: u8,
    pub y: u8,
    /// One of [`crate::doc::LAND`], [`crate::doc::SEA`], [`crate::doc::AIR`]; a building is land.
    pub layer: u8,
    /// Built or trained to the end; a building under construction is not.
    pub finished: bool,
    /// Inside a transport or a building.
    pub inside: bool,
}

/// What the engine needs to know of a unit type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitKind {
    /// Its footprint in tiles.
    pub width: u8,
    pub height: u8,
    pub building: bool,
    pub worker: bool,
}

/// What the engine needs from the game. Players are 0 to 7.
pub trait Game {
    /// Calls `each` for every living unit, in unit-array order (DET-02).
    fn units(&self, each: &mut dyn FnMut(&Unit));
    fn unit_kind(&self, kind: u8) -> UnitKind;
    /// Kills the unit in the slot as combat would, with no killer.
    fn kill(&mut self, slot: u16);
    /// Creates a unit for `owner` on the free tile nearest to the one given, as the game places a
    /// trained unit. False when it made none.
    fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> bool;
    /// The map's width and height in tiles.
    fn map_side(&self) -> u8;
    /// The player's slot is in use, by a human, a computer or a passive computer.
    fn present(&self, player: u8) -> bool;
    /// The player's slot is in use by a human or a computer and has no match result (RUN-05).
    fn in_game(&self, player: u8) -> bool;
    fn is_human(&self, player: u8) -> bool;
    fn resource(&self, player: u8, which: usize) -> u32;
    fn set_resource(&mut self, player: u8, which: usize, value: u32);
    /// Ends the match for the player with a victory or a defeat (LDR-06). After it the player is
    /// no longer [`Game::in_game`].
    fn set_result(&mut self, player: u8, victory: bool);
    /// The game's synced random seed, read once at the start (DET-03).
    fn seed(&self) -> u32;
}

/// One trigger as one player runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Copy {
    trigger: usize,
    running: bool,
    preserved: bool,
    done: bool,
    pc: usize,
}

pub struct Engine {
    doc: Document,
    started: bool,
    lists: [Vec<Copy>; 8],
    wait: [u32; 8],
    /// The place in `lists[p]` of the copy whose Wait `wait[p]` is.
    wait_owner: [Option<usize>; 8],
    elapsed: u32,
    cycle_in: i64,
    switches: [bool; 256],
    /// By id; 0, anywhere, is never set (LOC-01).
    locations: [Option<Location>; 256],
    rng: u32,
    finished: [bool; 8],
    /// What this cycle's actions decided for each player: `Some(true)` is a victory.
    results: [Option<bool>; 8],
    /// How many cycles have run, and how many times a trigger's actions started: for the log.
    pub cycles: u64,
    pub fired: u64,
}

enum Flow {
    Next,
    Stop,
}

impl Engine {
    pub fn new(doc: Document) -> Self {
        let mut locations = [None; 256];
        for location in &doc.locations {
            locations[usize::from(location.id)] = Some(*location);
        }
        Engine {
            locations,
            doc,
            started: false,
            lists: Default::default(),
            wait: [0; 8],
            wait_owner: [None; 8],
            elapsed: 0,
            cycle_in: 0,
            switches: [false; 256],
            rng: 0,
            finished: [false; 8],
            results: [None; 8],
            cycles: 0,
            fired: 0,
        }
    }

    /// RUN-09: the game's own victory and defeat rules are to be off for this match.
    pub fn rules_off(&self) -> bool {
        self.doc.rules_off
    }

    pub fn started(&self) -> bool {
        self.started
    }

    pub fn elapsed(&self) -> u32 {
        self.elapsed
    }

    /// How many trigger copies each player holds.
    pub fn copies(&self) -> [usize; 8] {
        core::array::from_fn(|p| self.lists[p].len())
    }

    pub fn switch(&self, id: u16) -> bool {
        self.switches[usize::from(id) - 1]
    }

    /// RUN-02: the first step of the match.
    fn start(&mut self, game: &dyn Game) {
        self.started = true;
        // xorshift32 never leaves 0, so a zero seed gets a fixed non-zero one.
        self.rng = match game.seed() {
            0 => 0x9E37_79B9,
            seed => seed,
        };
        for (index, trigger) in self.doc.triggers.iter().enumerate() {
            for p in 0..8u8 {
                if trigger.owners & (1 << p) != 0 && game.in_game(p) {
                    self.lists[usize::from(p)].push(Copy {
                        trigger: index,
                        running: false,
                        preserved: false,
                        done: false,
                        pc: 0,
                    });
                }
            }
        }
    }

    /// DET-03.
    fn next_random(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn in_game(&self, game: &dyn Game, p: u8) -> bool {
        !self.finished[usize::from(p)] && game.in_game(p)
    }

    /// RUN-03: call once after each game step. `ticks` is the step's length.
    pub fn on_step(&mut self, game: &mut dyn Game, ticks: u32) {
        if !self.started {
            self.start(game);
        }
        // RUN-04: a player who left or has a result runs nothing more.
        for p in 0..8u8 {
            let i = usize::from(p);
            if !self.finished[i] && !game.in_game(p) {
                self.finish(p);
            }
        }
        self.elapsed = self.elapsed.saturating_add(ticks);
        let mut due = false;
        for wait in &mut self.wait {
            if *wait > 0 {
                *wait = wait.saturating_sub(ticks);
                due |= *wait == 0;
            }
        }
        self.cycle_in -= i64::from(ticks);
        if self.cycle_in <= 0 || due {
            self.run_cycle(game);
            self.cycle_in = i64::from(self.doc.cycle_ticks);
        }
    }

    fn finish(&mut self, p: u8) {
        let i = usize::from(p);
        self.finished[i] = true;
        self.lists[i].clear();
        self.wait[i] = 0;
        self.wait_owner[i] = None;
    }

    /// The end of a cycle (spec §2 `settle`): one victory makes every other player still in the
    /// game lose, and each player with a result leaves.
    fn settle(&mut self, game: &mut dyn Game) {
        let mut results = core::mem::take(&mut self.results);
        if results.contains(&Some(true)) {
            for q in 0..8u8 {
                if self.in_game(game, q) && results[usize::from(q)].is_none() {
                    results[usize::from(q)] = Some(false);
                }
            }
        }
        for q in 0..8u8 {
            if let Some(victory) = results[usize::from(q)] {
                game.set_result(q, victory);
                self.finish(q);
            }
        }
    }

    fn run_cycle(&mut self, game: &mut dyn Game) {
        self.cycles += 1;
        for p in 0..8u8 {
            if !self.in_game(game, p) {
                continue;
            }
            for at in 0..self.lists[usize::from(p)].len() {
                self.run_copy(game, p, at);
            }
        }
        self.settle(game);
    }

    fn run_copy(&mut self, game: &mut dyn Game, current: u8, at: usize) {
        let list = usize::from(current);
        let copy = self.lists[list][at].clone();
        if copy.done {
            return;
        }
        let trigger = copy.trigger;
        if !copy.running {
            let conditions = &self.doc.triggers[trigger].conditions;
            // A trigger with no conditions never runs (spec §2).
            if conditions.is_empty() || !conditions.iter().all(|c| self.holds(game, current, c)) {
                return;
            }
            self.lists[list][at].running = true;
            self.lists[list][at].pc = 0;
            self.fired += 1;
        }
        let count = self.doc.triggers[trigger].actions.len();
        while self.lists[list][at].pc < count {
            let action = self.doc.triggers[trigger].actions[self.lists[list][at].pc].clone();
            if let Flow::Stop = self.exec(game, current, at, &action) {
                // Resume here next cycle; the conditions are not checked again.
                return;
            }
            self.lists[list][at].pc += 1;
        }
        let copy = &mut self.lists[list][at];
        copy.running = false;
        if !copy.preserved {
            copy.done = true;
        }
    }

    /// The players a `Players` value names now, in order (PLY-01).
    fn players(&self, game: &dyn Game, current: u8, who: Players) -> Vec<u8> {
        match who {
            Players::P(p) => vec![p],
            Players::Current => vec![current],
            Players::All => (0..8).filter(|&p| self.in_game(game, p)).collect(),
            Players::Humans => (0..8)
                .filter(|&p| self.in_game(game, p) && game.is_human(p))
                .collect(),
            Players::Computers => (0..8)
                .filter(|&p| self.in_game(game, p) && !game.is_human(p))
                .collect(),
            Players::Neutral => vec![NEUTRAL],
        }
    }

    /// LOC-02: any tile of the unit's footprint is inside the rectangle, and its layer is one of
    /// the location's. A unit inside a transport or a building is in no location. Location 0 is
    /// anywhere, and there a unit inside something counts too.
    fn is_in(&self, game: &dyn Game, unit: &Unit, location: u8) -> bool {
        let Some(l) = self.locations[usize::from(location)] else {
            return true;
        };
        if unit.inside || unit.layer & l.layers == 0 {
            return false;
        }
        let kind = game.unit_kind(unit.kind);
        let (x, y) = (u16::from(unit.x), u16::from(unit.y));
        x < u16::from(l.right)
            && x + u16::from(kind.width.max(1)) > u16::from(l.left)
            && y < u16::from(l.bottom)
            && y + u16::from(kind.height.max(1)) > u16::from(l.top)
    }

    /// The living units of `owners` that match the filter and are in the location, in unit-array
    /// order.
    fn matching(
        &self,
        game: &dyn Game,
        owners: &[u8],
        filter: UnitFilter,
        location: u8,
    ) -> Vec<Unit> {
        let mut found = Vec::new();
        game.units(&mut |unit| {
            if !owners.contains(&unit.owner) {
                return;
            }
            let fits = match filter {
                UnitFilter::Type(kind) => unit.kind == kind,
                UnitFilter::Any => true,
                UnitFilter::Men => !game.unit_kind(unit.kind).building,
                UnitFilter::Buildings => game.unit_kind(unit.kind).building,
                UnitFilter::Workers => game.unit_kind(unit.kind).worker,
            };
            if fits && self.is_in(game, unit, location) {
                found.push(*unit);
            }
        });
        found
    }

    /// A selection for an action (UNI-01, UNI-02): finished or not, the first `count`. A unit
    /// inside a transport or a building is left out, anywhere included.
    fn selection(&self, game: &dyn Game, current: u8, units: Units) -> Vec<Unit> {
        let owners = self.players(game, current, units.player);
        let mut found = self.matching(game, &owners, units.unit, units.location);
        found.retain(|unit| !unit.inside);
        if units.count != 0 {
            found.truncate(usize::from(units.count));
        }
        found
    }

    /// LOC-03: the middle of a location; of the map for anywhere.
    fn center(&self, game: &dyn Game, location: u8) -> (u8, u8) {
        match self.locations[usize::from(location)] {
            Some(l) => (
                ((u16::from(l.left) + u16::from(l.right)) / 2) as u8,
                ((u16::from(l.top) + u16::from(l.bottom)) / 2) as u8,
            ),
            None => (game.map_side() / 2, game.map_side() / 2),
        }
    }

    fn holds(&self, game: &dyn Game, current: u8, condition: &Condition) -> bool {
        match *condition {
            Condition::Always => true,
            Condition::Never => false,
            Condition::Elapsed { cmp, n } => cmp.holds(u64::from(self.elapsed), u64::from(n)),
            Condition::Switch { switch, set } => self.switch(switch) == set,
            Condition::Accumulate {
                player,
                cmp,
                n,
                resource,
            } => {
                let kinds: &[usize] = match resource {
                    Resource::Gold => &[GOLD],
                    Resource::Lumber => &[LUMBER],
                    Resource::Oil => &[OIL],
                    Resource::All => &[GOLD, LUMBER, OIL],
                };
                let total: u64 = self
                    .players(game, current, player)
                    .iter()
                    .flat_map(|&p| kinds.iter().map(move |&k| (p, k)))
                    .map(|(p, k)| u64::from(game.resource(p, k)))
                    .sum();
                cmp.holds(total, u64::from(n))
            }
            Condition::Command {
                player,
                cmp,
                n,
                unit,
                location,
            } => {
                let owners = self.players(game, current, player);
                // UNI-02: conditions count finished units only.
                let count = self
                    .matching(game, &owners, unit, location)
                    .iter()
                    .filter(|unit| unit.finished)
                    .count();
                cmp.holds(count as u64, u64::from(n))
            }
        }
    }

    fn exec(&mut self, game: &mut dyn Game, current: u8, at: usize, action: &Action) -> Flow {
        let list = usize::from(current);
        match *action {
            // The last of the two in a cycle counts; the result is given when the cycle ends.
            Action::Victory => self.results[list] = Some(true),
            Action::Defeat => self.results[list] = Some(false),
            Action::Preserve => self.lists[list][at].preserved = true,
            Action::Create {
                count,
                unit,
                location,
                player,
            } => {
                let owner = self.players(game, current, player)[0];
                if game.present(owner) {
                    let (x, y) = self.center(game, location);
                    // Fewer when there is no room: the first one that cannot be placed ends it.
                    for _ in 0..count {
                        if !game.create(x, y, unit, owner) {
                            break;
                        }
                    }
                }
            }
            Action::Kill(units) => {
                // Chosen first, then killed: a death does not change who was selected.
                for unit in self.selection(game, current, units) {
                    game.kill(unit.slot);
                }
            }
            Action::Comment => {}
            Action::Wait(n) => {
                if self.wait_owner[list] == Some(at) {
                    if self.wait[list] > 0 {
                        return Flow::Stop;
                    }
                    self.wait_owner[list] = None;
                    return Flow::Next;
                }
                // Another copy of this player waits: stall.
                if self.wait_owner[list].is_some() {
                    return Flow::Stop;
                }
                if n == 0 {
                    return Flow::Next;
                }
                self.wait[list] = n;
                self.wait_owner[list] = Some(at);
                return Flow::Stop;
            }
            Action::Switch { switch, what } => {
                let i = usize::from(switch) - 1;
                self.switches[i] = match what {
                    SwitchDo::Set => true,
                    SwitchDo::Clear => false,
                    SwitchDo::Toggle => !self.switches[i],
                    SwitchDo::Random => self.next_random() & 1 == 1,
                };
            }
            Action::Resources {
                player,
                modify,
                n,
                resource,
            } => {
                let kinds: &[usize] = match resource {
                    Resource::Gold => &[GOLD],
                    Resource::Lumber => &[LUMBER],
                    Resource::Oil => &[OIL],
                    Resource::All => &[GOLD, LUMBER, OIL],
                };
                for p in self.players(game, current, player) {
                    for &k in kinds {
                        // VAR-04: read unsigned, the result kept inside the value's size.
                        let value = game.resource(p, k);
                        let new = match modify {
                            Mod::Set => n,
                            Mod::Add => value.saturating_add(n),
                            Mod::Subtract => value.saturating_sub(n),
                        };
                        game.set_resource(p, k, new);
                    }
                }
            }
        }
        Flow::Next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::parse_document;

    /// Two humans (players 0 and 1), a computer (2), and the rest empty.
    struct Fake {
        here: [bool; 8],
        human: [bool; 8],
        stores: [[u32; 3]; 8],
        seed: u32,
        /// Results in the order given: (player, victory).
        results: Vec<(u8, bool)>,
        units: Vec<Unit>,
        /// How many more units there is room to create.
        room: usize,
        created: Vec<(u8, u8, u8, u8)>,
    }

    impl Fake {
        fn new() -> Self {
            let mut here = [false; 8];
            here[..3].fill(true);
            let mut human = [false; 8];
            human[..2].fill(true);
            Fake {
                here,
                human,
                stores: [[1000, 500, 0]; 8],
                seed: 7,
                results: Vec::new(),
                units: Vec::new(),
                room: usize::MAX,
                created: Vec::new(),
            }
        }
    }

    /// Unit types of the fake game: 2 a worker, 58 a 2x2 building, 74 a 4x4 building.
    const FOOTMAN: u8 = 0;
    const PEASANT: u8 = 2;
    const FARM: u8 = 58;
    const HALL: u8 = 74;

    fn unit(slot: u16, kind: u8, owner: u8, x: u8, y: u8) -> Unit {
        Unit {
            slot,
            kind,
            owner,
            x,
            y,
            layer: crate::doc::LAND,
            finished: true,
            inside: false,
        }
    }

    impl Game for Fake {
        fn units(&self, each: &mut dyn FnMut(&Unit)) {
            let mut sorted = self.units.clone();
            sorted.sort_by_key(|u| u.slot);
            sorted.iter().for_each(each);
        }
        fn unit_kind(&self, kind: u8) -> UnitKind {
            let side = match kind {
                FARM => 2,
                HALL => 4,
                _ => 1,
            };
            UnitKind {
                width: side,
                height: side,
                building: side > 1,
                worker: kind == PEASANT,
            }
        }
        fn kill(&mut self, slot: u16) {
            self.units.retain(|u| u.slot != slot);
        }
        fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> bool {
            if self.room == 0 {
                return false;
            }
            self.room -= 1;
            self.created.push((x, y, kind, owner));
            let slot = 1000 - self.units.len() as u16;
            self.units.push(unit(slot, kind, owner, x, y));
            true
        }
        fn map_side(&self) -> u8 {
            96
        }
        fn present(&self, p: u8) -> bool {
            p < 4
        }
        fn in_game(&self, p: u8) -> bool {
            self.here[usize::from(p)]
        }
        fn is_human(&self, p: u8) -> bool {
            self.human[usize::from(p)]
        }
        fn resource(&self, p: u8, which: usize) -> u32 {
            self.stores[usize::from(p)][which]
        }
        fn set_resource(&mut self, p: u8, which: usize, value: u32) {
            self.stores[usize::from(p)][which] = value;
        }
        fn set_result(&mut self, p: u8, victory: bool) {
            self.results.push((p, victory));
            self.here[usize::from(p)] = false;
        }
        fn seed(&self) -> u32 {
            self.seed
        }
    }

    fn engine(extra: &str, triggers: &str) -> Engine {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{extra},"triggers":[{triggers}]}}"#
        );
        Engine::new(parse_document(json.as_bytes()).unwrap())
    }

    fn trigger(players: &str, conditions: &str, actions: &str) -> String {
        format!(r#"{{"players":[{players}],"conditions":[{conditions}],"actions":[{actions}]}}"#)
    }

    const ALWAYS: &str = r#"{"type":"cond.always"}"#;

    fn gold(player: &str, modify: &str, n: u32) -> String {
        format!(
            r#"{{"type":"act.resources","player":"{player}","mod":"{modify}","n":{n},"resource":"gold"}}"#
        )
    }

    #[test]
    fn a_trigger_runs_once_unless_it_is_preserved() {
        let once = trigger(r#""P1""#, ALWAYS, &gold("Current", "add", 10));
        let kept = trigger(
            r#""P2""#,
            ALWAYS,
            &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
        );
        let mut e = engine("", &format!("{once},{kept}"));
        let mut g = Fake::new();
        for _ in 0..5 {
            e.on_step(&mut g, 1);
        }
        assert_eq!(g.stores[0][GOLD], 1010, "once");
        assert_eq!(g.stores[1][GOLD], 1005, "every cycle");
        assert_eq!((e.cycles, e.fired, e.elapsed()), (5, 6, 5));
    }

    #[test]
    fn only_players_in_the_game_get_a_copy_and_a_leaver_stops() {
        let t = trigger(
            r#""All""#,
            ALWAYS,
            &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
        );
        let mut e = engine("", &t);
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert_eq!(e.copies(), [1, 1, 1, 0, 0, 0, 0, 0]);
        g.here[1] = false;
        e.on_step(&mut g, 1);
        assert_eq!(e.copies(), [1, 0, 1, 0, 0, 0, 0, 0]);
        // A player who comes back (it cannot happen in the game) stays out.
        g.here[1] = true;
        e.on_step(&mut g, 1);
        assert_eq!(
            [
                g.stores[0][GOLD],
                g.stores[1][GOLD],
                g.stores[2][GOLD],
                g.stores[3][GOLD]
            ],
            [1003, 1001, 1003, 1000]
        );
    }

    #[test]
    fn a_trigger_with_no_conditions_never_runs_and_all_conditions_must_hold() {
        let none = trigger(r#""P1""#, "", &gold("Current", "set", 1));
        let both = trigger(
            r#""P1""#,
            &format!(r#"{ALWAYS},{{"type":"cond.never"}}"#),
            &gold("Current", "set", 2),
        );
        let mut e = engine("", &format!("{none},{both}"));
        let mut g = Fake::new();
        for _ in 0..3 {
            e.on_step(&mut g, 1);
        }
        assert_eq!((g.stores[0][GOLD], e.fired), (1000, 0));
    }

    #[test]
    fn cycles_come_every_cycle_ticks_and_elapsed_counts_ticks() {
        let t = trigger(
            r#""P1""#,
            r#"{"type":"cond.elapsed","cmp":"atLeast","n":10}"#,
            &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
        );
        let mut e = engine(r#","cycleTicks":4"#, &t);
        let mut g = Fake::new();
        // Cycles run on steps 1, 5, 9, 13, 17: the condition first holds on step 13.
        for step in 1..=17 {
            e.on_step(&mut g, 1);
            let want = match step {
                1..=12 => 1000,
                13..=16 => 1001,
                _ => 1002,
            };
            assert_eq!(g.stores[0][GOLD], want, "step {step}");
        }
        assert_eq!(e.cycles, 5);
    }

    #[test]
    fn a_wait_holds_the_trigger_and_brings_a_cycle_when_it_ends() {
        let t = trigger(
            r#""P1""#,
            ALWAYS,
            &format!(
                r#"{},{{"type":"act.wait","n":5}},{}"#,
                gold("Current", "set", 1),
                gold("Current", "set", 2)
            ),
        );
        // A long cycle: only the Wait reaching 0 can run the second half on time.
        let mut e = engine(r#","cycleTicks":100"#, &t);
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert_eq!(g.stores[0][GOLD], 1, "the part before the wait");
        for _ in 0..4 {
            e.on_step(&mut g, 1);
            assert_eq!(g.stores[0][GOLD], 1);
        }
        e.on_step(&mut g, 1);
        assert_eq!(g.stores[0][GOLD], 2, "five ticks later");
        assert_eq!(e.cycles, 2);
    }

    #[test]
    fn a_second_wait_of_the_same_player_stalls_until_the_first_ends() {
        let first = trigger(
            r#""P1""#,
            ALWAYS,
            &format!(
                r#"{{"type":"act.wait","n":3}},{}"#,
                gold("Current", "add", 1)
            ),
        );
        let second = trigger(
            r#""P1""#,
            ALWAYS,
            &format!(
                r#"{{"type":"act.wait","n":3}},{}"#,
                gold("Current", "add", 10)
            ),
        );
        let mut e = engine("", &format!("{first},{second}"));
        let mut g = Fake::new();
        let mut seen = Vec::new();
        for _ in 0..8 {
            e.on_step(&mut g, 1);
            seen.push(g.stores[0][GOLD]);
        }
        // Step 1: the first waits. Step 4: it ends; the second starts its own 3 ticks. Step 7: it ends.
        assert_eq!(seen, [1000, 1000, 1000, 1001, 1001, 1001, 1011, 1011]);
    }

    #[test]
    fn switches_join_triggers_and_random_follows_the_seed() {
        let set = trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.switch","switch":5,"do":"set"}"#,
        );
        let then = trigger(
            r#""P2""#,
            r#"{"type":"cond.switch","switch":5,"set":true}"#,
            &gold("P3", "subtract", 5000),
        );
        let mut e = engine("", &format!("{set},{then}"));
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert!(e.switch(5));
        assert_eq!(
            g.stores[2][GOLD], 0,
            "player 2 saw the switch in the same cycle, and subtract stops at 0"
        );

        let random = trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.switch","switch":1,"do":"random"},{"type":"act.preserve"}"#,
        );
        let run = |seed: u32| {
            let mut e = engine("", &random);
            let mut g = Fake::new();
            g.seed = seed;
            (0..32)
                .map(|_| {
                    e.on_step(&mut g, 1);
                    e.switch(1)
                })
                .collect::<Vec<bool>>()
        };
        assert_eq!(run(7), run(7), "the same seed gives the same match");
        assert_ne!(run(7), run(8));
        assert!(
            run(0).iter().any(|&b| b) && run(0).iter().any(|&b| !b),
            "a zero seed still gives both values"
        );
    }

    #[test]
    fn resources_are_summed_and_changed_for_the_players_named() {
        let rich = trigger(
            r#""P1""#,
            r#"{"type":"cond.accumulate","player":"Humans","cmp":"exactly","n":3000,"resource":"all"}"#,
            r#"{"type":"act.resources","player":"Computers","mod":"add","n":4294967295,"resource":"all"},
               {"type":"act.resources","player":"All","mod":"set","n":42,"resource":"oil"}"#,
        );
        let mut e = engine("", &rich);
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        // Two humans with 1000 + 500 + 0 each make 3000.
        assert_eq!(e.fired, 1);
        assert_eq!(
            g.stores[2],
            [u32::MAX, u32::MAX, 42],
            "add stops at the top of the value"
        );
        assert_eq!(g.stores[0], [1000, 500, 42]);
        assert_eq!(
            g.stores[3],
            [1000, 500, 0],
            "a player not in the game is not in All"
        );
    }
    #[test]
    fn a_victory_ends_the_match_for_everyone_and_the_rest_lose() {
        // Player 2 wins at tick 3. Player 1's trigger, earlier in the same cycle, still runs.
        let win = trigger(
            r#""P2""#,
            r#"{"type":"cond.elapsed","cmp":"atLeast","n":3}"#,
            &format!(r#"{{"type":"act.victory"}},{}"#, gold("Current", "set", 5)),
        );
        let tick = trigger(
            r#""All""#,
            ALWAYS,
            &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
        );
        let mut e = engine("", &format!("{win},{tick}"));
        assert!(!e.rules_off(), "the test documents keep the game's rules");
        let mut g = Fake::new();
        for _ in 0..6 {
            e.on_step(&mut g, 1);
        }
        assert_eq!(
            g.results,
            [(0, false), (1, true), (2, false)],
            "players in order, each once"
        );
        assert_eq!(e.copies(), [0; 8]);
        // Actions after the victory in the same trigger ran, and so did the third player's trigger
        // in that cycle; nothing ran after it.
        assert_eq!(
            [g.stores[0][GOLD], g.stores[1][GOLD], g.stores[2][GOLD]],
            [1003, 6, 1003]
        );
    }

    #[test]
    fn a_defeat_takes_out_one_player_and_the_others_play_on() {
        let lose = trigger(
            r#""P1""#,
            r#"{"type":"cond.accumulate","player":"Current","cmp":"atMost","n":100,"resource":"lumber"}"#,
            r#"{"type":"act.defeat"}"#,
        );
        let tick = trigger(
            r#""All""#,
            ALWAYS,
            &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
        );
        let mut e = engine("", &format!("{lose},{tick}"));
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert!(g.results.is_empty());
        g.stores[0][LUMBER] = 100;
        for _ in 0..3 {
            e.on_step(&mut g, 1);
        }
        assert_eq!(g.results, [(0, false)]);
        assert_eq!(e.copies(), [0, 1, 1, 0, 0, 0, 0, 0]);
        assert_eq!([g.stores[0][GOLD], g.stores[1][GOLD]], [1002, 1004]);
    }

    #[test]
    fn the_last_of_victory_and_defeat_in_a_cycle_counts_and_two_can_win() {
        let both = trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.victory"},{"type":"act.defeat"}"#,
        );
        let mut e = engine("", &both);
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert_eq!(
            g.results,
            [(0, false)],
            "a defeat alone makes nobody else lose"
        );

        let shared = trigger(r#""P1","P2""#, ALWAYS, r#"{"type":"act.victory"}"#);
        let mut e = engine("", &shared);
        let mut g = Fake::new();
        e.on_step(&mut g, 1);
        assert_eq!(g.results, [(0, true), (1, true), (2, false)]);
    }

    #[test]
    fn the_document_says_whether_the_games_own_rules_stay() {
        let json = br#"{"format":"war2-triggers","triggers":[{"players":["P1"],"conditions":[],"actions":[]}]}"#;
        assert!(Engine::new(parse_document(json).unwrap()).rules_off());
    }
    const PLACES: &str = r#","gameRules":"keep","locations":[{"id":1,"name":"Gate","rect":[10,10,14,14],"layers":["land"]},{"id":2,"name":"Sky","rect":[0,0,96,96],"layers":["air"]}]"#;

    fn with_places(triggers: &str) -> Engine {
        let json = format!(r#"{{"format":"war2-triggers"{PLACES},"triggers":[{triggers}]}}"#);
        Engine::new(parse_document(json.as_bytes()).unwrap())
    }

    fn command(player: &str, cmp: &str, n: u32, unit: &str, location: u8) -> String {
        format!(
            r#"{{"type":"cond.command","player":"{player}","cmp":"{cmp}","n":{n},"unit":{unit},"location":{location}}}"#
        )
    }

    /// Runs one cycle of a trigger of player 1 with the condition; true when it held.
    fn held(g: &mut Fake, condition: &str) -> bool {
        let mut e = with_places(&trigger(r#""P1""#, condition, ""));
        e.on_step(g, 1);
        e.fired == 1
    }

    #[test]
    fn command_counts_finished_units_by_owner_type_and_place() {
        let mut g = Fake::new();
        g.units = vec![
            unit(5, FOOTMAN, 0, 10, 10),
            unit(6, FOOTMAN, 0, 50, 50),
            unit(7, PEASANT, 0, 13, 13),
            unit(8, FARM, 0, 20, 20),
            unit(9, FOOTMAN, 1, 11, 11),
            unit(10, HALL, 15, 30, 30),
        ];
        assert!(held(
            &mut g,
            &command("Current", "exactly", 4, r#""any""#, 0)
        ));
        assert!(held(
            &mut g,
            &command("Current", "exactly", 3, r#""men""#, 0)
        ));
        assert!(held(
            &mut g,
            &command("Current", "exactly", 1, r#""buildings""#, 0)
        ));
        assert!(held(
            &mut g,
            &command("Current", "exactly", 1, r#""workers""#, 0)
        ));
        assert!(held(&mut g, &command("Current", "exactly", 2, "0", 0)));
        assert!(
            held(&mut g, &command("Current", "exactly", 2, r#""any""#, 1)),
            "two of four are at the gate"
        );
        assert!(
            held(&mut g, &command("All", "exactly", 3, r#""any""#, 1)),
            "players in the game, summed"
        );
        assert!(held(&mut g, &command("P2", "atMost", 1, r#""any""#, 0)));
        assert!(held(
            &mut g,
            &command("Neutral", "atLeast", 1, r#""buildings""#, 0)
        ));
        assert!(!held(
            &mut g,
            &command("Current", "atLeast", 5, r#""any""#, 0)
        ));
        // An unfinished building is not counted (UNI-02).
        g.units[3].finished = false;
        assert!(held(
            &mut g,
            &command("Current", "exactly", 0, r#""buildings""#, 0)
        ));
    }

    #[test]
    fn a_unit_is_in_a_location_by_its_footprint_and_layer() {
        let mut g = Fake::new();
        let gate = |g: &mut Fake, n: u32| held(g, &command("Current", "exactly", n, r#""any""#, 1));
        // The rectangle is tiles 10 to 13: 14 is outside, and so is 9.
        g.units = vec![
            unit(1, FOOTMAN, 0, 14, 10),
            unit(2, FOOTMAN, 0, 9, 13),
            unit(3, FOOTMAN, 0, 13, 13),
        ];
        assert!(gate(&mut g, 1));
        // A 4x4 building at 7,7 covers tiles 7 to 10 and touches the corner; at 6,6 it does not.
        g.units = vec![unit(1, HALL, 0, 7, 7)];
        assert!(gate(&mut g, 1));
        g.units = vec![unit(1, HALL, 0, 6, 6)];
        assert!(gate(&mut g, 0));
        // A flier over the gate is not in a land location, and a unit inside something is in none.
        g.units = vec![
            unit(1, FOOTMAN, 0, 11, 11),
            unit(2, FOOTMAN, 0, 11, 11),
            unit(3, FOOTMAN, 0, 12, 12),
        ];
        g.units[0].layer = crate::doc::AIR;
        g.units[1].inside = true;
        assert!(gate(&mut g, 1));
        assert!(
            held(&mut g, &command("Current", "exactly", 1, r#""any""#, 2)),
            "the flier is in the air location"
        );
        assert!(
            held(&mut g, &command("Current", "exactly", 3, r#""any""#, 0)),
            "anywhere counts all three"
        );
    }

    #[test]
    fn kill_takes_the_first_units_selected_in_array_order() {
        let mut g = Fake::new();
        g.units = vec![
            unit(9, FOOTMAN, 0, 11, 11),
            unit(3, FOOTMAN, 0, 12, 12),
            unit(5, FOOTMAN, 0, 13, 13),
            unit(6, FOOTMAN, 0, 60, 60),
            unit(7, FOOTMAN, 1, 11, 11),
            unit(8, FARM, 0, 12, 12),
        ];
        g.units[5].finished = false;
        let kill = |units: &str| {
            trigger(
                r#""P1""#,
                ALWAYS,
                &format!(r#"{{"type":"act.kill","units":{units}}}"#),
            )
        };
        let mut e = with_places(&kill(
            r#"{"count":2,"unit":0,"player":"Current","location":1}"#,
        ));
        e.on_step(&mut g, 1);
        let mut left: Vec<u16> = g.units.iter().map(|u| u.slot).collect();
        left.sort();
        assert_eq!(left, [6, 7, 8, 9], "slots 3 and 5 were first");
        // An action takes unfinished units too; a unit inside something is left alone.
        g.units[0].inside = true;
        let mut e = with_places(&kill(r#"{"unit":"any","player":"All"}"#));
        e.on_step(&mut g, 1);
        let left: Vec<u16> = g.units.iter().map(|u| u.slot).collect();
        assert_eq!(left, [9]);
    }

    #[test]
    fn create_places_units_at_the_middle_and_stops_when_there_is_no_room() {
        let create = |count: u8, location: u8, player: &str| {
            trigger(
                r#""P2""#,
                ALWAYS,
                &format!(
                    r#"{{"type":"act.create","count":{count},"unit":2,"location":{location},"player":"{player}"}}"#
                ),
            )
        };
        let mut g = Fake::new();
        with_places(&create(3, 1, "Current")).on_step(&mut g, 1);
        assert_eq!(g.created, [(12, 12, PEASANT, 1); 3]);
        let mut g = Fake::new();
        with_places(&create(2, 0, "P4")).on_step(&mut g, 1);
        assert_eq!(
            g.created,
            [(48, 48, PEASANT, 3); 2],
            "anywhere is the middle of the map; a passive player can own"
        );
        let mut g = Fake::new();
        g.room = 2;
        with_places(&create(5, 1, "P1")).on_step(&mut g, 1);
        assert_eq!(g.created.len(), 2);
        let mut g = Fake::new();
        with_places(&create(5, 1, "P8")).on_step(&mut g, 1);
        assert!(
            g.created.is_empty(),
            "nothing for a player whose slot is empty"
        );
    }

    #[test]
    fn a_later_block_sees_what_an_earlier_action_did() {
        // RUN-07: the kill empties the gate, so the second trigger of the same cycle sees it empty.
        let clear = trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.kill","units":{"unit":"any","player":"Current","location":1}}"#,
        );
        let then = trigger(
            r#""P1""#,
            &command("Current", "exactly", 0, r#""any""#, 1),
            r#"{"type":"act.create","count":1,"unit":0,"location":1,"player":"Current"}"#,
        );
        let mut g = Fake::new();
        g.units = vec![unit(1, FOOTMAN, 0, 11, 11), unit(2, FOOTMAN, 0, 12, 12)];
        with_places(&format!("{clear},{then}")).on_step(&mut g, 1);
        assert_eq!(g.created, [(12, 12, FOOTMAN, 0)]);
        assert_eq!(g.units.len(), 1);
    }
}
