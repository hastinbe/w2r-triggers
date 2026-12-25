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
    /// The slot of the unit made for each `UNIT` entry.
    placed: Vec<Option<u16>>,
    /// Briefings shown as (title, text, background), and the next scenario last named.
    briefings: Vec<(String, String, u8)>,
    objectives: Vec<Vec<String>>,
    next: String,
    /// How many more units there is room to create.
    room: usize,
    created: Vec<(u8, u8, u8, u8)>,
    made: u16,
    removed: Vec<u16>,
    /// (slot, order id, x, y, target slot).
    orders: Vec<(u16, u8, u8, u8, Option<u16>)>,
    /// (player, text, yellow, seconds).
    texts: Vec<(u8, String, bool, u8)>,
    notes: Vec<String>,
    /// `allies[a][b]`: a treats b as an ally.
    allies: [[bool; 8]; 8],
    /// `vision[a][b]`: b sees what a sees.
    vision: [[bool; 8]; 8],
    /// (player, left, top, right, bottom).
    revealed: Vec<(u8, u8, u8, u8, u8)>,
    /// Kills and razings of each player.
    kills: [(u32, u32); 8],
    /// Bits of the spells each player knows.
    known: [u32; 8],
    /// (player, table, id, allow).
    allowed: Vec<(u8, Allow, u8, bool)>,
    /// What is left in each resource unit, by slot.
    left: Vec<(u16, u32)>,
    invincible: Vec<u16>,
    /// What the countdown display was last told.
    shown: Option<u32>,
    cleared: Vec<(Terrain, u8, u8, u8, u8)>,
    ai: Vec<(u8, u8)>,
    cues: Vec<String>,
    paused: Vec<bool>,
    /// The objectives each player's HUD shows, and each time the game was told, as (player, lines).
    hud: [Vec<String>; 8],
    hud_told: Vec<(u8, Vec<String>)>,
    full_told: Vec<(u8, Vec<String>)>,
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
            placed: Vec::new(),
            briefings: Vec::new(),
            objectives: Vec::new(),
            next: String::new(),
            room: usize::MAX,
            created: Vec::new(),
            made: 0,
            removed: Vec::new(),
            orders: Vec::new(),
            texts: Vec::new(),
            notes: Vec::new(),
            allies: [[false; 8]; 8],
            vision: [[false; 8]; 8],
            revealed: Vec::new(),
            kills: [(0, 0); 8],
            known: [0; 8],
            allowed: Vec::new(),
            left: Vec::new(),
            invincible: Vec::new(),
            shown: None,
            cleared: Vec::new(),
            ai: Vec::new(),
            cues: Vec::new(),
            paused: Vec::new(),
            hud: Default::default(),
            hud_told: Vec::new(),
            full_told: Vec::new(),
        }
    }
}

/// Unit types of the fake game: 2 a worker, 58 a 2x2 building, 74 a 4x4 building.
const FOOTMAN: u8 = 0;
const PEASANT: u8 = 2;
const MAGE: u8 = 14;
const FARM: u8 = 58;
const HALL: u8 = 74;
const KNIGHT: u8 = 8;
/// A gold mine: one tile in the fake game.
const MINE: u8 = 92;
/// A dragon: the fake game cannot turn a land unit into one.
const DRAGON: u8 = 44;

fn unit(slot: u16, kind: u8, owner: u8, x: u8, y: u8) -> Unit {
    Unit {
        slot,
        serial: 100 + u32::from(slot),
        kind,
        owner,
        x,
        y,
        layer: crate::doc::LAND,
        hp: 40,
        mana: 0,
        finished: true,
        inside: false,
        cargo: CARGO_NONE,
    }
}

