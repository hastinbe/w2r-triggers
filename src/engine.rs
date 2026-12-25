//! The runtime (spec §1, §2): each player's copies of the triggers, checked in cycles.
//!
//! Everything the engine reads from or writes to the game goes through [`Game`], so the same code
//! runs in the game and in tests. It follows DET-01/02: the only inputs are the document and the
//! game state it asks for, and the order is fixed (players 0 to 7, then document order).

use crate::doc::{
    Action, Aim, Allow, Cargo, Condition, Document, Field, From, KillsOf, MAX_TEXT, Mem, Mod, RankOf,
    NEUTRAL, Num, Order, Pick, Players, Resource, SwitchDo, Terrain, TextPart, Toggle, UnitFilter,
    UnitRef, Units, Var, VarRef, VarTarget, Where, Who,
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
    /// Its creation serial: with the slot, what a unit variable holds (UV-01).
    pub serial: u32,
    /// Its unit type id.
    pub kind: u8,
    /// 0 to 7, or 15 for the neutral player.
    pub owner: u8,
    /// Its tile: the top-left of its footprint (UNI-03).
    pub x: u8,
    pub y: u8,
    /// One of [`crate::doc::LAND`], [`crate::doc::SEA`], [`crate::doc::AIR`]; a building is land.
    pub layer: u8,
    pub hp: u16,
    pub mana: u8,
    /// Built or trained to the end; a building under construction is not.
    pub finished: bool,
    /// Inside a transport or a building.
    pub inside: bool,
    /// What it carries: one of the `CARGO_` values.
    pub cargo: u8,
}

/// [`Unit::cargo`].
pub const CARGO_NONE: u8 = 0;
pub const CARGO_GOLD: u8 = 1;
pub const CARGO_LUMBER: u8 = 2;
pub const CARGO_OIL: u8 = 3;

/// The countdown's largest value: a `Ticks`.
const TICKS_MAX: i64 = (1 << 31) - 1;

/// What the engine needs to know of a unit type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitKind {
    /// Its footprint in tiles.
    pub width: u8,
    pub height: u8,
    pub building: bool,
    pub worker: bool,
    pub max_hp: u16,
    /// Units of the type have mana.
    pub mana: bool,
    /// It holds gold or oil: a gold mine, an oil patch, an oil platform.
    pub resource: bool,
}

/// A briefing with its variables printed: what the host shows (BRF-01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BriefingWords {
    pub title: String,
    pub text: String,
    /// The objectives, one line each (up to `MAX_OBJECTIVES`).
    pub objectives: Vec<String>,
    /// 0 human, 1 orc, 2 humanExpansion, 3 orcExpansion.
    pub background: u8,
    /// The song to play while it shows; `None` leaves it to the host (the war room song).
    pub music: Option<&'static str>,
}

/// What the engine needs from the game. Players are 0 to 7.
pub trait Game {
    /// UV-03: the slot of the unit the game made for the map's `UNIT` entry with this index, if
    /// it made one. Asked at the first step only.
    fn placed(&self, index: u16) -> Option<u16>;
    /// Calls `each` for every living unit, in unit-array order (DET-02).
    fn units(&self, each: &mut dyn FnMut(&Unit));
    /// The living unit in the slot.
    fn unit(&self, slot: u16) -> Option<Unit>;
    fn unit_kind(&self, kind: u8) -> UnitKind;
    /// Kills the unit in the slot as combat would, with no killer.
    fn kill(&mut self, slot: u16);
    /// Creates a unit for `owner` on the free place nearest to the tile given. The new unit's
    /// slot, or `None` when it made none.
    fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> Option<u16>;
    /// Takes the unit out of the game with no death: no body, no sound.
    fn remove(&mut self, slot: u16);
    /// Puts the unit on the free tile nearest to the one given, where its kind can stand. False
    /// when it stays where it was.
    fn relocate(&mut self, slot: u16, x: u8, y: u8) -> bool;
    /// Changes the unit's owner through the game.
    fn give(&mut self, slot: u16, owner: u8);
    /// Gives the unit a game order toward a tile, or toward the unit in slot `target`.
    fn order(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>);
    /// Has the unit cast the spell with this order id at a tile, or at the unit in slot
    /// `target`, as a player's order would. The game takes the mana when the spell goes off.
    fn cast(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>);
    fn set_hp(&mut self, slot: u16, hp: u16);
    fn set_mana(&mut self, slot: u16, mana: u8);
    /// A line for the log: an action did nothing, and why. Nothing by default.
    fn note(&mut self, _text: &str) {}
    /// Shows a text on the message line of the machine whose local player is `player`, and
    /// nowhere else (TXT-02). It changes no game state.
    fn text(&mut self, player: u8, text: &str, yellow: bool, seconds: u8);
    /// Shows a briefing for `player` (BRF-02): a local action that changes no game state. In single
    /// player the host pauses the match until the player continues; in a networked match it shows
    /// a skippable panel over the running match. `background` is 0 to 3.
    fn briefing(&mut self, player: u8, words: &BriefingWords);
    /// The map to start after a victory (NXT-01); an empty name takes it back.
    fn next_scenario(&mut self, file: &str);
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
    /// A named game value of a player (spec §9.4), other than the three stores.
    fn mem(&self, value: Mem, player: u8) -> u32;
    /// `a` treats `b` as an ally in the game's alliance table.
    fn allied(&self, a: u8, b: u8) -> bool;
    fn set_allied(&mut self, a: u8, b: u8, allied: bool);
    /// Whether `b` sees what `a` sees.
    fn set_vision(&mut self, a: u8, b: u8, share: bool);
    /// Shows the tiles `left..right`, `top..bottom` to the player: explored, and seen this
    /// moment.
    fn reveal(&mut self, player: u8, left: u8, top: u8, right: u8, bottom: u8);
    /// The player has the spell researched; `bit` is [`crate::doc::Spell::bit`].
    fn spell_known(&self, player: u8, bit: u8) -> bool;
    /// What the spell with this order id costs in mana.
    fn spell_cost(&self, order: u8) -> u8;
    /// Whether the player may build the unit, research the upgrade or learn the spell with this
    /// bit in the game's table. A spell that is allowed is also made known.
    fn set_allowed(&mut self, player: u8, what: Allow, id: u8, allow: bool);
    /// Changes the unit's type with the game's own routine. False when the game cannot turn this
    /// unit into that type; the unit is then as it was.
    fn transform(&mut self, slot: u16, kind: u8) -> bool;
    /// The gold or oil left in a mine, an oil patch or a platform.
    fn resource_left(&self, slot: u16) -> u32;
    /// The game counts in loads of 100, so the amount is rounded down to one; with less than a
    /// load left the unit is used up, as when a worker takes the last load.
    fn set_resource_left(&mut self, slot: u16, amount: u32);
    fn invincible(&self, slot: u16) -> bool;
    /// An invincible unit takes no damage. It ends when the unit dies or is removed.
    fn set_invincible(&mut self, slot: u16, on: bool);
    /// Shows the countdown (LDR-07), or hides it with `None`. It changes no game state.
    fn timer(&mut self, ticks: Option<u32>);
    /// Clears the trees, rocks or walls in the tiles `left..right`, `top..bottom`.
    fn clear_terrain(&mut self, what: Terrain, left: u8, top: u8, right: u8, bottom: u8);
    /// Starts the game's AI script `script` for a computer player. False when the player is not
    /// a computer or the game has no such script.
    fn start_ai(&mut self, player: u8, script: u8) -> bool;
    /// Centres the view of the machine whose local player is `player` on a tile (a local action).
    fn center_view(&mut self, player: u8, x: u8, y: u8);
    /// Marks a tile on the minimap of the machine whose local player is `player` (a local action).
    fn ping(&mut self, player: u8, x: u8, y: u8);
    /// Plays a sound on the machine whose local player is `player` (a local action).
    fn play_sound(&mut self, player: u8, name: &str);
    /// Pauses or resumes the game on every machine at once.
    fn set_paused(&mut self, on: bool);
    /// Shows these objectives, one line each, in the top-left corner of the HUD of the machine
    /// whose local player is `player`, in place of the ones shown before; none hides them (a
    /// local action). Called only when the lines change.
    fn objectives(&mut self, player: u8, lines: &[String]);
    /// The same list in full (up to 8 lines of 120 bytes, as printed now), for the game's Objectives
    /// dialog; an empty list gives the game's own text back. Called when the full list changes.
    fn objectives_full(&mut self, _player: u8, _lines: &[String]) {}
}

