//! The runtime (spec §1, §2): each player's copies of the triggers, checked in cycles.
//!
//! Everything the engine reads from or writes to the game goes through [`Game`], so the same code
//! runs in the game and in tests. It follows DET-01/02: the only inputs are the document and the
//! game state it asks for, and the order is fixed (players 0 to 7, then document order).

use crate::doc::{Action, Condition, Document, Mod, Players, Resource, SwitchDo};

/// The three stored resources, in the order [`Game::resource`] numbers them.
pub const GOLD: usize = 0;
pub const LUMBER: usize = 1;
pub const OIL: usize = 2;

/// What the engine needs from the game. Players are 0 to 7.
pub trait Game {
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
        Engine {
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
        }
    }

    fn exec(&mut self, game: &mut dyn Game, current: u8, at: usize, action: &Action) -> Flow {
        let list = usize::from(current);
        match *action {
            // The last of the two in a cycle counts; the result is given when the cycle ends.
            Action::Victory => self.results[list] = Some(true),
            Action::Defeat => self.results[list] = Some(false),
            Action::Preserve => self.lists[list][at].preserved = true,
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
            }
        }
    }

    impl Game for Fake {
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
}