impl Game for Fake {
    fn briefing(&mut self, _player: u8, words: &BriefingWords) {
        self.briefings.push((
            words.title.clone(),
            words.text.clone(),
            words.background,
        ));
        self.objectives.push(words.objectives.clone());
    }
    fn next_scenario(&mut self, file: &str) {
        self.next = file.to_owned();
    }
    fn placed(&self, index: u16) -> Option<u16> {
        self.placed.get(usize::from(index)).copied().flatten()
    }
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
            max_hp: match kind {
                KNIGHT => 90,
                _ if side > 1 => 400,
                _ => 60,
            },
            mana: kind == MAGE,
            resource: kind == MINE,
        }
    }
    fn unit(&self, slot: u16) -> Option<Unit> {
        self.units.iter().find(|u| u.slot == slot).copied()
    }
    fn kill(&mut self, slot: u16) {
        self.units.retain(|u| u.slot != slot);
    }
    fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> Option<u16> {
        if self.room == 0 {
            return None;
        }
        self.room -= 1;
        self.created.push((x, y, kind, owner));
        self.made += 1;
        let slot = 1000 - self.made;
        let mut new = unit(slot, kind, owner, x, y);
        // A serial no other unit has had, as the game's counter gives.
        new.serial = 5000 + u32::from(self.made);
        self.units.push(new);
        Some(slot)
    }
    fn remove(&mut self, slot: u16) {
        self.removed.push(slot);
        self.units.retain(|u| u.slot != slot);
    }
    fn relocate(&mut self, slot: u16, x: u8, y: u8) -> bool {
        match self.units.iter_mut().find(|u| u.slot == slot) {
            Some(u) => {
                (u.x, u.y) = (x, y);
                true
            }
            None => false,
        }
    }
    fn give(&mut self, slot: u16, owner: u8) {
        if let Some(u) = self.units.iter_mut().find(|u| u.slot == slot) {
            u.owner = owner;
        }
    }
    fn order(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>) {
        self.orders.push((slot, order, x, y, target));
    }
    fn cast(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>) {
        self.orders.push((slot, order, x, y, target));
    }
    fn set_hp(&mut self, slot: u16, hp: u16) {
        if let Some(u) = self.units.iter_mut().find(|u| u.slot == slot) {
            u.hp = hp;
        }
    }
    fn note(&mut self, text: &str) {
        self.notes.push(text.to_owned());
    }
    fn set_mana(&mut self, slot: u16, mana: u8) {
        if let Some(u) = self.units.iter_mut().find(|u| u.slot == slot) {
            u.mana = mana;
        }
    }
    fn text(&mut self, player: u8, text: &str, yellow: bool, seconds: u8) {
        self.texts.push((player, text.to_owned(), yellow, seconds));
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
    fn mem(&self, value: Mem, p: u8) -> u32 {
        match value {
            Mem::Kills => self.kills[usize::from(p)].0,
            Mem::Razings => self.kills[usize::from(p)].1,
            Mem::Race => u32::from(p & 1),
            Mem::UnitsAlive => self.units.iter().filter(|u| u.owner == p).count() as u32,
            _ => 0,
        }
    }
    fn allied(&self, a: u8, b: u8) -> bool {
        self.allies[usize::from(a)][usize::from(b)]
    }
    fn set_allied(&mut self, a: u8, b: u8, allied: bool) {
        self.allies[usize::from(a)][usize::from(b)] = allied;
    }
    fn set_vision(&mut self, a: u8, b: u8, share: bool) {
        self.vision[usize::from(a)][usize::from(b)] = share;
    }
    fn reveal(&mut self, player: u8, left: u8, top: u8, right: u8, bottom: u8) {
        self.revealed.push((player, left, top, right, bottom));
    }
    fn spell_known(&self, player: u8, bit: u8) -> bool {
        self.known[usize::from(player & 7)] & (1 << bit) != 0
    }
    fn spell_cost(&self, order: u8) -> u8 {
        order
    }
    fn set_allowed(&mut self, player: u8, what: Allow, id: u8, allow: bool) {
        self.allowed.push((player, what, id, allow));
    }
    fn transform(&mut self, slot: u16, kind: u8) -> bool {
        match self.units.iter_mut().find(|u| u.slot == slot) {
            Some(u) if kind != DRAGON => {
                u.kind = kind;
                true
            }
            _ => false,
        }
    }
    fn resource_left(&self, slot: u16) -> u32 {
        self.left.iter().find(|l| l.0 == slot).map_or(0, |l| l.1)
    }
    fn set_resource_left(&mut self, slot: u16, amount: u32) {
        self.left.retain(|l| l.0 != slot);
        self.left.push((slot, amount));
    }
    fn invincible(&self, slot: u16) -> bool {
        self.invincible.contains(&slot)
    }
    fn set_invincible(&mut self, slot: u16, on: bool) {
        self.invincible.retain(|&s| s != slot);
        if on {
            self.invincible.push(slot);
        }
    }
    fn timer(&mut self, ticks: Option<u32>) {
        self.shown = ticks;
    }
    fn clear_terrain(&mut self, what: Terrain, left: u8, top: u8, right: u8, bottom: u8) {
        self.cleared.push((what, left, top, right, bottom));
    }
    fn start_ai(&mut self, player: u8, script: u8) -> bool {
        self.ai.push((player, script));
        true
    }
    fn center_view(&mut self, player: u8, x: u8, y: u8) {
        self.cues.push(format!("center {player} {x},{y}"));
    }
    fn ping(&mut self, player: u8, x: u8, y: u8) {
        self.cues.push(format!("ping {player} {x},{y}"));
    }
    fn play_sound(&mut self, player: u8, name: &str) {
        self.cues.push(format!("sound {player} {name}"));
    }
    fn set_paused(&mut self, on: bool) {
        self.paused.push(on);
    }
    fn objectives(&mut self, player: u8, lines: &[String]) {
        self.hud[usize::from(player)] = lines.to_vec();
        self.hud_told.push((player, lines.to_vec()));
    }
    fn objectives_full(&mut self, player: u8, lines: &[String]) {
        self.full_told.push((player, lines.to_vec()));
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
fn inspect_says_what_ran_and_what_each_trigger_waits_on() {
    let once = trigger(r#""P1""#, ALWAYS, &gold("Current", "add", 10));
    let never = trigger(r#""P1""#, &format!(r#"{ALWAYS},{{"type":"cond.never"}}"#), &gold("Current", "add", 1));
    let mut e = engine("", &format!("{once},{never}"));
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    let lines = e.inspect(&g, 0);
    assert_eq!(
        lines,
        [
            "Step 1",
            "Fired, newest first:",
            "  step 1: Trigger 1 P1",
            "Trigger 1 P1: done, ran 1x",
            "Trigger 2 P1: waits on condition 2 (Never)"
        ]
    );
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
fn an_action_that_does_nothing_says_so_once() {
    // An empty selection looks like an action that worked; the log line is what tells them apart.
    let kill = trigger(
        r#""P1""#,
        ALWAYS,
        r#"{"type":"act.kill","units":{"unit":"any","player":"Current","location":1}},{"type":"act.preserve"}"#,
    );
    let mut g = Fake::new();
    let mut e = with_places(&kill);
    for step in 1..=5 {
        e.on_step(&mut g, step);
    }
    assert_eq!(g.notes.len(), 1, "once, not each cycle: {:?}", g.notes);
    assert!(g.notes[0].contains("act.kill") && g.notes[0].contains("no unit was selected"), "{:?}", g.notes);
    g.units = vec![unit(1, FOOTMAN, 0, 11, 11)];
    let mut e = with_places(&kill);
    e.on_step(&mut g, 1);
    assert_eq!(g.notes.len(), 1, "a kill that found a unit says nothing");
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

const VARS: &str = r#","locations":[{"id":1,"name":"Gate","rect":[10,10,14,14]},{"id":2,"name":"Far","rect":[60,60,62,62]}],
    "vars":[{"name":"wave","initial":3},{"name":"score","scope":"player"},{"name":"debt","signed":true,"initial":-5}],
    "unitVars":[{"name":"Hero"},{"name":"Scout","scope":"player"}]"#;

/// An engine with the variables above and one trigger of player 1 that runs once.
fn scripted(actions: &str) -> Engine {
    engine(VARS, &trigger(r#""P1""#, ALWAYS, actions))
}

fn set_var(var: &str, modify: &str, n: i64) -> String {
    format!(r#"{{"type":"act.var","var":"{var}","mod":"{modify}","n":{n}}}"#)
}

#[test]
fn variables_follow_the_arithmetic_rules() {
    let run = |actions: &str| {
        let mut e = scripted(actions);
        e.on_step(&mut Fake::new(), 1);
        e
    };
    // Unsigned: add and multiply wrap, subtract stops at 0.
    assert_eq!(
        run(&set_var("wave", "add", 4294967295)).var("wave", 0),
        Some(2)
    );
    assert_eq!(
        run(&set_var("wave", "subtract", 10)).var("wave", 0),
        Some(0)
    );
    assert_eq!(
        run(&set_var("wave", "multiply", 2147483648)).var("wave", 0),
        Some(2147483648)
    );
    assert_eq!(run(&set_var("wave", "divide", 2)).var("wave", 0), Some(1));
    assert_eq!(run(&set_var("wave", "mod", 2)).var("wave", 0), Some(1));
    // Divide and mod by 0 leave the value.
    assert_eq!(run(&set_var("wave", "divide", 0)).var("wave", 0), Some(3));
    assert_eq!(run(&set_var("debt", "mod", 0)).var("debt", 0), Some(-5));
    // Signed: everything wraps, divide goes toward zero, mod keeps the dividend's sign.
    assert_eq!(run(&set_var("debt", "divide", 2)).var("debt", 0), Some(-2));
    assert_eq!(run(&set_var("debt", "mod", 3)).var("debt", 0), Some(-2));
    assert_eq!(
        run(&set_var("debt", "subtract", 2147483647)).var("debt", 0),
        Some(2147483644),
        "-5 - (2^31 - 1) wraps"
    );
    assert_eq!(
        run(&format!(
            "{},{}",
            set_var("debt", "set", -2147483648),
            set_var("debt", "divide", -1)
        ))
        .var("debt", 0),
        Some(-2147483648),
        "the one division that overflows wraps"
    );
}

#[test]
fn per_player_variables_and_value_references() {
    // Every human gets 7; then player 2 alone gets 2 more; the global one takes player 2's.
    let mut e = scripted(
        r#"{"type":"act.var","var":"score","player":"Humans","mod":"set","n":7},
           {"type":"act.var","var":"score","player":"P2","mod":"add","n":2},
           {"type":"act.var","var":"wave","mod":"set","n":{"var":"score","player":"P2"}},
           {"type":"act.var","var":"score","mod":"add","n":{"var":"wave"}},
           {"type":"act.resources","player":"Current","mod":"set","n":{"var":"score"},"resource":"gold"},
           {"type":"act.resources","player":"Current","mod":"set","n":{"var":"debt"},"resource":"oil"}"#,
    );
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(
        [e.var("score", 0), e.var("score", 1), e.var("score", 2)],
        [Some(16), Some(9), Some(0)],
        "the computer is not in Humans; no player means the current one"
    );
    assert_eq!(e.var("wave", 5), Some(9), "a global variable is one value");
    assert_eq!(g.stores[0][GOLD], 16);
    assert_eq!(
        g.stores[0][OIL], 0,
        "a negative number for a game value is 0"
    );

    // cond.var compares signed values as signed, and against another variable.
    let fires = |condition: &str| {
        let mut e = engine(VARS, &trigger(r#""P1""#, condition, ""));
        e.on_step(&mut Fake::new(), 1);
        e.fired == 1
    };
    assert!(fires(
        r#"{"type":"cond.var","var":"debt","cmp":"atMost","n":-5}"#
    ));
    assert!(!fires(
        r#"{"type":"cond.var","var":"debt","cmp":"atLeast","n":0}"#
    ));
    assert!(fires(
        r#"{"type":"cond.var","var":"wave","cmp":"atLeast","n":{"var":"debt"}}"#
    ));
    assert!(fires(
        r#"{"type":"cond.var","var":"score","player":"P2","cmp":"exactly","n":0}"#
    ));
    assert!(fires(
        r#"{"type":"cond.elapsed","cmp":"atMost","n":{"var":"wave"}}"#
    ));
}

#[test]
fn a_wait_and_a_count_can_come_from_a_variable() {
    let mut e = scripted(
        r#"{"type":"act.wait","n":{"var":"wave"}},
           {"type":"act.create","count":{"var":"wave"},"unit":0,"location":1,"player":"Current"},
           {"type":"act.var","var":"wave","mod":"set","n":0},
           {"type":"act.create","count":{"var":"wave"},"unit":2,"location":1,"player":"Current"},
           {"type":"act.var","var":"wave","mod":"set","n":900},
           {"type":"act.kill","units":{"count":{"var":"wave"},"unit":0,"player":"Current"}}"#,
    );
    let mut g = Fake::new();
    for _ in 0..3 {
        e.on_step(&mut g, 1);
        assert!(g.created.is_empty());
    }
    e.on_step(&mut g, 1);
    assert_eq!(
        g.created.len(),
        3,
        "three ticks later, three footmen and no peasant"
    );
    // A count over 255 is 255, which is more than there are; 0 would have meant all as well.
    assert!(g.units.is_empty());
}

#[test]
fn copies_take_a_random_number_a_count_or_a_field() {
    let roll = |seed: u32| {
        let mut e = engine(
            VARS,
            &trigger(
                r#""P1""#,
                ALWAYS,
                r#"{"type":"act.var.copy","var":"debt","from":{"random":[-3,3]}},{"type":"act.preserve"}"#,
            ),
        );
        let mut g = Fake::new();
        g.seed = seed;
        (0..200)
            .map(|_| {
                e.on_step(&mut g, 1);
                e.var("debt", 0).unwrap()
            })
            .collect::<Vec<i64>>()
    };
    let seen = roll(7);
    assert_eq!(seen, roll(7));
    assert!(seen.iter().all(|n| (-3..=3).contains(n)));
    for n in -3..=3 {
        assert!(seen.contains(&n), "{n} comes up");
    }

    let mut g = Fake::new();
    g.units = vec![
        unit(4, FOOTMAN, 0, 11, 11),
        unit(5, FOOTMAN, 0, 12, 12),
        unit(6, PEASANT, 0, 70, 20),
    ];
    g.units[2].hp = 17;
    let mut e = scripted(
        r#"{"type":"act.var.copy","var":"wave","from":{"count":{"unit":"men","player":"Current","location":1}}},
           {"type":"act.var.copy","var":"debt","from":{"unit":"Hero","field":"hp"}},
           {"type":"act.uvar.set","var":"Hero","pick":"first","units":{"unit":2,"player":"Current"}},
           {"type":"act.var.copy","var":"score","from":{"unit":"Hero","field":"x"}},
           {"type":"act.var.copy","var":"score","player":"P2","from":{"unit":"Hero","field":"hp"}},
           {"type":"act.var.copy","var":"score","player":"P3","from":{"var":"debt"}}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(e.var("wave", 0), Some(2));
    assert_eq!(
        e.var("debt", 0),
        Some(-5),
        "an empty unit variable leaves the target"
    );
    assert_eq!([e.var("score", 0), e.var("score", 1)], [Some(70), Some(17)]);
    assert_eq!(
        e.var("score", 2),
        Some(0),
        "-5 into an unsigned variable is 0"
    );
}

#[test]
fn a_text_goes_to_the_current_player_with_its_numbers_filled_in() {
    let say = r#"{"type":"act.var","var":"score","mod":"add","n":40},
                 {"type":"act.text","text":"Wave {wave}, you {score}, P1 {score:P1}, owed {debt} {{x}}","colour":"yellow","seconds":5},
                 {"type":"act.preserve"}"#;
    let mut e = engine(VARS, &trigger(r#""P1","P2""#, ALWAYS, say));
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(
        g.texts,
        [
            (0, "Wave 3, you 40, P1 40, owed -5 {x}".to_owned(), true, 5),
            (1, "Wave 3, you 40, P1 40, owed -5 {x}".to_owned(), true, 5),
        ]
    );
    // Cut at 199 bytes after the numbers are in.
    let long = format!(
        r#"{{"type":"act.var","var":"wave","mod":"set","n":4000000000}},{{"type":"act.text","text":"{}{{wave}}"}}"#,
        "x".repeat(195)
    );
    let mut e = scripted(&long);
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.texts[0].1, format!("{}4000", "x".repeat(195)));
    assert_eq!((g.texts[0].2, g.texts[0].3), (false, 8));
}

const SET_HERO: &str =
    r#"{"type":"act.uvar.set","var":"Hero","pick":"first","units":{"unit":0,"player":"Current"}}"#;

fn pick(how: &str, units: &str) -> String {
    format!(r#"{{"type":"act.uvar.set","var":"Hero","pick":"{how}","units":{units}}}"#)
}

/// The slot the variable `Hero` holds after one cycle of the actions.
fn hero_after(g: &mut Fake, actions: &str) -> Option<u16> {
    let all = format!(
        r#"{actions},{{"type":"act.var.copy","var":"wave","from":{{"unit":"Hero","field":"x"}}}},{{"type":"act.kill","units":{{"var":"Hero"}}}}"#
    );
    let before: Vec<u16> = g.units.iter().map(|u| u.slot).collect();
    scripted(&all).on_step(g, 1);
    before
        .into_iter()
        .find(|slot| !g.units.iter().any(|u| u.slot == *slot))
}

#[test]
fn a_unit_variable_is_set_by_each_way_of_picking() {
    let field = || {
        let mut g = Fake::new();
        g.units = vec![
            unit(9, FOOTMAN, 0, 10, 10),
            unit(3, FOOTMAN, 0, 13, 13),
            unit(5, FOOTMAN, 0, 12, 11),
            unit(6, FOOTMAN, 0, 12, 13),
            unit(7, FOOTMAN, 1, 12, 12),
        ];
        g.units[0].hp = 60;
        g.units[2].hp = 60;
        g.units[1].hp = 9;
        g.units[3].hp = 9;
        g
    };
    let at_gate = r#"{"unit":0,"player":"Current","location":1}"#;
    assert_eq!(hero_after(&mut field(), &pick("first", at_gate)), Some(3));
    // The gate's centre is 12,12: slots 5 and 6 are one tile away, and 5 comes first.
    assert_eq!(hero_after(&mut field(), &pick("nearest", at_gate)), Some(5));
    assert_eq!(hero_after(&mut field(), &pick("mostHp", at_gate)), Some(5));
    assert_eq!(hero_after(&mut field(), &pick("leastHp", at_gate)), Some(3));
    // Anywhere is measured from the middle of the map (48,48).
    assert_eq!(
        hero_after(
            &mut field(),
            &pick("nearest", r#"{"unit":0,"player":"Current"}"#)
        ),
        Some(3)
    );
    let random = hero_after(&mut field(), &pick("random", at_gate));
    assert_eq!(random, hero_after(&mut field(), &pick("random", at_gate)));
    assert!([3, 5, 6, 9].contains(&random.unwrap()));
    // No match empties the variable.
    assert_eq!(
        hero_after(
            &mut field(),
            &format!(
                "{SET_HERO},{}",
                pick("first", r#"{"unit":2,"player":"Current"}"#)
            )
        ),
        None
    );
}

#[test]
fn a_unit_variable_is_empty_once_its_unit_is_gone() {
    let alive =
        |want: bool| format!(r#"{{"type":"cond.unit.alive","unit":"Hero","alive":{want}}}"#);
    let set = trigger(r#""P1""#, ALWAYS, SET_HERO);
    let living = trigger(
        r#""P1""#,
        &alive(true),
        &format!(r#"{},{{"type":"act.preserve"}}"#, gold("Current", "add", 1)),
    );
    let gone = trigger(
        r#""P1""#,
        &format!(
            r#"{},{{"type":"cond.elapsed","cmp":"atLeast","n":2}}"#,
            alive(false)
        ),
        &format!(
            r#"{},{{"type":"act.preserve"}}"#,
            gold("Current", "add", 100)
        ),
    );
    let mut e = engine(VARS, &format!("{set},{living},{gone}"));
    let mut g = Fake::new();
    g.units = vec![unit(4, FOOTMAN, 0, 11, 11)];
    e.on_step(&mut g, 1);
    e.on_step(&mut g, 1);
    assert_eq!(g.stores[0][GOLD], 1002);
    // Another unit takes the slot at once: a new serial, so the variable does not hold it.
    g.units[0].serial += 1;
    e.on_step(&mut g, 1);
    assert_eq!(g.stores[0][GOLD], 1102);
    // A change of owner does not empty it.
    let mut e = engine(VARS, &format!("{set},{living}"));
    let mut g = Fake::new();
    g.units = vec![unit(4, FOOTMAN, 0, 11, 11)];
    e.on_step(&mut g, 1);
    g.units[0].owner = 2;
    e.on_step(&mut g, 1);
    assert_eq!(g.stores[0][GOLD], 1002);
}

#[test]
fn conditions_look_at_the_unit_a_variable_holds() {
    let fires = |g: &mut Fake, condition: &str| {
        let set = trigger(
            r#""P1""#,
            ALWAYS,
            &format!(
                r#"{SET_HERO},{{"type":"act.uvar.set","var":"Scout","pick":"first","units":{{"unit":14,"player":"All"}}}}"#
            ),
        );
        let mut e = engine(
            VARS,
            &format!("{set},{}", trigger(r#""P1""#, condition, "")),
        );
        e.on_step(g, 1);
        e.fired == 2
    };
    let mut g = Fake::new();
    g.units = vec![unit(4, FOOTMAN, 0, 11, 11), unit(8, MAGE, 0, 70, 70)];
    g.units[0].hp = 30;
    g.units[1].mana = 85;
    let c = |rest: &str| format!(r#"{{"type":"cond.unit.{rest}}}"#);
    assert!(fires(&mut g, &c(r#"in","unit":"Hero","location":1"#)));
    assert!(!fires(&mut g, &c(r#"in","unit":"Hero","location":2"#)));
    assert!(fires(&mut g, &c(r#"in","unit":"Scout","location":0"#)));
    assert!(fires(&mut g, &c(r#"type","unit":"Hero","is":0"#)));
    assert!(fires(&mut g, &c(r#"type","unit":"Hero","is":"men""#)));
    assert!(!fires(&mut g, &c(r#"type","unit":"Hero","is":"workers""#)));
    assert!(fires(
        &mut g,
        &c(r#"owner","unit":"Hero","player":"Humans""#)
    ));
    assert!(!fires(&mut g, &c(r#"owner","unit":"Hero","player":"P2""#)));
    assert!(fires(
        &mut g,
        &c(r#"hp","unit":"Hero","cmp":"exactly","n":30"#)
    ));
    // 30 of 60 is 50 percent.
    assert!(fires(
        &mut g,
        &c(r#"hp","unit":"Hero","cmp":"exactly","n":50,"percent":true"#)
    ));
    assert!(fires(
        &mut g,
        &c(r#"mana","unit":"Scout","cmp":"atLeast","n":85"#)
    ));
    assert!(
        fires(&mut g, &c(r#"mana","unit":"Hero","cmp":"exactly","n":0"#)),
        "a unit with no mana has 0"
    );
    assert!(!fires(&mut g, &c(r#"same","unit":"Hero","other":"Scout""#)));
    assert!(fires(&mut g, &c(r#"same","unit":"Hero","other":"Hero""#)));
    // UV-04: with the variable empty every one of them is false, but "not alive".
    g.units.remove(0);
    assert!(!fires(&mut g, &c(r#"in","unit":"Hero","location":0"#)));
    assert!(!fires(
        &mut g,
        &c(r#"hp","unit":"Hero","cmp":"atLeast","n":0"#)
    ));
    assert!(!fires(&mut g, &c(r#"same","unit":"Hero","other":"Hero""#)));
    assert!(fires(&mut g, &c(r#"alive","unit":"Hero","alive":false"#)));
}

#[test]
fn create_keeps_its_first_unit_and_copies_and_clears_work() {
    let mut g = Fake::new();
    let mut e = scripted(
        r#"{"type":"act.create","count":2,"unit":0,"location":2,"player":"P2","keep":"Hero"},
           {"type":"act.uvar.copy","var":"Scout","from":"Hero"},
           {"type":"act.uvar.clear","var":"Hero"},
           {"type":"act.kill","units":{"var":"Hero"}},
           {"type":"act.give","units":{"var":"Scout"},"to":"Current"},
           {"type":"act.create","count":1,"unit":0,"location":2,"player":"P8","keep":{"var":"Scout","player":"P2"}}"#,
    );
    e.on_step(&mut g, 1);
    // Both live (the cleared variable killed nothing); the first one made is player 1's now.
    let owners: Vec<(u16, u8)> = g.units.iter().map(|u| (u.slot, u.owner)).collect();
    assert_eq!(owners, [(999, 0), (998, 1)]);
}

#[test]
fn give_changes_the_owner_of_what_is_selected() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, FOOTMAN, 0, 11, 11),
        unit(2, FOOTMAN, 0, 50, 50),
        unit(3, FARM, 2, 12, 12),
    ];
    scripted(
        r#"{"type":"act.give","units":{"unit":"any","player":"All","location":1},"to":"Neutral"},
           {"type":"act.give","units":{"unit":"any","player":"Current"},"to":"P7"}"#,
    )
    .on_step(&mut g, 1);
    let owners: Vec<u8> = g.units.iter().map(|u| u.owner).collect();
    assert_eq!(
        owners,
        [15, 0, 15],
        "nothing goes to a player whose slot is empty"
    );
}

#[test]
fn orders_go_to_a_place_or_after_a_unit() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, FOOTMAN, 0, 20, 20),
        unit(2, FOOTMAN, 0, 21, 20),
        unit(8, MAGE, 1, 70, 71),
    ];
    let order = |rest: &str| {
        format!(r#"{{"type":"act.order","units":{{"unit":0,"player":"Current"}},"order":{rest}}}"#)
    };
    let actions = [
        r#"{"type":"act.uvar.set","var":"Hero","pick":"first","units":{"unit":14,"player":"P2"}}"#
            .to_owned(),
        order(r#""move","location":1"#),
        order(r#""patrol","location":0"#),
        order(r#""attack","location":2"#),
        order(r#""attack","target":"Hero""#),
        order(r#""follow","target":"Hero""#),
        order(r#""stop""#),
        order(r#""stand""#),
        order(r#""board","target":"Hero""#),
        order(r#""unload""#),
        // An empty target gives no order, and a unit is not sent after itself.
        order(r#""attack","target":"Scout""#),
        r#"{"type":"act.order","units":{"var":"Hero"},"order":"follow","target":"Hero"}"#
            .to_owned(),
    ]
    .join(",");
    scripted(&actions).on_step(&mut g, 1);
    let first: Vec<(u8, u8, u8, Option<u16>)> = g
        .orders
        .iter()
        .filter(|o| o.0 == 1)
        .map(|o| (o.1, o.2, o.3, o.4))
        .collect();
    assert_eq!(
        first,
        [
            (3, 12, 12, None),
            (5, 48, 48, None),
            (8, 61, 61, None),
            (8, 70, 71, Some(8)),
            (6, 70, 71, Some(8)),
            (2, 20, 20, None),
            (13, 20, 20, None),
            (3, 70, 71, Some(8)),
            (29, 20, 20, None),
        ]
    );
    assert_eq!(g.orders.len(), 18, "the same nine for the second footman");
}

#[test]
fn hit_points_stay_between_one_and_the_most_and_mana_in_a_byte() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, FOOTMAN, 0, 20, 20),
        unit(2, FARM, 0, 30, 30),
        unit(8, MAGE, 0, 70, 71),
    ];
    let hp = |unit: &str, modify: &str, n: u32, percent: bool| {
        format!(
            r#"{{"type":"act.hp","units":{{"unit":{unit},"player":"Current"}},"mod":"{modify}","n":{n},"percent":{percent}}}"#
        )
    };
    let run = |g: &mut Fake, actions: &str| scripted(actions).on_step(g, 1);
    let hps = |g: &Fake| g.units.iter().map(|u| u.hp).collect::<Vec<u16>>();
    run(&mut g, &hp("0", "subtract", 1000, false));
    assert_eq!(hps(&g), [1, 40, 40], "never below 1");
    run(&mut g, &hp(r#""any""#, "add", 1000, false));
    assert_eq!(hps(&g), [60, 400, 60], "never over the type's most");
    // A percent is of the most, rounded down: half of 60 and of 400, then a quarter off.
    run(&mut g, &hp(r#""any""#, "set", 50, true));
    assert_eq!(hps(&g), [30, 200, 30]);
    run(&mut g, &hp(r#""any""#, "subtract", 25, true));
    assert_eq!(hps(&g), [15, 100, 15]);
    run(&mut g, &hp("0", "set", 0, true));
    assert_eq!(hps(&g)[0], 1, "0 percent is still 1");

    let mana = |modify: &str, n: u32| {
        format!(
            r#"{{"type":"act.mana","units":{{"unit":"any","player":"Current"}},"mod":"{modify}","n":{n}}}"#
        )
    };
    run(&mut g, &mana("set", 200));
    run(&mut g, &mana("add", 100));
    let manas = |g: &Fake| g.units.iter().map(|u| u.mana).collect::<Vec<u8>>();
    assert_eq!(
        manas(&g),
        [0, 0, 255],
        "only the unit with mana, kept in a byte"
    );
    run(&mut g, &mana("subtract", 300));
    assert_eq!(manas(&g), [0, 0, 0]);
}

#[test]
fn a_location_can_be_moved_onto_a_unit() {
    let mut g = Fake::new();
    g.units = vec![unit(1, PEASANT, 0, 40, 3), unit(2, FOOTMAN, 0, 41, 4)];
    // The gate (4x4, centre 12,12) moves so its centre is the peasant's tile: 38..42 by 1..5.
    let mut e = scripted(
        r#"{"type":"act.location","location":1,"to":{"unit":2,"player":"Current"}},
           {"type":"act.var.copy","var":"wave","from":{"count":{"unit":"any","player":"Current","location":1}}},
           {"type":"act.create","count":1,"unit":0,"location":1,"player":"Current"},
           {"type":"act.location","location":2,"to":{"unit":58,"player":"Current"}}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(e.var("wave", 0), Some(2));
    assert_eq!(g.created, [(40, 3, FOOTMAN, 0)]);
    // Moved off the map's edge, its centre is still a tile of the map for a create.
    g.units = vec![unit(1, PEASANT, 0, 0, 0)];
    g.created.clear();
    let mut e = engine(
        r#","locations":[{"id":1,"name":"Wide","rect":[0,0,30,30]},{"id":2,"name":"Dot","rect":[5,5,6,6]}]"#,
        &trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.location","location":1,"to":{"unit":2,"player":"Current"}},
               {"type":"act.create","count":1,"unit":0,"location":1,"player":"Current"},
               {"type":"act.kill","units":{"unit":"any","player":"Current","location":2}}"#,
        ),
    );
    e.on_step(&mut g, 1);
    assert_eq!(g.created, [(0, 0, FOOTMAN, 0)]);
    assert_eq!(g.units.len(), 2, "the other location stayed where it was");
}

#[test]
fn remove_takes_units_out_and_move_puts_men_at_a_place() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, FOOTMAN, 0, 20, 20),
        unit(2, PEASANT, 0, 21, 20),
        unit(3, FARM, 0, 30, 30),
        unit(4, FOOTMAN, 1, 40, 40),
    ];
    let mut e = scripted(
        r#"{"type":"act.uvar.set","var":"Hero","pick":"first","units":{"unit":2,"player":"Current"}},
           {"type":"act.move","units":{"unit":"any","player":"Current"},"location":2},
           {"type":"act.var.copy","var":"wave","from":{"count":{"unit":"any","player":"Current","location":2}}},
           {"type":"act.remove","units":{"unit":0,"player":"All"}},
           {"type":"act.remove","units":{"var":"Hero"}},
           {"type":"act.remove","units":{"var":"Hero"}}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(
        e.var("wave", 0),
        Some(2),
        "the two men are at the far place, 61,61"
    );
    assert_eq!(
        g.removed,
        [1, 4, 2],
        "each once: the variable is empty after the first"
    );
    let left: Vec<(u16, u8, u8)> = g.units.iter().map(|u| (u.slot, u.x, u.y)).collect();
    assert_eq!(left, [(3, 30, 30)], "the building did not move");
}

/// The test variables with every optional feature this engine runs.
fn featured(conditions: &str, actions: &str) -> Engine {
    engine(
        &format!(r#","requires":["timer","invincible","commandMost"]{VARS}"#),
        &trigger(r#""P1""#, conditions, actions),
    )
}

fn slots(g: &Fake) -> Vec<u16> {
    let mut slots: Vec<u16> = g.units.iter().map(|u| u.slot).collect();
    slots.sort_unstable();
    slots
}

#[test]
fn where_filters_narrow_a_selection_before_the_count() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, PEASANT, 0, 5, 5),
        unit(2, PEASANT, 0, 6, 5),
        unit(3, PEASANT, 0, 7, 5),
        unit(4, FOOTMAN, 0, 8, 5),
        unit(5, FARM, 0, 20, 20),
        unit(6, MAGE, 0, 9, 5),
    ];
    g.units[0].cargo = CARGO_GOLD;
    g.units[1].cargo = CARGO_LUMBER;
    g.units[1].hp = 10;
    g.units[3].hp = 30;
    g.units[4].finished = false;
    g.units[5].mana = 200;
    let count = |filters: &str| {
        let mut e = scripted(&format!(
            r#"{{"type":"act.var.copy","var":"wave","from":{{"count":{{"unit":"any","player":"Current","where":{filters}}}}}}}"#
        ));
        e.on_step(&mut g.clone(), 1);
        e.var("wave", 0).unwrap()
    };
    assert_eq!(count("[]"), 6);
    assert_eq!(count(r#"[{"carrying":"gold"}]"#), 1);
    assert_eq!(count(r#"[{"carrying":"any"}]"#), 2);
    assert_eq!(count(r#"[{"carrying":"none"}]"#), 4);
    assert_eq!(count(r#"[{"finished":false}]"#), 1);
    assert_eq!(count(r#"[{"type":"workers"},{"hp":"atLeast","n":40}]"#), 2);
    // 30 of 60 is 50 percent; 10 of 60 is 16.
    assert_eq!(count(r#"[{"hp":"atMost","n":50,"percent":true}]"#), 3);
    assert_eq!(count(r#"[{"mana":"atLeast","n":{"var":"wave"}}]"#), 1);
    // The count comes after the filters: the first two that pass, not two of the first two.
    let mut e = scripted(
        r#"{"type":"act.kill","units":{"count":2,"unit":"any","player":"Current","where":[{"carrying":"none"}]}}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(slots(&g), [1, 2, 5, 6]);
}

impl Clone for Fake {
    fn clone(&self) -> Self {
        let mut copy = Fake::new();
        copy.units = self.units.clone();
        copy
    }
}

#[test]
fn the_countdown_runs_a_cycle_when_it_ends() {
    let mut g = Fake::new();
    let mut e = engine(
        r#","requires":["timer"],"cycleTicks":100"#,
        &format!(
            "{},{}",
            trigger(
                r#""P1""#,
                ALWAYS,
                r#"{"type":"act.timer","mod":"set","n":30},{"type":"act.timer","mod":"add","n":5},
                   {"type":"act.timer","mod":"subtract","n":15}"#
            ),
            trigger(
                r#""P1""#,
                r#"{"type":"cond.elapsed","cmp":"atLeast","n":2},{"type":"cond.timer","cmp":"exactly","n":0}"#,
                &gold("Current", "add", 7)
            )
        ),
    );
    e.on_step(&mut g, 1);
    assert_eq!((e.timer(), g.shown), (20, Some(20)));
    for _ in 0..19 {
        e.on_step(&mut g, 1);
    }
    assert_eq!((e.timer(), g.shown, g.stores[0][GOLD]), (1, Some(1), 1000));
    // It reaches 0 long before the next cycle is due: that step runs one (RUN-08).
    e.on_step(&mut g, 1);
    assert_eq!((e.timer(), g.shown, g.stores[0][GOLD]), (0, None, 1007));
    // Paused, it stays, and is still shown.
    let mut e = engine(
        r#","requires":["timer"]"#,
        &trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.timer","mod":"set","n":9},{"type":"act.timer.pause"},{"type":"act.wait","n":5},
               {"type":"act.timer.resume"}"#,
        ),
    );
    for _ in 0..5 {
        e.on_step(&mut g, 1);
    }
    assert_eq!((e.timer(), g.shown), (9, Some(9)));
    e.on_step(&mut g, 1);
    e.on_step(&mut g, 1);
    assert_eq!(
        e.timer(),
        8,
        "resumed on the sixth step; the seventh counts"
    );
    // Subtracting more than is left stops it.
    let mut e = engine(
        r#","requires":["timer"]"#,
        &trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.timer","mod":"set","n":9},{"type":"act.timer","mod":"subtract","n":50}"#,
        ),
    );
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!((e.timer(), g.shown), (0, None));
}

#[test]
fn alliances_decide_the_groups_and_the_conditions_on_them() {
    let mut g = Fake::new();
    g.here[3] = true;
    // Player 1 allies with the computers (3 and 4 here), both ways; then drops player 4 one way.
    let mut e = scripted(
        r#"{"type":"act.alliance","player":"Current","with":"Computers","do":"ally"},
           {"type":"act.alliance","player":"Current","with":"P4","do":"enemy","mutual":false},
           {"type":"act.vision","player":"Current","with":"Allies","do":"share","mutual":false},
           {"type":"act.var","var":"score","player":"Allies","mod":"set","n":1},
           {"type":"act.var","var":"score","player":"Foes","mod":"set","n":2}"#,
    );
    e.on_step(&mut g, 1);
    assert!(g.allies[0][2] && g.allies[2][0] && g.allies[3][0]);
    assert!(!g.allies[0][3] && !g.allies[0][1]);
    assert!(g.vision[0][2] && !g.vision[2][0] && !g.vision[0][3]);
    let scores: Vec<i64> = (0..4).map(|p| e.var("score", p).unwrap()).collect();
    assert_eq!(
        scores,
        [0, 2, 1, 2],
        "player 3 is an ally; 2 and 4 are foes"
    );
    let holds = |g: &Fake, conditions: &str| {
        let mut e = featured(conditions, &gold("Current", "set", 1));
        let mut g2 = Fake::new();
        g2.here = g.here;
        g2.allies = g.allies;
        g2.kills = g.kills;
        g2.units = g.units.clone();
        e.on_step(&mut g2, 1);
        g2.stores[0][GOLD] == 1
    };
    assert!(holds(
        &g,
        r#"{"type":"cond.opponents","player":"Current","cmp":"exactly","n":2}"#
    ));
    // Player 4 still treats player 1 as an ally, so it has two opponents as well.
    assert!(holds(
        &g,
        r#"{"type":"cond.opponents","player":"P4","cmp":"exactly","n":2}"#
    ));
    assert!(holds(
        &g,
        r#"{"type":"cond.allied","player":"P1","with":"P3","mutual":true}"#
    ));
    assert!(holds(
        &g,
        r#"{"type":"cond.allied","player":"P4","with":"P1"}"#
    ));
    assert!(!holds(
        &g,
        r#"{"type":"cond.allied","player":"P4","with":"P1","mutual":true}"#
    ));
    assert!(!holds(
        &g,
        r#"{"type":"cond.allied","player":"P1","with":"Computers"}"#
    ));
    // Kills are summed over the players named.
    g.kills[1] = (3, 1);
    g.kills[3] = (2, 0);
    assert!(holds(
        &g,
        r#"{"type":"cond.kills","player":"Foes","cmp":"exactly","n":6,"of":"both"}"#
    ));
    assert!(holds(
        &g,
        r#"{"type":"cond.kills","player":"P2","cmp":"exactly","n":1,"of":"buildings"}"#
    ));
    assert!(holds(
        &g,
        r#"{"type":"cond.kills","player":"All","cmp":"exactly","n":5,"of":"units"}"#
    ));
    // The most: more than each other player in the game; a tie is not the most.
    g.units = vec![
        unit(1, FOOTMAN, 0, 11, 11),
        unit(2, FOOTMAN, 0, 12, 11),
        unit(3, FOOTMAN, 1, 12, 12),
        unit(4, FOOTMAN, 1, 50, 50),
    ];
    let most = r#"{"type":"cond.commandMost","unit":"men","location":1}"#;
    assert!(holds(&g, most));
    assert!(!holds(&g, r#"{"type":"cond.commandMost","unit":"men"}"#));
    g.units[1].finished = false;
    assert!(!holds(&g, most), "one finished each at the gate");
}

#[test]
fn memory_values_are_read_and_the_stores_written() {
    let mut g = Fake::new();
    g.kills[2] = (4, 9);
    g.units = vec![unit(1, FOOTMAN, 1, 5, 5), unit(2, FOOTMAN, 1, 6, 5)];
    let mut e = engine(
        VARS,
        &trigger(
            r#""P1""#,
            r#"{"type":"cond.mem","value":"unitsAlive","player":"P2","cmp":"exactly","n":2},
               {"type":"cond.mem","value":"gold","cmp":"atLeast","n":1000},
               {"type":"cond.mem","value":"race","player":"P2","cmp":"exactly","n":1}"#,
            r#"{"type":"act.var.copy","var":"wave","from":{"mem":"razings","player":"P3"}},
               {"type":"act.var.copy","var":"score","from":{"mem":"lumber"}},
               {"type":"act.mem","value":"gold","mod":"subtract","n":5000},
               {"type":"act.mem","value":"oil","player":"Humans","mod":"add","n":{"var":"wave"}}"#,
        ),
    );
    e.on_step(&mut g, 1);
    assert_eq!((e.var("wave", 0), e.var("score", 0)), (Some(9), Some(500)));
    assert_eq!(g.stores[0], [0, 500, 9]);
    assert_eq!(g.stores[1], [1000, 500, 9]);
}

#[test]
fn a_cast_needs_the_research_unless_it_is_free() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, MAGE, 0, 5, 5),
        unit(2, FOOTMAN, 0, 9, 9),
        unit(3, FOOTMAN, 1, 30, 30),
    ];
    g.units[0].mana = 240;
    let setup = r#"{"type":"act.uvar.set","var":"Hero","pick":"first","units":{"unit":14,"player":"Current"}},
                   {"type":"act.uvar.set","var":"Scout","pick":"first","units":{"unit":0,"player":"Current"}}"#;
    let lust = r#"{"type":"act.cast","caster":"Hero","spell":"bloodlust","target":"Scout"}"#;
    // Not researched: nothing.
    let mut e = scripted(&format!("{setup},{lust}"));
    e.on_step(&mut g, 1);
    assert!(g.orders.is_empty());
    // Researched (Bloodlust is bit 11): the order goes to the caster, at the target.
    g.known[0] = 1 << 11;
    let mut e = scripted(&format!(
        r#"{setup},{lust},
           {{"type":"act.cast","caster":"Hero","spell":"blizzard","location":2}},
           {{"type":"act.cast","caster":"Hero","spell":"blizzard","location":2,"free":true}},
           {{"type":"act.cast","caster":"Hero","spell":"raiseDead","free":true}},
           {{"type":"act.cast","caster":"Scout","spell":"haste","target":"Hero","free":true}},
           {{"type":"act.uvar.clear","var":"Scout"}},{lust}"#
    ));
    e.on_step(&mut g, 1);
    assert_eq!(
        g.orders,
        [
            (1, 49, 9, 9, Some(2)),
            // Blizzard is not researched, so only the free one is cast: at the far place.
            (1, 47, 61, 61, None),
            // A spell with no target is cast where the caster stands.
            (1, 50, 5, 5, None),
            // A unit with no mana gets the order too; the game drops it.
            (2, 53, 5, 5, Some(1)),
        ],
        "and nothing for an empty target"
    );
    // Free: the caster is given what the casts cost (the fake game's cost is the order id),
    // up to a full 255.
    assert_eq!(g.units[0].mana, 255);
    assert_eq!(g.units[1].mana, 0, "a unit with no mana gets none");
}

#[test]
fn invincible_mine_transform_reveal_and_allow() {
    let mut g = Fake::new();
    g.units = vec![
        unit(1, FOOTMAN, 0, 5, 5),
        unit(2, FOOTMAN, 0, 6, 5),
        unit(3, MINE, NEUTRAL, 40, 40),
        unit(4, FARM, 0, 20, 20),
    ];
    g.units[0].hp = 30;
    g.left = vec![(3, 40_000), (4, 77)];
    g.invincible = vec![2];
    let mut e = featured(
        ALWAYS,
        r#"{"type":"act.invincible","units":{"unit":0,"player":"Current"},"do":"toggle"},
           {"type":"act.invincible","units":{"unit":58,"player":"Current"},"do":"on"},
           {"type":"act.invincible","units":{"unit":58,"player":"Current"},"do":"on"},
           {"type":"act.mine","units":{"unit":"any","player":"Neutral"},"mod":"subtract","n":15000},
           {"type":"act.mine","units":{"unit":"any","player":"Current"},"mod":"set","n":5},
           {"type":"act.transform","units":{"unit":0,"player":"Current"},"to":8},
           {"type":"act.transform","units":{"unit":58,"player":"Current"},"to":44},
           {"type":"act.reveal","players":"Humans","location":2},
           {"type":"act.reveal","players":"P3","location":0},
           {"type":"act.allow","player":"Humans","what":"upgrade","id":3,"allow":false},
           {"type":"act.allow","player":"P3","what":"spell","id":"bloodlust","allow":true}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(
        g.invincible,
        [1, 4],
        "one toggled on, one off, the farm on once"
    );
    // Only a unit that holds a resource is changed.
    assert_eq!(g.left, [(4, 77), (3, 25_000)]);
    // A knight has 90 hit points to a footman's 60: 30 becomes 45, 40 becomes 60.
    let men: Vec<(u8, u16)> = g.units[..2].iter().map(|u| (u.kind, u.hp)).collect();
    assert_eq!(men, [(KNIGHT, 45), (KNIGHT, 60)]);
    assert_eq!(
        g.units[3].kind, FARM,
        "what the game cannot do leaves the unit"
    );
    assert_eq!(
        g.revealed,
        [(0, 60, 60, 62, 62), (1, 60, 60, 62, 62), (2, 0, 0, 96, 96)]
    );
    assert_eq!(
        g.allowed,
        [
            (0, Allow::Upgrade, 3, false),
            (1, Allow::Upgrade, 3, false),
            (2, Allow::Spell, 11, true)
        ]
    );
    // A location moved off the map reveals only what is left of it on the map; none, nothing.
    let mut g = Fake::new();
    g.units = vec![unit(1, PEASANT, 0, 0, 95), unit(2, FOOTMAN, 0, 95, 0)];
    let mut e = scripted(
        r#"{"type":"act.location","location":1,"to":{"unit":2,"player":"Current"}},
           {"type":"act.reveal","players":"Current","location":1}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(g.revealed, [(0, 0, 93, 2, 96)]);
}

#[test]
fn a_placed_unit_is_in_its_variable_from_the_start() {
    let mut g = Fake::new();
    g.units = vec![unit(4, FOOTMAN, 0, 5, 5), unit(9, KNIGHT, 1, 9, 9)];
    // Entry 0 made no unit (a start location), entry 1 the knight, entry 2 a unit since dead.
    g.placed = vec![None, Some(9), Some(77)];
    let mut e = engine(
        r#","unitVars":[{"name":"Boss","placed":1},{"name":"None","placed":0},
                        {"name":"Gone","placed":2},{"name":"Far","placed":40}]"#,
        r#"{"players":["P1"],
            "conditions":[{"type":"cond.unit.alive","unit":"Boss","alive":true},
                          {"type":"cond.unit.owner","unit":"Boss","player":"P2"},
                          {"type":"cond.unit.alive","unit":"None","alive":false},
                          {"type":"cond.unit.alive","unit":"Gone","alive":false},
                          {"type":"cond.unit.alive","unit":"Far","alive":false}],
            "actions":[{"type":"act.kill","units":{"var":"Boss"}}]}"#,
    );
    e.on_step(&mut g, 1);
    assert_eq!(g.units.iter().map(|u| u.slot).collect::<Vec<_>>(), [4]);
}

#[test]
fn briefings_and_the_next_scenario() {
    let mut g = Fake::new();
    let mut e = engine(
        r#","vars":[{"name":"wave","initial":3},{"name":"score","scope":"player","initial":7}],
            "briefing":{"title":"Dawn {wave}","text":"Hold the bridge.\nScore {score}.","background":"orc","objectives":["Hold the bridge","Keep {score} footmen alive"]}"#,
        r#"{"players":["P1"],"conditions":[{"type":"cond.always"}],
            "actions":[{"type":"act.briefing","title":"Wave {wave}","text":"Second\nbriefing","background":"humanExpansion","objectives":["Wave {wave}"]},
                       {"type":"act.nextScenario","map":"Two.pud"}]},
           {"players":["P3"],"conditions":[{"type":"cond.always"}],
            "actions":[{"type":"act.briefing","text":"Not for a computer","background":"human"}]}"#,
    );
    assert_eq!(
        e.opening_briefing(),
        Some(BriefingWords {
            title: "Dawn 3".to_owned(),
            text: "Hold the bridge.\nScore 7.".to_owned(),
            objectives: vec!["Hold the bridge".to_owned(), "Keep 7 footmen alive".to_owned()],
            background: 1,
            music: None,
        })
    );
    e.on_step(&mut g, 1);
    // P1 is a person; P3 is not, and sees nothing.
    assert_eq!(
        g.briefings,
        [("Wave 3".to_owned(), "Second\nbriefing".to_owned(), 2)]
    );
    assert_eq!(g.objectives, [vec!["Wave 3".to_owned()]]);
    assert_eq!(g.next, "Two.pud");
}

#[test]
fn a_hud_objective_stays_within_the_hosts_line_with_its_dash() {
    use crate::doc::{MAX_HUD_OBJECTIVE, hud_line};
    assert_eq!(hud_line("Hold the bridge"), "-Hold the bridge");
    assert_eq!(hud_line("- Hold the bridge"), "- Hold the bridge");
    for len in [MAX_HUD_OBJECTIVE - 1, MAX_HUD_OBJECTIVE, MAX_HUD_OBJECTIVE + 1, 120] {
        let line = hud_line(&"x".repeat(len));
        assert_eq!(line.len(), MAX_HUD_OBJECTIVE, "{len}");
        assert!(line.starts_with("-x"), "{len}");
    }
}

#[test]
fn too_many_or_too_long_objectives_are_refused() {
    let one = |objectives: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep","briefing":{{"text":"x","background":"human","objectives":{objectives}}},"triggers":[{{"players":["All"],"conditions":[{{"type":"cond.never"}}],"actions":[]}}]}}"#
        );
        parse_document(json.as_bytes()).map(|_| ()).map_err(|f| f.code)
    };
    assert_eq!(one(r#"["a","b"]"#), Ok(()));
    assert_eq!(one(r#"["a","a","a","a","a","a","a","a","a"]"#), Err("too_many"));
    assert_eq!(one(&format!(r#"["{}"]"#, "x".repeat(121))), Err("bad_value"));
    assert_eq!(one(r#"[1]"#), Err("bad_type"));
    assert_eq!(one(r#""a""#), Err("bad_type"));
}

#[test]
fn ai_scripts_start_by_number_or_name_for_the_players_named() {
    let json = r#"{"format":"war2-triggers","gameRules":"keep","requires":["aiScripts"],"triggers":[
        {"players":["P1"],"conditions":[{"type":"cond.always"}],"actions":[
            {"type":"act.ai","player":"P2","script":"sea"},
            {"type":"act.ai","player":"P3","script":33},
            {"type":"act.ai","player":"Current","script":"passive"}]}]}"#;
    let mut e = Engine::new(parse_document(json.as_bytes()).unwrap());
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.ai, [(1, 0x19), (2, 33), (0, 1)]);
}

#[test]
fn ai_scripts_need_their_feature_and_a_real_script_number() {
    let with = |requires: &str, script: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{requires},"triggers":[{{"players":["P1"],"conditions":[{{"type":"cond.always"}}],"actions":[{{"type":"act.ai","player":"P2","script":{script}}}]}}]}}"#
        );
        parse_document(json.as_bytes())
    };
    assert!(with(r#","requires":["aiScripts"]"#, "5").is_ok());
    assert!(with("", "5").is_err(), "not asked for in requires");
    assert!(with(r#","requires":["aiScripts"]"#, "128").is_err());
    assert!(with(r#","requires":["aiScripts"]"#, r#""nothing""#).is_err());
}

#[test]
fn cues_go_to_the_players_named_at_the_middle_of_the_location() {
    let json = r#"{"format":"war2-triggers","gameRules":"keep","requires":["cues","pause"],
        "locations":[{"id":1,"name":"Gate","rect":[10,20,14,30]}],
        "triggers":[{"players":["P1"],"conditions":[{"type":"cond.always"}],"actions":[
            {"type":"act.center","player":"P2","location":1},
            {"type":"act.ping","player":"Current","location":1},
            {"type":"act.sound","player":"P3","sound":"alert"},
            {"type":"act.pause"}]}]}"#;
    let mut e = Engine::new(parse_document(json.as_bytes()).unwrap());
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.cues, ["center 1 12,25", "ping 0 12,25", "sound 2 alert"]);
    assert_eq!(g.paused, [true]);
}

#[test]
fn cue_and_pause_blocks_need_their_features_and_a_sane_sound_name() {
    let with = |requires: &str, block: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{requires},"locations":[{{"id":1,"name":"Gate","rect":[1,1,3,3]}}],"triggers":[{{"players":["P1"],"conditions":[{{"type":"cond.always"}}],"actions":[{block}]}}]}}"#
        );
        parse_document(json.as_bytes())
    };
    let cues = r#","requires":["cues"]"#;
    assert!(with(cues, r#"{"type":"act.sound","player":"P1","sound":"Sound/x.wav"}"#).is_ok());
    assert!(with("", r#"{"type":"act.sound","player":"P1","sound":"alert"}"#).is_err());
    assert!(with(cues, r#"{"type":"act.sound","player":"P1","sound":""}"#).is_err());
    assert!(with(cues, r#"{"type":"act.center","player":"P1","location":"Nowhere"}"#).is_err());
    assert!(with("", r#"{"type":"act.pause"}"#).is_err());
    assert!(with(r#","requires":["pause"]"#, r#"{"type":"act.pause"}"#).is_ok());
    assert!(with(r#","requires":["pause"]"#, r#"{"type":"act.unpause"}"#).is_err(), "the sim does not step while paused");
}

/// One cycle for player 1: whether `conditions` held, shown by the gold the action set.
fn score_holds(g: &Fake, conditions: &str, actions: &str) -> bool {
    // `actions` run in a first trigger, so the condition of the second sees what they did.
    let setup = if actions.is_empty() {
        String::new()
    } else {
        format!("{},", trigger(r#""P1""#, ALWAYS, actions.trim_end_matches(',')))
    };
    let mut e = engine(
        &format!(r#","requires":["score","commandMost"]{VARS}"#),
        &format!("{setup}{}", trigger(r#""P1""#, conditions, &gold("Current", "set", 1))),
    );
    let mut g2 = Fake::new();
    g2.here = g.here;
    g2.kills = g.kills;
    g2.stores = g.stores;
    g2.units = g.units.clone();
    e.on_step(&mut g2, 1);
    g2.stores[0][GOLD] == 1
}

#[test]
fn rank_and_score_conditions_compare_players_in_the_game() {
    let mut g = Fake::new();
    g.here = [true, true, true, false, false, false, false, false];
    g.kills[0] = (5, 0);
    g.kills[1] = (3, 0);
    g.kills[2] = (1, 2);
    let rank = |of: &str, rank: &str| format!(r#"{{"type":"cond.rank","of":"{of}","rank":"{rank}"}}"#);
    assert!(score_holds(&g, &rank("kills", "most"), ""));
    assert!(!score_holds(&g, &rank("kills", "least"), ""));
    // Player 3 has 1 unit kill and 2 razings: 3 in all, a tie with player 2 for second.
    assert!(score_holds(&g, &rank("both", "most"), ""));
    g.kills[0] = (3, 0);
    assert!(!score_holds(&g, &rank("kills", "most"), ""), "a tie is not the most");
    g.kills[0] = (0, 0);
    assert!(score_holds(&g, &rank("kills", "least"), ""));
    // A player who is not in the game is left out.
    g.here[1] = false;
    g.kills[1] = (99, 0);
    assert!(score_holds(&g, &rank("kills", "least"), ""));
    // The stores rank too.
    g.stores[0][GOLD] = 50;
    g.stores[2][GOLD] = 10;
    assert!(score_holds(&g, &rank("gold", "most"), ""));
    // The custom score is set by the trigger and ranked and compared.
    let add = r#"{"type":"act.score","mod":"add","n":7},"#;
    assert!(score_holds(&g, &rank("custom", "most"), add));
    assert!(!score_holds(&g, &rank("custom", "most"), ""), "0 against 0 is a tie");
    assert!(score_holds(
        &g,
        r#"{"type":"cond.score","player":"Current","cmp":"exactly","n":7}"#,
        add
    ));
    let sub = r#"{"type":"act.score","mod":"add","n":7},{"type":"act.score","mod":"subtract","n":9},"#;
    assert!(score_holds(
        &g,
        r#"{"type":"cond.score","player":"Current","cmp":"exactly","n":0}"#,
        sub
    ), "never below 0");
}

#[test]
fn command_the_least_needs_fewer_than_every_other_player_in_the_game() {
    let mut g = Fake::new();
    g.here = [true, true, true, false, false, false, false, false];
    g.units = vec![
        unit(1, FOOTMAN, 0, 11, 11),
        unit(2, FOOTMAN, 1, 12, 11),
        unit(3, FOOTMAN, 1, 12, 12),
        unit(4, FOOTMAN, 2, 50, 50),
        unit(5, FOOTMAN, 2, 51, 50),
    ];
    let least = r#"{"type":"cond.commandLeast","unit":"men"}"#;
    assert!(score_holds(&g, least, ""));
    g.units.push(unit(6, FOOTMAN, 0, 13, 13));
    assert!(!score_holds(&g, least, ""), "two each against two and two is a tie");
}

#[test]
fn score_and_rank_blocks_need_the_score_feature() {
    let with = |requires: &str, block: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{requires},"triggers":[{{"players":["P1"],"conditions":[{block}],"actions":[{{"type":"act.score","mod":"add","n":1}}]}}]}}"#
        );
        parse_document(json.as_bytes())
    };
    let score = r#","requires":["score"]"#;
    let rank = r#"{"type":"cond.rank","of":"kills","rank":"most"}"#;
    assert!(with(score, rank).is_ok());
    assert!(with("", rank).is_err(), "no requires, no rank");
    assert!(with(score, r#"{"type":"cond.rank","of":"score","rank":"most"}"#).is_err());
    assert!(with(score, r#"{"type":"cond.rank","of":"kills","rank":"best"}"#).is_err());
    assert!(with(score, r#"{"type":"cond.score","player":"P1","cmp":"atLeast","n":10}"#).is_ok());
}

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&l| l.to_owned()).collect()
}

#[test]
fn objectives_show_on_the_hud_of_the_player_the_trigger_runs_for_and_follow_the_variables() {
    let mut e = engine(
        r#","requires":["objectives"],"vars":[{"name":"wave","initial":3},{"name":"score","scope":"player","initial":7}]"#,
        &[
            trigger(
                r#""P1""#,
                ALWAYS,
                r#"{"type":"act.objectives","objectives":["Survive {wave} waves","Score {score} of 10"]},
                   {"type":"act.wait","n":5},{"type":"act.var","var":"wave","mod":"add","n":1},
                   {"type":"act.wait","n":5},{"type":"act.objectives","objectives":[]}"#,
            ),
            trigger(r#""P2""#, ALWAYS, r#"{"type":"act.objectives","objectives":["Guard {score:P1}"]}"#),
        ]
        .join(","),
    );
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.hud[0], lines(&["Survive 3 waves", "Score 7 of 10"]));
    assert_eq!(g.hud[1], lines(&["Guard 7"]));
    assert!(g.hud[2..].iter().all(Vec::is_empty));
    // Nothing changed: the game is not told again.
    e.on_step(&mut g, 1);
    assert_eq!(g.hud_told.len(), 2);
    // The variable changes and the line with it, without running the action again.
    for _ in 0..5 {
        e.on_step(&mut g, 1);
    }
    assert_eq!(g.hud[0], lines(&["Survive 4 waves", "Score 7 of 10"]));
    assert_eq!(g.hud[1], lines(&["Guard 7"]));
    assert_eq!(g.hud_told.len(), 3);
    // An empty list hides them.
    for _ in 0..5 {
        e.on_step(&mut g, 1);
    }
    assert!(g.hud[0].is_empty());
    assert_eq!(g.hud_told.len(), 4);
    for _ in 0..5 {
        e.on_step(&mut g, 1);
    }
    assert_eq!(g.hud_told.len(), 4);
}

#[test]
fn the_objectives_dialog_gets_every_line_in_full_and_the_hud_only_the_first_three() {
    let mut e = engine(
        r#","requires":["objectives"],"vars":[{"name":"n","initial":1}]"#,
        &trigger(
            r#""P1""#,
            ALWAYS,
            r#"{"type":"act.objectives","objectives":["a {n}","b","c","d","e"]},{"type":"act.wait","n":3},{"type":"act.var","var":"n","mod":"add","n":1}"#,
        ),
    );
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.hud[0], lines(&["a 1", "b", "c"]));
    assert_eq!(g.full_told, vec![(0, lines(&["a 1", "b", "c", "d", "e"]))]);
    // Unchanged: not told again. A variable changes a line: told once more.
    e.on_step(&mut g, 1);
    assert_eq!(g.full_told.len(), 1);
    for _ in 0..3 {
        e.on_step(&mut g, 1);
    }
    assert_eq!(g.full_told.len(), 2);
    assert_eq!(g.full_told[1].1[0], "a 2");
}

#[test]
fn objectives_need_their_feature_and_the_briefings_limits() {
    let with = |requires: &str, block: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{requires},"vars":[{{"name":"wave"}}],"triggers":[{{"players":["P1"],"conditions":[{{"type":"cond.always"}}],"actions":[{block}]}}]}}"#
        );
        parse_document(json.as_bytes()).map(|_| ()).map_err(|f| (f.code, f.pointer))
    };
    let at = |i: usize| format!("/triggers/0/actions/{i}");
    let req = r#","requires":["objectives"]"#;
    let ok = r#"{"type":"act.objectives","objectives":["Kill {wave}","b","c"]}"#;
    assert_eq!(with(req, ok), Ok(()));
    assert_eq!(with(req, r#"{"type":"act.objectives","objectives":[]}"#), Ok(()));
    assert_eq!(with("", ok), Err(("bad_value", at(0) + "/type")), "not asked for in requires");
    let eight = r#"{"type":"act.objectives","objectives":["a","b","c","d","e","f","g","h"]}"#;
    assert_eq!(with(req, eight), Ok(()));
    assert_eq!(with(req, r#"{"type":"act.objectives","objectives":["a","b","c","d","e","f","g","h","i"]}"#).unwrap_err().0, "too_many");
    let long = format!(r#"{{"type":"act.objectives","objectives":["{}"]}}"#, "x".repeat(121));
    assert_eq!(with(req, &long).unwrap_err().0, "bad_value");
    let fits = format!(r#"{{"type":"act.objectives","objectives":["{}"]}}"#, "x".repeat(120));
    assert_eq!(with(req, &fits), Ok(()));
    assert_eq!(
        with(req, r#"{"type":"act.objectives","objectives":["a",""]}"#),
        Err(("bad_value", at(0) + "/objectives/1"))
    );
    assert_eq!(with(req, r#"{"type":"act.objectives","objectives":["{nobody}"]}"#).unwrap_err().0, "unknown_name");
    assert_eq!(with(req, r#"{"type":"act.objectives","objectives":"a"}"#).unwrap_err().0, "bad_type");
    assert_eq!(with(req, r#"{"type":"act.objectives"}"#).unwrap_err().0, "missing_field");
}

#[test]
fn a_briefing_names_its_song_when_the_map_asks_for_music() {
    let mut e = engine(
        r#","requires":["music"],"briefing":{"text":"Dawn","background":"orc","music":"orc3"}"#,
        &trigger(r#""P1""#, ALWAYS, r#"{"type":"act.briefing","text":"Dusk","background":"human","music":"silence"}"#),
    );
    assert_eq!(e.opening_briefing().unwrap().music, Some("orc3"));
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    assert_eq!(g.briefings.len(), 1);
    let plain = engine(r#","briefing":{"text":"Dawn","background":"orc"}"#, &trigger(r#""P1""#, r#"{"type":"cond.never"}"#, ""));
    assert_eq!(plain.opening_briefing().unwrap().music, None);
}

#[test]
fn briefing_music_needs_its_feature_and_a_song_the_game_has() {
    let with = |requires: &str, music: &str| {
        let json = format!(
            r#"{{"format":"war2-triggers","gameRules":"keep"{requires},"briefing":{{"text":"x","background":"human"}},"triggers":[{{"players":["P1"],"conditions":[{{"type":"cond.always"}}],"actions":[{{"type":"act.briefing","text":"x","background":"human","music":{music}}}]}}]}}"#
        );
        parse_document(json.as_bytes()).map(|_| ()).map_err(|f| (f.code, f.pointer))
    };
    let req = r#","requires":["music"]"#;
    let at = "/triggers/0/actions/0/music".to_owned();
    for song in crate::doc::SONGS {
        assert_eq!(with(req, &format!(r#""{song}""#)), Ok(()), "{song}");
    }
    assert_eq!(with("", r#""human1""#), Err(("bad_value", at.clone())), "not asked for in requires");
    assert_eq!(with(req, r#""human7""#), Err(("bad_value", at.clone())));
    assert_eq!(with(req, r#""Sound/song.wav""#), Err(("bad_value", at.clone())));
    assert_eq!(with(req, "3"), Err(("bad_type", at)));
    let top = r#"{"format":"war2-triggers","gameRules":"keep","briefing":{"text":"x","background":"human","music":"disco"},"triggers":[]}"#;
    assert_eq!(parse_document(top.as_bytes()).map_err(|f| f.pointer).unwrap_err(), "/briefing/music");
}

#[test]
fn briefing_objectives_become_the_hud_objectives_when_the_map_asks_for_them() {
    let briefing = r#""briefing":{"text":"Dawn","background":"orc","objectives":["Hold {wave}","b","c","d"]}"#;
    let later = trigger(
        r#""P1""#,
        r#"{"type":"cond.elapsed","cmp":"atLeast","n":10}"#,
        r#"{"type":"act.briefing","text":"Dusk","background":"orc","objectives":["Flee"]},
           {"type":"act.briefing","text":"No list","background":"orc"}"#,
    );
    let vars = r#","vars":[{"name":"wave","initial":2}]"#;
    let mut e = engine(&format!(r#","requires":["objectives"]{vars},{briefing}"#), &later);
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    // The opening briefing's first three, for every player.
    assert_eq!(g.hud[0], lines(&["Hold 2", "b", "c"]));
    assert_eq!(g.hud[1], g.hud[0]);
    for _ in 0..12 {
        e.on_step(&mut g, 1);
    }
    // A later briefing replaces them for the player it runs for; one without a list leaves them.
    assert_eq!(g.hud[0], lines(&["Flee"]));
    assert_eq!(g.hud[1], lines(&["Hold 2", "b", "c"]));
    // Without the feature a briefing's objectives stay on the briefing.
    let mut e = engine(&format!("{vars},{briefing}"), &later);
    let mut g = Fake::new();
    for _ in 0..12 {
        e.on_step(&mut g, 1);
    }
    assert!(g.hud_told.is_empty());
}

#[test]
fn one_objectives_list_feeds_the_hud_and_a_briefing_without_its_own() {
    let long = "y".repeat(70);
    let mut e = engine(
        r#","requires":["objectives"]"#,
        &trigger(
            r#""P1""#,
            ALWAYS,
            &format!(
                r#"{{"type":"act.objectives","objectives":["a","b","c","{long}"]}},
                   {{"type":"act.briefing","text":"Now","background":"orc"}}"#
            ),
        ),
    );
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    // The HUD shows the first three; the briefing lists all four, whole.
    assert_eq!(g.hud[0], lines(&["a", "b", "c"]));
    assert_eq!(g.objectives, [lines(&["a", "b", "c", &long])]);
}

#[test]
fn outlines_name_every_location_where_it_is() {
    let e = engine(r#","locations":[{"id":3,"name":"Gate","rect":[2,4,6,8]}]"#, &trigger(r#""P1""#, ALWAYS, &gold("Current", "add", 1)));
    assert_eq!(e.outlines(), [("Gate", [2, 4, 6, 8])]);
}

#[test]
fn inspect_uses_the_names_the_map_gives() {
    let on = r#"{"type":"act.switch","switch":3,"do":"set"}"#;
    let t = format!(r#"{{"name":"Open gate","players":["P1"],"conditions":[{ALWAYS}],"actions":[{on}]}}"#);
    let mut e = engine(r#","switches":[{"id":3,"name":"Gate"}]"#, &t);
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    let lines = e.inspect(&g, 0);
    assert!(lines.contains(&"> Gate: on".to_owned()), "{lines:?}");
    assert!(lines.contains(&"Open gate P1: done, ran 1x".to_owned()), "{lines:?}");
}

#[test]
fn a_click_flips_a_switch_and_counts_a_variable() {
    let t = trigger(r#""P1""#, r#"{"type":"cond.never"}"#, &gold("Current", "add", 1));
    let mut e = engine(r#","switches":[{"id":2,"name":"Door"}],"vars":[{"name":"n"}]"#, &t);
    let mut g = Fake::new();
    e.on_step(&mut g, 1);
    let (lines, controls) = e.inspect_controls(&g, 0);
    assert_eq!(&lines[controls[0].0], "> Door: off");
    for (_, control) in &controls {
        e.control(*control, 0, false);
    }
    let (lines, controls) = e.inspect_controls(&g, 0);
    assert_eq!(&lines[controls[0].0], "> Door: on");
    assert_eq!(&lines[controls[1].0], "> n = 1");
    e.control(controls[1].1, 0, true);
    assert_eq!(e.var("n", 0), Some(0));
}