/// A location as the match has it: `act.location` can move one off the map (LOC-03).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    layers: u8,
}

/// What a unit variable holds (UV-01): a slot and the serial of the unit that was in it.
type Held = Option<(u16, u32)>;

/// One trigger as one player runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Copy {
    trigger: usize,
    running: bool,
    preserved: bool,
    done: bool,
    pc: usize,
    /// How many times its actions have started, for the inspector.
    runs: u32,
}

/// What a clickable inspector line does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Switch(u16),
    /// The variable's place in the document.
    Var(usize),
}

pub struct Engine {
    doc: Document,
    started: bool,
    lists: [Vec<Copy>; 8],
    wait: [u32; 8],
    /// The place in `lists[p]` of the copy whose Wait `wait[p]` is.
    wait_owner: [Option<usize>; 8],
    /// The actions that already said they did nothing: (player, place in the list, step).
    noted: std::collections::BTreeSet<(u8, usize, usize)>,
    elapsed: u32,
    cycle_in: i64,
    switches: [bool; 256],
    /// By id; 0, anywhere, is never set (LOC-01).
    locations: [Option<Rect>; 256],
    /// By the variable's place in the document; a global one uses entry 0.
    vars: Vec<[u32; 8]>,
    unit_vars: Vec<[Held; 8]>,
    /// The countdown, in ticks: it runs while it is above 0 and not paused (VAR-05).
    timer: u32,
    timer_paused: bool,
    /// The custom score of each player (`act.score`).
    scores: [u32; 8],
    /// The objectives each player is shown (`act.objectives`), and the lines last printed from them.
    objectives: [Vec<Vec<TextPart>>; 8],
    objectives_shown: [Vec<String>; 8],
    objectives_full_shown: [Vec<String>; 8],
    rng: u32,
    finished: [bool; 8],
    /// What this cycle's actions decided for each player: `Some(true)` is a victory.
    results: [Option<bool>; 8],
    /// How many cycles have run, and how many times a trigger's actions started: for the log.
    pub cycles: u64,
    pub fired: u64,
    /// Switches that have been set or cleared, so one that is off again stays listed.
    touched: std::collections::BTreeSet<u16>,
    /// The latest trigger starts, oldest first, for the inspector.
    history: std::collections::VecDeque<Fired>,
}

/// The trigger starts the inspector keeps.
const HISTORY: usize = 6;

/// One player's trigger starting: the last step it did, and how many times so far.
#[derive(Clone, Copy)]
struct Fired {
    step: u32,
    trigger: usize,
    player: u8,
    times: u32,
}

enum Flow {
    Next,
    Stop,
}

impl Engine {
    pub fn new(doc: Document) -> Self {
        let mut locations = [None; 256];
        for location in &doc.locations {
            locations[usize::from(location.id)] = Some(Rect {
                left: i32::from(location.left),
                top: i32::from(location.top),
                right: i32::from(location.right),
                bottom: i32::from(location.bottom),
                layers: location.layers,
            });
        }
        Engine {
            locations,
            vars: doc.vars.iter().map(|v| [v.initial; 8]).collect(),
            unit_vars: vec![[None; 8]; doc.unit_vars.len()],
            doc,
            started: false,
            lists: Default::default(),
            wait: [0; 8],
            wait_owner: [None; 8],
            noted: std::collections::BTreeSet::new(),
            elapsed: 0,
            cycle_in: 0,
            switches: [false; 256],
            timer: 0,
            timer_paused: false,
            scores: [0; 8],
            objectives: Default::default(),
            objectives_shown: Default::default(),
            objectives_full_shown: Default::default(),
            rng: 0,
            finished: [false; 8],
            results: [None; 8],
            cycles: 0,
            fired: 0,
            history: Default::default(),
            touched: Default::default(),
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

    /// The countdown, in ticks.
    pub fn timer(&self) -> u32 {
        self.timer
    }

    /// The optional features the document asks for, as `FEATURE_` bits.
    pub fn features(&self) -> u16 {
        self.doc.features
    }

    /// A variable's value by name: `player`'s for a per-player one. For tests and the log.
    pub fn var(&self, name: &str, player: u8) -> Option<i64> {
        let index = self.doc.vars.iter().position(|v| v.name == name)?;
        let var = &self.doc.vars[index];
        let entry = if var.per_player {
            usize::from(player & 7)
        } else {
            0
        };
        Some(as_number(var, self.vars[index][entry]))
    }

    /// A map maker's click on an inspector line: a switch flips, a variable (as `player` has it)
    /// goes up by one, or down with `back`.
    pub fn control(&mut self, control: Control, player: u8, back: bool) {
        match control {
            Control::Switch(id) => {
                let at = usize::from(id) - 1;
                self.switches[at] = !self.switches[at];
                self.touched.insert(id);
            }
            Control::Var(index) => {
                let var = &self.doc.vars[index];
                let entry = if var.per_player { usize::from(player & 7) } else { 0 };
                let now = as_number(var, self.vars[index][entry]);
                self.vars[index][entry] = store(var.signed, now + if back { -1 } else { 1 });
            }
        }
    }

    /// The state of the match for a map maker: time, switches, variables as `player` has them, and
    /// every trigger copy with why it is not running. Reads only, so it cannot change the game.
    pub fn inspect(&self, game: &dyn Game, player: u8) -> Vec<String> {
        self.inspect_controls(game, player).0
    }

    /// [`Engine::inspect`], and which of its lines (by number) can be clicked and what each does.
    pub fn inspect_controls(&self, game: &dyn Game, player: u8) -> (Vec<String>, Vec<(usize, Control)>) {
        let mut controls = Vec::new();
        let mut lines = vec![format!("Step {}", self.elapsed)];
        if self.timer > 0 {
            let paused = if self.timer_paused { " (paused)" } else { "" };
            lines.push(format!("Timer {}{paused}", self.timer));
        }
        // Named switches, and any other the match has set.
        let mut ids: std::collections::BTreeSet<u16> = self.doc.switch_names.iter().map(|(id, _)| *id).collect();
        ids.extend(&self.touched);
        for id in ids {
            let state = if self.switch(id) { "on" } else { "off" };
            let name = match self.doc.switch_names.iter().find(|(s, _)| *s == id) {
                Some((_, name)) => name.clone(),
                None => format!("Switch {id}"),
            };
            controls.push((lines.len(), Control::Switch(id)));
            lines.push(format!("> {name}: {state}"));
        }
        for (index, var) in self.doc.vars.iter().enumerate() {
            if let Some(value) = self.var(&var.name, player) {
                controls.push((lines.len(), Control::Var(index)));
                lines.push(format!("> {} = {value}", var.name));
            }
        }
        if !self.history.is_empty() {
            lines.push("Fired, newest first:".to_owned());
        }
        for f in self.history.iter().rev() {
            let times = if f.times > 1 { format!(" (x{})", f.times) } else { String::new() };
            lines.push(format!("  step {}: {} P{}{times}", f.step, self.trigger_label(f.trigger), f.player + 1));
        }
        for p in 0..8u8 {
            for copy in &self.lists[usize::from(p)] {
                let conditions = &self.doc.triggers[copy.trigger].conditions;
                let state = if copy.running {
                    format!("running action {}", copy.pc + 1)
                } else if copy.done {
                    "done".to_owned()
                } else if conditions.is_empty() {
                    "never runs: no conditions".to_owned()
                } else {
                    match conditions.iter().position(|c| !self.holds(game, p, c)) {
                        Some(at) => {
                            let kind = format!("{:?}", conditions[at]);
                            let kind = kind.split([' ', '(', '{']).next().unwrap_or_default();
                            format!("waits on condition {} ({kind})", at + 1)
                        }
                        None => "runs next cycle".to_owned(),
                    }
                };
                let ran = if copy.runs > 0 { format!(", ran {}x", copy.runs) } else { String::new() };
                lines.push(format!("{} P{}: {state}{ran}", self.trigger_label(copy.trigger), p + 1));
            }
        }
        (lines, controls)
    }

    /// Every location of the document where it is now (`act.location` moves them), as its name and
    /// its left, top, right and bottom in tiles.
    pub fn outlines(&self) -> Vec<(&str, [i32; 4])> {
        self.doc
            .locations
            .iter()
            .filter_map(|l| {
                let r = self.locations[usize::from(l.id)]?;
                Some((l.name.as_str(), [r.left, r.top, r.right, r.bottom]))
            })
            .collect()
    }

    /// RUN-02: the first step of the match.
    fn start(&mut self, game: &dyn Game) {
        self.started = true;
        // The opening briefing's objectives are every player's HUD objectives from the start.
        if let Some(list) = self.doc.briefing.as_ref().and_then(|b| self.hud_list(b)) {
            self.objectives = core::array::from_fn(|_| list.clone());
        }
        // xorshift32 never leaves 0, so a zero seed gets a fixed non-zero one.
        self.rng = match game.seed() {
            0 => 0x9E37_79B9,
            seed => seed,
        };
        for (index, var) in self.doc.unit_vars.iter().enumerate() {
            if let Some(unit) = var
                .placed
                .and_then(|entry| game.placed(entry))
                .and_then(|slot| game.unit(slot))
            {
                self.unit_vars[index][0] = Some((unit.slot, unit.serial));
            }
        }
        for (index, trigger) in self.doc.triggers.iter().enumerate() {
            for p in 0..8u8 {
                if trigger.owners & (1 << p) != 0 && game.in_game(p) {
                    self.lists[usize::from(p)].push(Copy {
                        trigger: index,
                        running: false,
                        preserved: false,
                        done: false,
                        pc: 0,
                        runs: 0,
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
        let shown = self.timer > 0;
        if self.timer > 0 && !self.timer_paused {
            self.timer = self.timer.saturating_sub(ticks);
            due |= self.timer == 0;
        }
        self.cycle_in -= i64::from(ticks);
        if self.cycle_in <= 0 || due {
            self.run_cycle(game);
            self.cycle_in = i64::from(self.doc.cycle_ticks);
        }
        // Shown while it is above 0, paused or not (VAR-05).
        if self.timer > 0 {
            game.timer(Some(self.timer));
        } else if shown {
            game.timer(None);
        }
        self.show_objectives(game);
    }

    /// With `requires` `objectives`, a briefing that lists objectives makes them the player's
    /// objectives; `None` leaves them as they are.
    fn hud_list(&self, b: &crate::doc::Briefing) -> Option<Vec<Vec<TextPart>>> {
        if self.doc.features & crate::doc::FEATURE_OBJECTIVES == 0 || b.objectives.is_empty() {
            return None;
        }
        Some(b.objectives.clone())
    }

    /// `act.objectives`: each player's objectives printed again, so a variable in one is shown as
    /// it is now; the game is told only when a line changes.
    fn show_objectives(&mut self, game: &mut dyn Game) {
        for p in 0..8u8 {
            let i = usize::from(p);
            if self.objectives[i].is_empty() && self.objectives_shown[i].is_empty() && self.objectives_full_shown[i].is_empty() {
                continue;
            }
            let lines: Vec<String> = self.objectives[i]
                .iter()
                .take(crate::doc::MAX_HUD_OBJECTIVES)
                .map(|o| self.print_to(p, o, crate::doc::MAX_HUD_OBJECTIVE))
                .collect();
            if lines != self.objectives_shown[i] {
                game.objectives(p, &lines);
                self.objectives_shown[i] = lines;
            }
            let full: Vec<String> = self.objectives[i].iter().map(|o| self.print_to(p, o, crate::doc::MAX_OBJECTIVE)).collect();
            if full != self.objectives_full_shown[i] {
                game.objectives_full(p, &full);
                self.objectives_full_shown[i] = full;
            }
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
            self.lists[list][at].runs += 1;
            self.fired += 1;
            self.remember(trigger, current, self.lists[list][at].runs);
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

    /// The trigger's own name, or its number in the document.
    fn trigger_label(&self, at: usize) -> String {
        match self.doc.triggers[at].name.as_str() {
            "" => format!("Trigger {}", at + 1),
            name => name.to_owned(),
        }
    }

    /// A trigger that keeps firing stays one line, moved to the newest end.
    fn remember(&mut self, trigger: usize, player: u8, times: u32) {
        if let Some(at) = self.history.iter().position(|f| f.trigger == trigger && f.player == player) {
            self.history.remove(at);
        }
        self.history.push_back(Fired { step: self.elapsed, trigger, player, times });
        while self.history.len() > HISTORY {
            self.history.pop_front();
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
            Players::Allies => (0..8)
                .filter(|&p| p != current && self.in_game(game, p) && game.allied(current, p))
                .collect(),
            Players::Foes => (0..8)
                .filter(|&p| p != current && self.in_game(game, p) && !game.allied(current, p))
                .collect(),
            Players::Neutral => vec![NEUTRAL],
        }
    }

    /// One player, from a `Player` value.
    fn one(current: u8, who: Who) -> u8 {
        match who {
            Who::P(p) => p,
            Who::Current => current,
            Who::Neutral => NEUTRAL,
        }
    }

    fn read(&self, current: u8, at: VarRef) -> i64 {
        let var = &self.doc.vars[usize::from(at.var)];
        let entry = at
            .player
            .map_or(0, |who| usize::from(Self::one(current, who) & 7));
        as_number(var, self.vars[usize::from(at.var)][entry])
    }

    /// NUM-01: the number written, or the variable's value now.
    fn value(&self, current: u8, n: Num) -> i64 {
        match n {
            Num::N(n) => n,
            Num::Var(at) => self.read(current, at),
        }
    }

    /// An `Int` for a game value: 0 to 2^32-1.
    fn amount(&self, current: u8, n: Num) -> u32 {
        self.value(current, n).clamp(0, i64::from(u32::MAX)) as u32
    }

    /// The entries of a variable an action changes (VAR-03).
    fn targets(&self, game: &dyn Game, current: u8, target: VarTarget) -> Vec<usize> {
        match target.players {
            None => vec![0],
            Some(group) => self
                .players(game, current, group)
                .iter()
                .map(|&p| usize::from(p & 7))
                .collect(),
        }
    }

    fn held(&self, current: u8, at: UnitRef) -> Held {
        let entry = at
            .player
            .map_or(0, |who| usize::from(Self::one(current, who) & 7));
        self.unit_vars[usize::from(at.var)][entry]
    }

    fn hold(&mut self, current: u8, at: UnitRef, unit: Held) {
        let entry = at
            .player
            .map_or(0, |who| usize::from(Self::one(current, who) & 7));
        self.unit_vars[usize::from(at.var)][entry] = unit;
    }

    /// UV-01: the unit a variable holds, while that slot's unit is alive and has that serial.
    fn unit_of(&self, game: &dyn Game, current: u8, at: UnitRef) -> Option<Unit> {
        let (slot, serial) = self.held(current, at)?;
        game.unit(slot).filter(|unit| unit.serial == serial)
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
        let (x, y) = (i32::from(unit.x), i32::from(unit.y));
        x < l.right
            && x + i32::from(kind.width.max(1)) > l.left
            && y < l.bottom
            && y + i32::from(kind.height.max(1)) > l.top
    }

    fn fits(game: &dyn Game, unit: &Unit, filter: UnitFilter) -> bool {
        match filter {
            UnitFilter::Type(kind) => unit.kind == kind,
            UnitFilter::Any => true,
            UnitFilter::Men => !game.unit_kind(unit.kind).building,
            UnitFilter::Buildings => game.unit_kind(unit.kind).building,
            UnitFilter::Workers => game.unit_kind(unit.kind).worker,
        }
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
            if owners.contains(&unit.owner)
                && Self::fits(game, unit, filter)
                && self.is_in(game, unit, location)
            {
                found.push(*unit);
            }
        });
        found
    }

    /// UNI-04: one `where` filter.
    fn passes(&self, game: &dyn Game, current: u8, unit: &Unit, filter: Where) -> bool {
        match filter {
            Where::Hp { cmp, n, percent } => {
                let have = if percent {
                    Self::hp_percent(game, unit)
                } else {
                    i64::from(unit.hp)
                };
                cmp.holds(have, self.value(current, n))
            }
            Where::Mana { cmp, n } => cmp.holds(Self::mana(game, unit), self.value(current, n)),
            Where::Finished(finished) => unit.finished == finished,
            Where::Carrying(cargo) => match cargo {
                Cargo::Gold => unit.cargo == CARGO_GOLD,
                Cargo::Lumber => unit.cargo == CARGO_LUMBER,
                Cargo::Any => unit.cargo != CARGO_NONE,
                Cargo::None => unit.cargo == CARGO_NONE,
            },
            Where::Type(kind) => Self::fits(game, unit, kind),
        }
    }

    /// A memory value of a player (spec §9.4).
    fn mem(game: &dyn Game, value: Mem, player: u8) -> u32 {
        match value {
            Mem::Gold => game.resource(player, GOLD),
            Mem::Lumber => game.resource(player, LUMBER),
            Mem::Oil => game.resource(player, OIL),
            other => game.mem(other, player),
        }
    }

    /// The finished units of one player that match the filter, in the location.
    fn commands(&self, game: &dyn Game, player: u8, unit: UnitFilter, location: u8) -> usize {
        self.matching(game, &[player], unit, location)
            .iter()
            .filter(|unit| unit.finished)
            .count()
    }

    /// A location's tiles that are on the map: `left..right`, `top..bottom`. Anywhere is the map.
    fn tiles(&self, game: &dyn Game, location: u8) -> Option<(u8, u8, u8, u8)> {
        let side = i32::from(game.map_side());
        let (left, top, right, bottom) = match self.locations[usize::from(location)] {
            Some(l) => (l.left, l.top, l.right, l.bottom),
            None => (0, 0, side, side),
        };
        let (left, top) = (left.clamp(0, side), top.clamp(0, side));
        let (right, bottom) = (right.clamp(0, side), bottom.clamp(0, side));
        (left < right && top < bottom).then_some((left as u8, top as u8, right as u8, bottom as u8))
    }

    /// A selection for an action, and a line in the log (once for each place in the document) when
    /// it is empty: an action that does nothing otherwise looks like one that worked.
    fn picked(&mut self, game: &mut dyn Game, current: u8, at: usize, what: &str, units: Units) -> Vec<Unit> {
        let found = self.selection(&*game, current, units);
        if found.is_empty() {
            self.dry(game, current, at, &format!("{what}: no unit was selected"));
        }
        found
    }

    /// Says once for each action in each player's list that it did nothing, and why.
    fn dry(&mut self, game: &mut dyn Game, current: u8, at: usize, why: &str) {
        let list = usize::from(current);
        let pc = self.lists[list].get(at).map_or(0, |c| c.pc);
        if self.noted.insert((current, at, pc)) {
            let trigger = self.lists[list].get(at).map_or(0, |c| c.trigger);
            game.note(&format!("trigger {trigger} (player {}): {why}", current + 1));
        }
    }

    /// A selection for an action (UNI-01, UNI-02): finished or not, the first `count`. A unit
    /// inside a transport or a building is left out, anywhere included.
    fn selection(&self, game: &dyn Game, current: u8, units: Units) -> Vec<Unit> {
        match units {
            Units::Var(at) => self
                .unit_of(game, current, at)
                .filter(|unit| !unit.inside)
                .into_iter()
                .collect(),
            Units::Pick {
                count,
                unit,
                player,
                location,
                filters,
            } => {
                let owners = self.players(game, current, player);
                let mut found = self.matching(game, &owners, unit, location);
                found.retain(|unit| !unit.inside);
                // UNI-04: every filter, in order, before the count.
                if let Some(list) = usize::from(filters)
                    .checked_sub(1)
                    .and_then(|i| self.doc.filters.get(i))
                {
                    found.retain(|u| list.iter().all(|&f| self.passes(game, current, u, f)));
                }
                let count = self.value(current, count).clamp(0, 255) as usize;
                if count != 0 {
                    found.truncate(count);
                }
                found
            }
        }
    }

    /// LOC-03: the middle of a location; of the map for anywhere.
    fn center(&self, game: &dyn Game, location: u8) -> (i32, i32) {
        match self.locations[usize::from(location)] {
            Some(l) => (
                (l.left + l.right).div_euclid(2),
                (l.top + l.bottom).div_euclid(2),
            ),
            None => {
                let middle = i32::from(game.map_side() / 2);
                (middle, middle)
            }
        }
    }

    /// The centre as a tile of the map: a location moved off the map gives the nearest tile.
    fn center_tile(&self, game: &dyn Game, location: u8) -> (u8, u8) {
        let (x, y) = self.center(game, location);
        let last = i32::from(game.map_side().max(1)) - 1;
        (x.clamp(0, last) as u8, y.clamp(0, last) as u8)
    }

    /// UNI-03: `floor(hp * 100 / max)`.
    fn hp_percent(game: &dyn Game, unit: &Unit) -> i64 {
        let max = i64::from(game.unit_kind(unit.kind).max_hp.max(1));
        i64::from(unit.hp) * 100 / max
    }

    /// A unit's mana; 0 for a type that has none.
    fn mana(game: &dyn Game, unit: &Unit) -> i64 {
        if game.unit_kind(unit.kind).mana {
            i64::from(unit.mana)
        } else {
            0
        }
    }

    fn holds(&self, game: &dyn Game, current: u8, condition: &Condition) -> bool {
        // UV-04: a condition on an empty unit variable is false.
        let unit = |at: UnitRef| self.unit_of(game, current, at);
        match *condition {
            Condition::Always => true,
            Condition::Never => false,
            Condition::Elapsed { cmp, n } => {
                cmp.holds(i64::from(self.elapsed), self.value(current, n))
            }
            Condition::Switch { switch, set } => self.switch(switch) == set,
            Condition::Var { var, cmp, n } => {
                cmp.holds(self.read(current, var), self.value(current, n))
            }
            Condition::Accumulate {
                player,
                cmp,
                n,
                resource,
            } => {
                let total: i64 = self
                    .players(game, current, player)
                    .iter()
                    .flat_map(|&p| stores(resource).iter().map(move |&k| (p, k)))
                    .map(|(p, k)| i64::from(game.resource(p, k)))
                    .sum();
                cmp.holds(total, self.value(current, n))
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
                cmp.holds(count as i64, self.value(current, n))
            }
            Condition::UnitAlive { unit: at, alive } => unit(at).is_some() == alive,
            Condition::UnitIn { unit: at, location } => {
                unit(at).is_some_and(|u| self.is_in(game, &u, location))
            }
            Condition::UnitType { unit: at, is } => {
                unit(at).is_some_and(|u| Self::fits(game, &u, is))
            }
            Condition::UnitOwner { unit: at, player } => {
                unit(at).is_some_and(|u| self.players(game, current, player).contains(&u.owner))
            }
            Condition::UnitHp {
                unit: at,
                cmp,
                n,
                percent,
            } => unit(at).is_some_and(|u| {
                let have = if percent {
                    Self::hp_percent(game, &u)
                } else {
                    i64::from(u.hp)
                };
                cmp.holds(have, self.value(current, n))
            }),
            Condition::UnitMana { unit: at, cmp, n } => {
                unit(at).is_some_and(|u| cmp.holds(Self::mana(game, &u), self.value(current, n)))
            }
            Condition::UnitSame { unit: at, other } => match (unit(at), unit(other)) {
                (Some(a), Some(b)) => a.slot == b.slot,
                _ => false,
            },
            Condition::Timer { cmp, n } => cmp.holds(i64::from(self.timer), self.value(current, n)),
            Condition::CommandMost { unit, location } => {
                let mine = self.commands(game, current, unit, location);
                (0..8)
                    .filter(|&q| q != current && self.in_game(game, q))
                    .all(|q| self.commands(game, q, unit, location) < mine)
            }
            Condition::CommandLeast { unit, location } => {
                let mine = self.commands(game, current, unit, location);
                (0..8)
                    .filter(|&q| q != current && self.in_game(game, q))
                    .all(|q| self.commands(game, q, unit, location) > mine)
            }
            Condition::Score { player, cmp, n } => {
                let have = self.scores[usize::from(Self::one(current, player)) & 7];
                cmp.holds(i64::from(have), self.value(current, n))
            }
            Condition::Rank { of, most } => {
                let value = |p: u8| -> i64 {
                    match of {
                        RankOf::Kills => i64::from(game.mem(Mem::Kills, p)),
                        RankOf::Razings => i64::from(game.mem(Mem::Razings, p)),
                        RankOf::Both => i64::from(game.mem(Mem::Kills, p)) + i64::from(game.mem(Mem::Razings, p)),
                        RankOf::Custom => i64::from(self.scores[usize::from(p) & 7]),
                        RankOf::Gold => i64::from(game.resource(p, GOLD)),
                        RankOf::Lumber => i64::from(game.resource(p, LUMBER)),
                        RankOf::Oil => i64::from(game.resource(p, OIL)),
                    }
                };
                let mine = value(current);
                (0..8)
                    .filter(|&q| q != current && self.in_game(game, q))
                    .all(|q| if most { value(q) < mine } else { value(q) > mine })
            }
            Condition::Kills { player, cmp, n, of } => {
                let total: i64 = self
                    .players(game, current, player)
                    .iter()
                    .map(|&p| {
                        let units = i64::from(game.mem(Mem::Kills, p));
                        let buildings = i64::from(game.mem(Mem::Razings, p));
                        match of {
                            KillsOf::Units => units,
                            KillsOf::Buildings => buildings,
                            KillsOf::Both => units + buildings,
                        }
                    })
                    .sum();
                cmp.holds(total, self.value(current, n))
            }
            Condition::Opponents { player, cmp, n } => {
                let player = Self::one(current, player);
                let count = (0..8)
                    .filter(|&q| q != player && self.in_game(game, q) && !game.allied(player, q))
                    .count();
                cmp.holds(count as i64, self.value(current, n))
            }
            Condition::Mem {
                value,
                player,
                cmp,
                n,
            } => {
                let have = Self::mem(game, value, Self::one(current, player));
                cmp.holds(i64::from(have), self.value(current, n))
            }
            Condition::Allied {
                player,
                with,
                mutual,
            } => {
                let player = Self::one(current, player);
                self.players(game, current, with)
                    .iter()
                    .filter(|&&q| q != player)
                    .all(|&q| game.allied(player, q) && (!mutual || game.allied(q, player)))
            }
        }
    }

    /// BRF-02: the document's own briefing as (title, text, background), with the variables at
    /// their starting values and per-player ones as player 1 has them; `None` without one.
    pub fn opening_briefing(&self) -> Option<BriefingWords> {
        let b = self.doc.briefing.as_ref()?;
        Some(self.briefing_words(0, b))
    }

    fn briefing_words(&self, current: u8, b: &crate::doc::Briefing) -> BriefingWords {
        let mut title = self.print_to(current, &b.title, crate::doc::MAX_TEXT);
        title.truncate(crate::doc::MAX_BRIEFING_TITLE);
        let text = self.print_to(current, &b.text, crate::doc::MAX_BRIEFING_TEXT);
        let objectives = b
            .objectives
            .iter()
            .map(|o| self.print_to(current, o, crate::doc::MAX_OBJECTIVE))
            .collect();
        BriefingWords { title, text, objectives, background: b.background, music: b.music }
    }

    /// TXT-01: the text with each variable printed in decimal, cut at 199 bytes.
    fn print(&self, current: u8, parts: &[TextPart]) -> String {
        self.print_to(current, parts, MAX_TEXT)
    }

    fn print_to(&self, current: u8, parts: &[TextPart], max: usize) -> String {
        let mut out = String::new();
        for part in parts {
            match part {
                TextPart::Lit(s) => out.push_str(s),
                TextPart::Var(at) => out.push_str(&self.read(current, *at).to_string()),
            }
        }
        // Printable ASCII only, so any byte index is a character boundary.
        out.truncate(max);
        out
    }

    /// UV-05.
    fn pick(&mut self, game: &dyn Game, current: u8, pick: Pick, units: Units) -> Held {
        let found = self.selection(game, current, units);
        let chosen = match pick {
            Pick::First => found.first(),
            Pick::Random if found.is_empty() => None,
            Pick::Random => found.get(self.next_random() as usize % found.len()),
            Pick::Nearest => {
                let location = match units {
                    Units::Pick { location, .. } => location,
                    Units::Var(_) => 0,
                };
                let (cx, cy) = self.center(game, location);
                // `min_by_key` keeps the first of equals: ties go to unit-array order.
                found.iter().min_by_key(|u| {
                    let (dx, dy) = (
                        i64::from(u.x) - i64::from(cx),
                        i64::from(u.y) - i64::from(cy),
                    );
                    dx * dx + dy * dy
                })
            }
            // `max_by_key` keeps the last of equals, so the list is walked backwards.
            Pick::MostHp => found.iter().rev().max_by_key(|u| u.hp),
            Pick::LeastHp => found.iter().min_by_key(|u| u.hp),
        };
        chosen.map(|u| (u.slot, u.serial))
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
                let n = self.value(current, n).clamp(0, i64::from(i32::MAX)) as u32;
                if n == 0 {
                    return Flow::Next;
                }
                self.wait[list] = n;
                self.wait_owner[list] = Some(at);
                return Flow::Stop;
            }
            Action::Text {
                ref text,
                yellow,
                seconds,
            } => {
                let line = self.print(current, text);
                game.text(current, &line, yellow, seconds);
            }
            Action::Briefing(ref b) => {
                // A local action: shown for a person's own trigger only, and by the game it is for
                // (the game checks `player` against its local player). Nothing of the game's state
                // changes, so the machines stay in step.
                // Its objectives become the player's, as `act.objectives` would set them; one
                // that lists none shows the player's own.
                if let Some(set) = self.hud_list(b) {
                    self.objectives[list] = set;
                }
                if game.is_human(current) {
                    let mut words = self.briefing_words(current, b);
                    if b.objectives.is_empty() && self.doc.features & crate::doc::FEATURE_OBJECTIVES != 0 {
                        words.objectives = self.objectives[list]
                            .iter()
                            .map(|o| self.print_to(current, o, crate::doc::MAX_OBJECTIVE))
                            .collect();
                    }
                    game.briefing(current, &words);
                }
            }
            Action::NextScenario(ref file) => game.next_scenario(file),
            Action::Switch { switch, what } => {
                let i = usize::from(switch) - 1;
                self.switches[i] = match what {
                    SwitchDo::Set => true,
                    SwitchDo::Clear => false,
                    SwitchDo::Toggle => !self.switches[i],
                    SwitchDo::Random => self.next_random() & 1 == 1,
                };
                self.touched.insert(i as u16 + 1);
            }
            Action::Var { var, modify, n } => {
                let n = self.value(current, n);
                let index = usize::from(var.var);
                let signed = self.doc.vars[index].signed;
                for entry in self.targets(game, current, var) {
                    let old = self.vars[index][entry];
                    self.vars[index][entry] = change(signed, old, modify, n);
                }
            }
            Action::VarCopy { var, from } => {
                let index = usize::from(var.var);
                let signed = self.doc.vars[index].signed;
                let value = match from {
                    From::Var(other) => Some(self.read(current, other)),
                    From::Random(lo, hi) => {
                        // In 64 bits: the span of a u32 range does not fit in 32.
                        let span = (hi - lo + 1) as u64;
                        Some(lo + (u64::from(self.next_random()) % span) as i64)
                    }
                    From::Count(units) => Some(self.selection(game, current, units).len() as i64),
                    // UV-04: an empty variable leaves the target as it was.
                    From::Mem(value, player) => Some(i64::from(Self::mem(
                        game,
                        value,
                        Self::one(current, player),
                    ))),
                    From::Unit(unit, field) => {
                        self.unit_of(game, current, unit).map(|u| match field {
                            Field::Hp => i64::from(u.hp),
                            Field::Mana => Self::mana(game, &u),
                            Field::X => i64::from(u.x),
                            Field::Y => i64::from(u.y),
                            Field::Type => i64::from(u.kind),
                            Field::Owner => i64::from(u.owner),
                        })
                    }
                };
                if let Some(value) = value {
                    for entry in self.targets(game, current, var) {
                        self.vars[index][entry] = store(signed, value);
                    }
                }
            }
            Action::Location { location, to } => {
                let first = self.selection(game, current, to).first().copied();
                if let (Some(unit), Some(l)) =
                    (first, self.locations[usize::from(location)].as_mut())
                {
                    // The size stays; the centre becomes the unit's tile. Not kept on the map.
                    let dx = i32::from(unit.x) - (l.left + l.right).div_euclid(2);
                    let dy = i32::from(unit.y) - (l.top + l.bottom).div_euclid(2);
                    l.left += dx;
                    l.right += dx;
                    l.top += dy;
                    l.bottom += dy;
                }
            }
            Action::Create {
                count,
                unit,
                location,
                player,
                keep,
            } => {
                let owner = Self::one(current, player);
                let count = self.value(current, count).clamp(0, 255);
                let mut made = 0;
                let mut first = None;
                if game.present(owner) {
                    let (x, y) = self.center_tile(game, location);
                    // Fewer when there is no room: the first one that cannot be placed ends it.
                    for _ in 0..count {
                        let Some(slot) = game.create(x, y, unit, owner) else {
                            break;
                        };
                        if first.is_none() {
                            first = game.unit(slot).map(|u| (u.slot, u.serial));
                        }
                        made += 1;
                    }
                }
                if made < count {
                    self.dry(game, current, at, &format!("act.create: made {made} of {count} (no room, or no such player)"));
                }
                // `keep` gets the first one made, or is emptied when none was.
                if let Some(keep) = keep {
                    self.hold(current, keep, first);
                }
            }
            Action::Kill(units) => {
                // Chosen first, then killed: a death does not change who was selected.
                for unit in self.picked(game, current, at, "act.kill", units) {
                    game.kill(unit.slot);
                }
            }
            Action::Remove(units) => {
                for unit in self.picked(game, current, at, "act.remove", units) {
                    game.remove(unit.slot);
                }
            }
            Action::Move { units, location } => {
                let (x, y) = self.center_tile(game, location);
                for unit in self.picked(game, current, at, "act.move", units) {
                    // A building stays where it is.
                    if !game.unit_kind(unit.kind).building {
                        if !game.relocate(unit.slot, x, y) {
                            self.dry(game, current, at, "act.move: a unit could not be put there (no room, or the game refused)");
                        }
                    }
                }
            }
            Action::Give { units, to } => {
                let owner = Self::one(current, to);
                if owner == NEUTRAL || game.present(owner) {
                    for unit in self.picked(game, current, at, "act.give", units) {
                        if unit.owner != owner {
                            game.give(unit.slot, owner);
                        }
                    }
                }
            }
            Action::Order { units, order } => {
                let found = self.picked(game, current, at, "act.order", units);
                let place = match order {
                    Order::Move(l) | Order::Patrol(l) | Order::AttackAt(l) => {
                        Some(self.center_tile(game, l))
                    }
                    _ => None,
                };
                // An empty target, or one inside something, gives no order.
                let target = match order {
                    Order::AttackUnit(t) | Order::Follow(t) | Order::Board(t) => {
                        match self.unit_of(game, current, t).filter(|u| !u.inside) {
                            Some(target) => Some(target),
                            None => return Flow::Next,
                        }
                    }
                    _ => None,
                };
                for unit in found {
                    match (place, target) {
                        (Some((x, y)), _) => game.order(unit.slot, order.id(), x, y, None),
                        // A unit is not sent after itself.
                        (_, Some(t)) if t.slot != unit.slot => {
                            game.order(unit.slot, order.id(), t.x, t.y, Some(t.slot));
                        }
                        (_, Some(_)) => {}
                        (None, None) => game.order(unit.slot, order.id(), unit.x, unit.y, None),
                    }
                }
            }
            Action::Hp {
                units,
                modify,
                n,
                percent,
            } => {
                let n = i64::from(self.amount(current, n));
                for unit in self.picked(game, current, at, "act.hp", units) {
                    let max = i64::from(game.unit_kind(unit.kind).max_hp.max(1));
                    // UNI-03: a percent is of the type's maximum, rounded down.
                    let n = if percent {
                        max * n.min(1_000_000) / 100
                    } else {
                        n
                    };
                    let hp = match modify {
                        Mod::Add => i64::from(unit.hp) + n,
                        Mod::Subtract => i64::from(unit.hp) - n,
                        _ => n,
                    };
                    // Kept in 1..max: `act.kill` is what kills.
                    game.set_hp(unit.slot, hp.clamp(1, max) as u16);
                }
            }
            Action::Mana { units, modify, n } => {
                let n = i64::from(self.amount(current, n));
                for unit in self.picked(game, current, at, "act.mana", units) {
                    // Units without mana are skipped.
                    if !game.unit_kind(unit.kind).mana {
                        continue;
                    }
                    let mana = match modify {
                        Mod::Add => i64::from(unit.mana) + n,
                        Mod::Subtract => i64::from(unit.mana) - n,
                        _ => n,
                    };
                    // VAR-04: kept inside the value's one byte.
                    game.set_mana(unit.slot, mana.clamp(0, 255) as u8);
                }
            }
            Action::Resources {
                player,
                modify,
                n,
                resource,
            } => {
                let n = self.amount(current, n);
                for p in self.players(game, current, player) {
                    for &k in stores(resource) {
                        // VAR-04: read unsigned, the result kept inside the value's size.
                        let value = game.resource(p, k);
                        let new = match modify {
                            Mod::Add => value.saturating_add(n),
                            Mod::Subtract => value.saturating_sub(n),
                            _ => n,
                        };
                        game.set_resource(p, k, new);
                    }
                }
            }
            Action::UvarSet { var, pick, units } => {
                let chosen = self.pick(game, current, pick, units);
                if chosen.is_none() {
                    self.dry(game, current, at, "act.uvar.set: no unit was selected, the variable is empty");
                }
                self.hold(current, var, chosen);
            }
            Action::UvarCopy { var, from } => {
                // What it holds now: a reference to a unit that has died is copied as empty.
                let unit = self
                    .unit_of(game, current, from)
                    .map(|u| (u.slot, u.serial));
                self.hold(current, var, unit);
            }
            Action::UvarClear { var } => self.hold(current, var, None),
            Action::Timer { modify, n } => {
                let n = self.value(current, n).clamp(0, TICKS_MAX);
                let timer = match modify {
                    Mod::Add => i64::from(self.timer) + n,
                    Mod::Subtract => i64::from(self.timer) - n,
                    _ => n,
                };
                // A result of 0 stops it (VAR-05).
                self.timer = timer.clamp(0, TICKS_MAX) as u32;
            }
            Action::TimerPause(paused) => self.timer_paused = paused,
            Action::Cast {
                caster,
                spell,
                aim,
                free,
            } => {
                let Some(unit) = self.unit_of(game, current, caster).filter(|u| !u.inside) else {
                    self.dry(game, current, at, "act.cast: the caster is gone or inside something");
                    return Flow::Next;
                };
                // Nothing without the research, unless it is free.
                if !free && !game.spell_known(unit.owner, spell.bit) {
                    self.dry(game, current, at, "act.cast: the spell is not researched");
                    return Flow::Next;
                }
                let (x, y, target) = match aim {
                    Aim::Unit(t) => match self.unit_of(game, current, t).filter(|u| !u.inside) {
                        Some(t) => (t.x, t.y, Some(t.slot)),
                        None => {
                            self.dry(game, current, at, "act.cast: the target is gone or inside something");
                            return Flow::Next;
                        }
                    },
                    Aim::Location(l) => {
                        let (x, y) = self.center_tile(game, l);
                        (x, y, None)
                    }
                    Aim::Caster => (unit.x, unit.y, None),
                };
                // Free: the caster is given the mana the cast will take.
                if free && game.unit_kind(unit.kind).mana {
                    let mana = u16::from(unit.mana) + u16::from(game.spell_cost(spell.order));
                    game.set_mana(unit.slot, mana.min(255) as u8);
                }
                game.cast(unit.slot, spell.order, x, y, target);
            }
            Action::Invincible { units, what } => {
                for unit in self.picked(game, current, at, "act.invincible", units) {
                    let on = match what {
                        Toggle::On => true,
                        Toggle::Off => false,
                        Toggle::Toggle => !game.invincible(unit.slot),
                    };
                    game.set_invincible(unit.slot, on);
                }
            }
            Action::Mine { units, modify, n } => {
                let n = self.amount(current, n);
                for unit in self.picked(game, current, at, "act.mine", units) {
                    if !game.unit_kind(unit.kind).resource {
                        continue;
                    }
                    let left = game.resource_left(unit.slot);
                    let new = match modify {
                        Mod::Add => left.saturating_add(n),
                        Mod::Subtract => left.saturating_sub(n),
                        _ => n,
                    };
                    game.set_resource_left(unit.slot, new);
                }
            }
            Action::Mem {
                value,
                player,
                modify,
                n,
            } => {
                let which = match value {
                    Mem::Gold => GOLD,
                    Mem::Lumber => LUMBER,
                    Mem::Oil => OIL,
                    // The parser lets only the writable ones through.
                    _ => return Flow::Next,
                };
                let n = self.amount(current, n);
                for p in self.players(game, current, player) {
                    let value = game.resource(p, which);
                    let new = match modify {
                        Mod::Add => value.saturating_add(n),
                        Mod::Subtract => value.saturating_sub(n),
                        _ => n,
                    };
                    game.set_resource(p, which, new);
                }
            }
            Action::Score { player, modify, n } => {
                let n = self.amount(current, n);
                for p in self.players(game, current, player) {
                    let slot = &mut self.scores[usize::from(p) & 7];
                    *slot = match modify {
                        Mod::Add => slot.saturating_add(n),
                        Mod::Subtract => slot.saturating_sub(n),
                        _ => n,
                    };
                }
            }
            Action::Transform { units, to } => {
                for unit in self.picked(game, current, at, "act.transform", units) {
                    if unit.kind == to {
                        continue;
                    }
                    let old_max = u32::from(game.unit_kind(unit.kind).max_hp.max(1));
                    if game.transform(unit.slot, to) {
                        // The same share of the new type's hit points, and at least 1.
                        let max = u32::from(game.unit_kind(to).max_hp.max(1));
                        let hp = (u32::from(unit.hp) * max / old_max).clamp(1, max);
                        game.set_hp(unit.slot, hp as u16);
                    } else {
                        self.dry(game, current, at, "act.transform: that unit cannot become that type (a different movement class, or a size that does not match)");
                    }
                }
            }
            Action::Alliance {
                player,
                with,
                ally,
                mutual,
            } => {
                let with = self.players(game, current, with);
                for a in self.players(game, current, player) {
                    for &b in with.iter().filter(|&&b| b != a) {
                        game.set_allied(a, b, ally);
                        if mutual {
                            game.set_allied(b, a, ally);
                        }
                    }
                }
            }
            Action::Vision {
                player,
                with,
                share,
                mutual,
            } => {
                let with = self.players(game, current, with);
                for a in self.players(game, current, player) {
                    for &b in with.iter().filter(|&&b| b != a) {
                        game.set_vision(a, b, share);
                        if mutual {
                            game.set_vision(b, a, share);
                        }
                    }
                }
            }
            Action::Reveal { players, location } => {
                if let Some((left, top, right, bottom)) = self.tiles(game, location) {
                    for p in self.players(game, current, players) {
                        game.reveal(p, left, top, right, bottom);
                    }
                }
            }
            Action::Allow {
                player,
                what,
                id,
                allow,
            } => {
                for p in self.players(game, current, player) {
                    game.set_allowed(p, what, id, allow);
                }
            }
            Action::Center { player, location } | Action::Ping { player, location } => {
                if let Some((l, t, r, b)) = self.tiles(game, location) {
                    let (x, y) = (((u16::from(l) + u16::from(r)) / 2) as u8, ((u16::from(t) + u16::from(b)) / 2) as u8);
                    for p in self.players(game, current, player) {
                        if matches!(*action, Action::Center { .. }) {
                            game.center_view(p, x, y);
                        } else {
                            game.ping(p, x, y);
                        }
                    }
                }
            }
            Action::Sound { player, ref sound } => {
                for p in self.players(game, current, player) {
                    game.play_sound(p, &sound);
                }
            }
            Action::Pause { on } => game.set_paused(on),
            // Shown when the step ends, with the variables as they are then.
            Action::Objectives(ref lines) => self.objectives[list] = lines.clone(),
            Action::Ai { player, script } => {
                for p in self.players(game, current, player) {
                    game.start_ai(p, script);
                }
            }
            Action::Terrain { location, remove } => {
                if let Some((left, top, right, bottom)) = self.tiles(game, location) {
                    game.clear_terrain(remove, left, top, right, bottom);
                }
            }
        }
        Flow::Next
    }
}

fn stores(resource: Resource) -> &'static [usize] {
    match resource {
        Resource::Gold => &[GOLD],
        Resource::Lumber => &[LUMBER],
        Resource::Oil => &[OIL],
        Resource::All => &[GOLD, LUMBER, OIL],
    }
}

/// A variable's 32 bits as the number it stands for.
fn as_number(var: &Var, bits: u32) -> i64 {
    if var.signed {
        i64::from(bits as i32)
    } else {
        i64::from(bits)
    }
}

/// A number brought into a variable's range and stored as its 32 bits.
fn store(signed: bool, value: i64) -> u32 {
    if signed {
        value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32 as u32
    } else {
        value.clamp(0, i64::from(u32::MAX)) as u32
    }
}

/// VAR-02. `n` is first brought into the variable's range.
fn change(signed: bool, old: u32, modify: Mod, n: i64) -> u32 {
    let n = store(signed, n);
    if signed {
        let (a, b) = (old as i32, n as i32);
        (match modify {
            Mod::Set => b,
            Mod::Add => a.wrapping_add(b),
            Mod::Subtract => a.wrapping_sub(b),
            Mod::Multiply => a.wrapping_mul(b),
            // Both leave the value as it was when `n` is 0. Rust's `/` and `%` truncate toward
            // zero and give the remainder the dividend's sign, as the spec asks.
            Mod::Divide if b != 0 => a.wrapping_div(b),
            Mod::Mod if b != 0 => a.wrapping_rem(b),
            Mod::Divide | Mod::Mod => a,
        }) as u32
    } else {
        match modify {
            Mod::Set => n,
            Mod::Add => old.wrapping_add(n),
            // Stops at 0.
            Mod::Subtract => old.saturating_sub(n),
            Mod::Multiply => old.wrapping_mul(n),
            Mod::Divide if n != 0 => old / n,
            Mod::Mod if n != 0 => old % n,
            Mod::Divide | Mod::Mod => old,
        }
    }
}

#[cfg(test)]
mod tests;
