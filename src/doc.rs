//! The trigger document (spec §3, §4): the `TRIG` section's header and its JSON, parsed and checked.
//!
//! This version reads nearly all of it. A document that uses a part of the spec it does not run is
//! refused with the code `unsupported` and a JSON pointer to that part, so a map never half-works:
//! the blocks named in `LATER_ACTIONS`.

use core::cell::RefCell;
use w2r_formats::json::{self, Value};

/// The newest section format read.
pub const FORMAT: u16 = 1;
/// The largest document (DOC-01).
pub const MAX_DOCUMENT: usize = 1024 * 1024;
/// The most variables, and the most unit variables, a document may declare.
pub const MAX_VARS: usize = 4096;
/// The longest text after placeholders (TXT-01).
pub const MAX_TEXT: usize = 199;
/// The longest briefing text (BRF-01), and the longest briefing title the host shows.
pub const MAX_BRIEFING_TEXT: usize = 2000;
pub const MAX_BRIEFING_TITLE: usize = 64;
/// The most objectives a briefing lists, and the longest one.
pub const MAX_OBJECTIVES: usize = 8;
pub const MAX_OBJECTIVE: usize = 120;
/// How many of the objectives the HUD shows, and how much of each: the host gives a plugin 4 HUD
/// lines of 64 bytes, and the countdown keeps one.
pub const MAX_HUD_OBJECTIVES: usize = 3;
pub const MAX_HUD_OBJECTIVE: usize = 64;

/// An objective as its HUD line: a dash before it, as the campaign's objectives have, and the whole
/// line within `MAX_HUD_OBJECTIVE` bytes. The host refuses a longer line rather than cutting it, so
/// the dash has to come out of the text's share.
pub fn hud_line(text: &str) -> String {
    let mut line = if text.starts_with('-') { text.to_owned() } else { format!("-{text}") };
    // Printable ASCII only, so any byte index is a character boundary.
    line.truncate(MAX_HUD_OBJECTIVE);
    line
}
/// The longest next scenario file name (NXT-01).
pub const MAX_SCENARIO_FILE: usize = 64;

/// A briefing (BRF-01): the title, the text and which of the four backgrounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Briefing {
    pub title: Vec<TextPart>,
    pub text: Vec<TextPart>,
    /// 0 human, 1 orc, 2 humanExpansion, 3 orcExpansion.
    pub background: u8,
    /// The objectives listed beside the text: up to `MAX_OBJECTIVES` short lines (BRF-01).
    pub objectives: Vec<Vec<TextPart>>,
    /// The song played while it shows, one of [`SONGS`] (`requires` `music`); `None` is the
    /// game's war room song for the background.
    pub music: Option<&'static str>,
}

/// The game's songs by the host's ids, and `silence` for none.
pub const SONGS: [&str; 20] = [
    "human1",
    "human2",
    "human3",
    "human4",
    "human5",
    "human6",
    "orc1",
    "orc2",
    "orc3",
    "orc4",
    "orc5",
    "orc6",
    "human_war_room",
    "orc_war_room",
    "human_victory",
    "orc_victory",
    "human_defeat",
    "orc_defeat",
    "disco",
    "silence",
];

/// Why a document is refused: a validation code (VAL-01) and a JSON pointer to the place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub code: &'static str,
    pub pointer: String,
}

fn fault<T>(code: &'static str, pointer: &str) -> Result<T, Fault> {
    Err(Fault {
        code,
        pointer: pointer.to_owned(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    AtLeast,
    AtMost,
    Exactly,
}

impl Cmp {
    pub fn holds(self, value: i64, n: i64) -> bool {
        match self {
            Cmp::AtLeast => value >= n,
            Cmp::AtMost => value <= n,
            Cmp::Exactly => value == n,
        }
    }
}

/// Who a block is about (`Players`, PLY-01), as far as this version goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Players {
    /// `P1`..`P8` as 0..7.
    P(u8),
    Current,
    All,
    Humans,
    Computers,
    /// In the game, not the current player, and allied with it in the game's alliance table.
    Allies,
    /// In the game, not the current player, and not allied with it.
    Foes,
    /// The neutral player (15): only where units are selected, counted or given.
    Neutral,
}

/// One player (`Player`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// `P1`..`P8` as 0..7.
    P(u8),
    Current,
    /// Only where a unit can be given to the neutral player.
    Neutral,
}

/// The neutral player's number in the game.
pub const NEUTRAL: u8 = 15;
/// Unit type ids are 0 to this.
pub const UNIT_TYPE_MAX: u8 = 109;

/// Layer bits of a location (LOC-02).
pub const LAND: u8 = 1;
pub const SEA: u8 = 2;
pub const AIR: u8 = 4;

/// A rectangle of tiles: `left` and `top` are inside, `right` and `bottom` are not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// 1..=255.
    pub id: u8,
    /// As the map maker wrote it: the inspector labels the outline with it.
    pub name: String,
    pub left: u8,
    pub top: u8,
    pub right: u8,
    pub bottom: u8,
    /// `LAND`, `SEA`, `AIR` bits.
    pub layers: u8,
}

/// A declared variable (§6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Var {
    pub name: String,
    /// One value for each player, or one for all.
    pub per_player: bool,
    /// An i32, or a u32.
    pub signed: bool,
    /// The starting value, as its 32 bits.
    pub initial: u32,
}

/// A declared unit variable (§7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitVar {
    pub name: String,
    pub per_player: bool,
    /// UV-03: the map's placed unit it starts with, by its place in the `UNIT` section.
    pub placed: Option<u16>,
}

/// A variable to read: its place in [`Document::vars`], and whose value for a per-player one
/// (`None` for a global one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VarRef {
    pub var: u16,
    pub player: Option<Who>,
}

/// A variable to change: every player of `players` for a per-player one (`None` for a global one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VarTarget {
    pub var: u16,
    pub players: Option<Players>,
}

/// A unit variable: its place in [`Document::unit_vars`], and whose for a per-player one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitRef {
    pub var: u16,
    pub player: Option<Who>,
}

/// A number in a block: written out, or a variable's value when the block runs (NUM-01).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Num {
    N(i64),
    Var(VarRef),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Gold,
    Lumber,
    Oil,
    /// Conditions: the sum of the three. Actions: each of the three.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mod {
    Set,
    Add,
    Subtract,
    /// The last three are for variables only (VAR-02).
    Multiply,
    Divide,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchDo {
    Set,
    Clear,
    Toggle,
    Random,
}

/// Which unit types a block is about (`UnitFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitFilter {
    Type(u8),
    Any,
    /// Every unit that is not a building.
    Men,
    Buildings,
    Workers,
}

/// What a worker carries, for a `where` filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cargo {
    Gold,
    Lumber,
    /// Gold, lumber, or a tanker's oil.
    Any,
    None,
}

/// One `where` filter of a selection (UNI-04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Hp { cmp: Cmp, n: Num, percent: bool },
    Mana { cmp: Cmp, n: Num },
    Finished(bool),
    Carrying(Cargo),
    Type(UnitFilter),
}

/// A unit selection (UNI-01).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    /// The unit a variable holds, or none.
    Var(UnitRef),
    Pick {
        /// 0: all of them; else the first so many.
        count: Num,
        unit: UnitFilter,
        player: Players,
        /// 0: anywhere.
        location: u8,
        /// 0: no `where`; else one more than the list's place in [`Document::filters`].
        filters: u16,
    },
}

/// A named game value (spec §9.4). Each is one number for each player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mem {
    Gold,
    Lumber,
    Oil,
    GoldMined,
    LumberMined,
    OilMined,
    UnitsAlive,
    BuildingsStanding,
    UnitsLost,
    BuildingsLost,
    Kills,
    Razings,
    Rescued,
    Delivered,
    /// 0 human, 1 orc.
    Race,
    /// 0 human, 1 computer, 2 passive, 3 none.
    Controller,
}

impl Mem {
    /// Only the three stores can be written.
    pub fn writable(self) -> bool {
        matches!(self, Mem::Gold | Mem::Lumber | Mem::Oil)
    }
}

/// What of a player's kills `cond.kills` counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillsOf {
    Units,
    Buildings,
    Both,
}

/// What `cond.rank` compares between players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankOf {
    Kills,
    Razings,
    Both,
    Custom,
    Gold,
    Lumber,
    Oil,
}

/// What a spell is aimed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Unit(UnitRef),
    Location(u8),
    /// A spell with no target in the spec: it is cast where the caster stands.
    Caster,
}

/// A spell of `act.cast`: the game's order id, and the bit that says a player knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spell {
    pub order: u8,
    pub bit: u8,
}

/// `on`, `off` or `toggle` of `act.invincible`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    On,
    Off,
    Toggle,
}

/// Which of the game's tables `act.allow` changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allow {
    Unit,
    Upgrade,
    Spell,
}

/// What `act.terrain` clears.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    Trees,
    Rocks,
    Walls,
}

/// Optional features (spec §8.1), as bits of [`Document::features`].
pub const FEATURE_TIMER: u16 = 1;
pub const FEATURE_INVINCIBLE: u16 = 2;
pub const FEATURE_COMMAND_MOST: u16 = 4;
pub const FEATURE_TERRAIN: u16 = 8;
pub const FEATURE_AI: u16 = 16;
pub const FEATURE_CUES: u16 = 32;
pub const FEATURE_PAUSE: u16 = 64;
pub const FEATURE_SCORE: u16 = 128;
pub const FEATURE_OBJECTIVES: u16 = 256;
pub const FEATURE_MUSIC: u16 = 512;
/// The optional features this engine runs (OPT-02).
pub const FEATURES: u16 = FEATURE_TIMER
    | FEATURE_INVINCIBLE
    | FEATURE_COMMAND_MOST
    | FEATURE_TERRAIN
    | FEATURE_AI
    | FEATURE_CUES
    | FEATURE_PAUSE
    | FEATURE_SCORE
    | FEATURE_OBJECTIVES
    | FEATURE_MUSIC;
const FEATURE_NAMES: [(&str, u16); 10] = [
    ("music", FEATURE_MUSIC),
    ("objectives", FEATURE_OBJECTIVES),
    ("score", FEATURE_SCORE),
    ("cues", FEATURE_CUES),
    ("pause", FEATURE_PAUSE),
    ("aiScripts", FEATURE_AI),
    ("timer", FEATURE_TIMER),
    ("invincible", FEATURE_INVINCIBLE),
    ("commandMost", FEATURE_COMMAND_MOST),
    ("terrain", FEATURE_TERRAIN),
];

/// How `act.uvar.set` chooses among the selected units (UV-05).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    First,
    Random,
    Nearest,
    MostHp,
    LeastHp,
}

/// What of a unit `act.var.copy` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Hp,
    Mana,
    X,
    Y,
    Type,
    Owner,
}

/// Where `act.var.copy` takes its value from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Var(VarRef),
    /// `lo..=hi`.
    Random(i64, i64),
    /// How many units are selected.
    Count(Units),
    Unit(UnitRef, Field),
    Mem(Mem, Who),
}

/// An order of `act.order`, with the game's order id in [`Order::id`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Stop,
    Stand,
    Move(u8),
    Patrol(u8),
    /// Attack-move to a location.
    AttackAt(u8),
    AttackUnit(UnitRef),
    Follow(UnitRef),
    /// Get into a transport.
    Board(UnitRef),
    /// A transport puts out everyone aboard, as its Unload button does.
    Unload,
}

impl Order {
    pub fn id(self) -> u8 {
        match self {
            Order::Stop => 2,
            // The game has no order of its own for boarding: a land unit that is moved to its
            // own transport gets in.
            Order::Move(_) | Order::Board(_) => 3,
            Order::Patrol(_) => 5,
            Order::Follow(_) => 6,
            Order::AttackAt(_) | Order::AttackUnit(_) => 8,
            Order::Stand => 13,
            Order::Unload => 29,
        }
    }
}

/// A piece of a text: literal bytes, or a variable printed in decimal (TXT-01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextPart {
    Lit(String),
    Var(VarRef),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    Always,
    Never,
    Elapsed {
        cmp: Cmp,
        n: Num,
    },
    /// `switch` is 1..=256.
    Switch {
        switch: u16,
        set: bool,
    },
    Var {
        var: VarRef,
        cmp: Cmp,
        n: Num,
    },
    Accumulate {
        player: Players,
        cmp: Cmp,
        n: Num,
        resource: Resource,
    },
    /// Finished units of `unit` owned by `player` in `location` (0: anywhere), compared to `n`.
    Command {
        player: Players,
        cmp: Cmp,
        n: Num,
        unit: UnitFilter,
        location: u8,
    },
    UnitAlive {
        unit: UnitRef,
        alive: bool,
    },
    UnitIn {
        unit: UnitRef,
        location: u8,
    },
    UnitType {
        unit: UnitRef,
        is: UnitFilter,
    },
    UnitOwner {
        unit: UnitRef,
        player: Players,
    },
    UnitHp {
        unit: UnitRef,
        cmp: Cmp,
        n: Num,
        percent: bool,
    },
    UnitMana {
        unit: UnitRef,
        cmp: Cmp,
        n: Num,
    },
    UnitSame {
        unit: UnitRef,
        other: UnitRef,
    },
    /// The countdown compared to `n`.
    Timer {
        cmp: Cmp,
        n: Num,
    },
    /// The current player has more finished matching units there than each other player in the
    /// game; a tie is false.
    CommandMost {
        unit: UnitFilter,
        location: u8,
    },
    Kills {
        player: Players,
        cmp: Cmp,
        n: Num,
        of: KillsOf,
    },
    /// The player's custom score (`act.score`) compared to `n`.
    Score {
        player: Who,
        cmp: Cmp,
        n: Num,
    },
    /// The current player is strictly first (`most`) or strictly last of the players in the game
    /// on `of`; a tie is false.
    Rank {
        of: RankOf,
        most: bool,
    },
    /// The current player has fewer finished matching units there than each other player in the
    /// game; a tie is false.
    CommandLeast {
        unit: UnitFilter,
        location: u8,
    },
    /// The players in the game other than `player` that it is not allied with.
    Opponents {
        player: Who,
        cmp: Cmp,
        n: Num,
    },
    Mem {
        value: Mem,
        player: Who,
        cmp: Cmp,
        n: Num,
    },
    /// `player` treats every one of `with` as an ally (and they it, when `mutual`).
    Allied {
        player: Who,
        with: Players,
        mutual: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Victory,
    Defeat,
    Preserve,
    Wait(Num),
    Comment,
    /// BRF-02: shows a briefing and waits for Continue (single player, the local player's own).
    Briefing(Briefing),
    /// NXT-01: the map to start after a victory.
    NextScenario(String),
    Text {
        text: Vec<TextPart>,
        yellow: bool,
        /// 1..=60.
        seconds: u8,
    },
    Switch {
        switch: u16,
        what: SwitchDo,
    },
    Var {
        var: VarTarget,
        modify: Mod,
        n: Num,
    },
    VarCopy {
        var: VarTarget,
        from: From,
    },
    /// Moves a location so its centre is the first selected unit's tile (LOC-03).
    Location {
        location: u8,
        to: Units,
    },
    /// `count` units of type `unit` for `player` at the centre of `location`; `keep` gets the
    /// first one made.
    Create {
        count: Num,
        unit: u8,
        location: u8,
        player: Who,
        keep: Option<UnitRef>,
    },
    Kill(Units),
    /// Takes them out of the game with no death.
    Remove(Units),
    /// Puts each on the free tile nearest the location's centre; one with no room stays.
    Move {
        units: Units,
        location: u8,
    },
    Give {
        units: Units,
        to: Who,
    },
    Order {
        units: Units,
        order: Order,
    },
    Hp {
        units: Units,
        modify: Mod,
        n: Num,
        percent: bool,
    },
    Mana {
        units: Units,
        modify: Mod,
        n: Num,
    },
    Resources {
        player: Players,
        modify: Mod,
        n: Num,
        resource: Resource,
    },
    UvarSet {
        var: UnitRef,
        pick: Pick,
        units: Units,
    },
    UvarCopy {
        var: UnitRef,
        from: UnitRef,
    },
    UvarClear {
        var: UnitRef,
    },
    /// Changes the countdown (VAR-05).
    Timer {
        modify: Mod,
        n: Num,
    },
    /// Pauses (`true`) or resumes the countdown.
    TimerPause(bool),
    Cast {
        caster: UnitRef,
        spell: Spell,
        aim: Aim,
        free: bool,
    },
    Invincible {
        units: Units,
        what: Toggle,
    },
    /// Changes the gold or oil left in the selected mines, oil patches and platforms.
    Mine {
        units: Units,
        modify: Mod,
        n: Num,
    },
    Mem {
        value: Mem,
        player: Players,
        modify: Mod,
        n: Num,
    },
    /// Changes the custom score.
    Score {
        player: Players,
        modify: Mod,
        n: Num,
    },
    Transform {
        units: Units,
        to: u8,
    },
    Alliance {
        player: Players,
        with: Players,
        ally: bool,
        mutual: bool,
    },
    Vision {
        player: Players,
        with: Players,
        share: bool,
        mutual: bool,
    },
    Reveal {
        players: Players,
        location: u8,
    },
    Allow {
        player: Players,
        what: Allow,
        /// The bit in the game's table (0..=31), found from the document's `id`: a unit type, an
        /// upgrade id or a spell name.
        id: u8,
        allow: bool,
    },
    Terrain {
        location: u8,
        remove: Terrain,
    },
    /// Starts a computer player on one of the game's AI scripts (an extension; `requires` `aiScripts`).
    Ai {
        player: Players,
        script: u8,
    },
    /// Centres the view on a location for the players named (Center View; `requires` `cues`).
    Center {
        player: Players,
        location: u8,
    },
    /// Marks a location on the minimap for the players named (Minimap Ping; `cues`).
    Ping {
        player: Players,
        location: u8,
    },
    /// Plays a sound for the players named (Play WAV; `cues`): a tone or a file under the game's `Data`.
    Sound {
        player: Players,
        sound: String,
    },
    /// Pauses (`on`) or resumes the game (Pause Game and Unpause Game; `pause`).
    Pause {
        on: bool,
    },
    /// Makes these the objectives of the player the trigger runs for, in place of the ones before;
    /// none clears them (`requires` `objectives`). They show in the top-left corner of the HUD
    /// (the first `MAX_HUD_OBJECTIVES`), with the variables printed again at every step, and on a
    /// later briefing that lists none of its own.
    Objectives(Vec<Vec<TextPart>>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    /// The map maker's name for it, empty without one: the inspector shows it.
    pub name: String,
    /// Bit `p` set: player `p` (0..7) runs a copy. `All` sets all eight.
    pub owners: u8,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    /// 1..=255 (RUN-08).
    pub cycle_ticks: u32,
    /// `gameRules` `"off"` (the default): the game's own victory and defeat rules do not run
    /// (RUN-09).
    pub rules_off: bool,
    /// In the document's order; ids are distinct.
    pub locations: Vec<Location>,
    pub vars: Vec<Var>,
    pub unit_vars: Vec<UnitVar>,
    /// The switches the document names, by id (1 to 256).
    pub switch_names: Vec<(u16, String)>,
    /// The `where` lists of the selections, each 1 to 8 filters long.
    pub filters: Vec<Vec<Where>>,
    /// The optional features the document asks for (`requires`), as `FEATURE_` bits.
    pub features: u16,
    /// BRF-02: shown before the first step of a single-player match.
    pub briefing: Option<Briefing>,
    pub triggers: Vec<Trigger>,
}

/// Blocks the spec defines and this version does not run.
const LATER_ACTIONS: [&str; 0] = [];

/// The game's AI scripts by the names the stock ones go by (`Rez\ai.bin`: 0 to 127; 0x20 to 0x52 are the campaign's).
const AI_SCRIPTS: [(&str, u8); 4] = [("landAttack", 0), ("passive", 1), ("sea", 0x19), ("air", 0x1a)];

/// Section flag bit 0: the body after the header is a zlib stream (deflate) of the JSON document.
pub const FLAG_DEFLATED: u16 = 1;

/// The `TRIG` section's body: the 12-byte header (spec §4.2) and the document after it, plain or
/// deflated (`FLAG_DEFLATED`). The size limit is on the JSON: a deflated body is inflated only up
/// to `MAX_DOCUMENT` bytes, and a longer one is refused as `too_large`.
pub fn parse_section(body: &[u8]) -> Result<Document, Fault> {
    if body.len() < 12 || &body[..4] != b"W2TR" {
        return fault("bad_section", "");
    }
    let format = u16::from_le_bytes([body[4], body[5]]);
    let flags = u16::from_le_bytes([body[6], body[7]]);
    let length = u32::from_le_bytes([body[8], body[9], body[10], body[11]]) as usize;
    if format == 0 || format > FORMAT {
        return fault("bad_version", "");
    }
    if flags & !FLAG_DEFLATED != 0 || length != body.len() - 12 {
        return fault("bad_section", "");
    }
    if flags & FLAG_DEFLATED == 0 {
        return parse_document(&body[12..]);
    }
    match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&body[12..], MAX_DOCUMENT) {
        Ok(json) => parse_document(&json),
        Err(e) if e.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput => fault("too_large", ""),
        Err(_) => fault("bad_section", ""),
    }
}

/// The JSON document alone.
pub fn parse_document(raw: &[u8]) -> Result<Document, Fault> {
    if raw.len() > MAX_DOCUMENT {
        return fault("too_large", "");
    }
    let Ok(root) = json::parse(raw) else {
        return fault("not_json", "");
    };
    let Some(pairs) = root.as_object() else {
        return fault("bad_type", "");
    };
    const KEYS: [&str; 10] = [
        "format",
        "cycleTicks",
        "gameRules",
        "briefing",
        "requires",
        "locations",
        "switches",
        "vars",
        "unitVars",
        "triggers",
    ];
    if let Some((key, _)) = pairs.iter().find(|(k, _)| !KEYS.contains(&k.as_str())) {
        return fault("unknown_field", &format!("/{key}"));
    }
    match root.get("format") {
        None => return fault("missing_field", "/format"),
        Some(v) => match v.as_str() {
            None => return fault("bad_type", "/format"),
            Some("war2-triggers") => {}
            Some(_) => return fault("bad_value", "/format"),
        },
    }
    let cycle_ticks = match root.get("cycleTicks") {
        None => 1,
        Some(v) => int(v, "/cycleTicks", 1, 255)?,
    };
    let rules_off = match root.get("gameRules") {
        None => true,
        Some(v) => choice(v, "/gameRules", &[("off", true), ("keep", false)])?,
    };
    let mut locations = Vec::new();
    let mut vars = Vec::new();
    let mut unit_vars = Vec::new();
    let mut switches = Vec::new();
    let mut features = 0u16;
    for key in ["requires", "locations", "switches", "vars", "unitVars"] {
        let Some(v) = root.get(key) else { continue };
        let at = format!("/{key}");
        let Some(items) = v.as_array() else {
            return fault("bad_type", &at);
        };
        match key {
            "locations" => locations = location_list(items, &at)?,
            "switches" => switches = switch_names(items, &at)?,
            "vars" => vars = var_list(items, &at)?,
            "unitVars" => unit_vars = unit_var_list(items, &at, &vars)?,
            _ => features = feature_list(items, &at)?,
        }
    }
    let names = Names {
        locations: &locations,
        vars: &vars,
        unit_vars: &unit_vars,
        features,
        filters: RefCell::new(Vec::new()),
    };
    let briefing = match root.get("briefing") {
        None => None,
        Some(b) => Some(briefing_block(b, "/briefing", &names, true)?),
    };
    let Some(list) = root.get("triggers") else {
        return fault("missing_field", "/triggers");
    };
    let Some(list) = list.as_array() else {
        return fault("bad_type", "/triggers");
    };
    if list.is_empty() || list.len() > 2048 {
        return fault("too_many", "/triggers");
    }
    let mut triggers = Vec::with_capacity(list.len());
    for (i, t) in list.iter().enumerate() {
        triggers.push(trigger(t, &format!("/triggers/{i}"), &names)?);
    }
    let filters = names.filters.into_inner();
    Ok(Document {
        cycle_ticks,
        rules_off,
        locations,
        vars,
        unit_vars,
        switch_names: switches,
        filters,
        features,
        briefing,
        triggers,
    })
}

/// A briefing's three parts (BRF-01), from the document's `briefing` object or an `act.briefing`
/// block. The title may be left out; the text has newlines and up to 2,000 bytes.
fn briefing_block(b: &Value, at: &str, names: &Names, top: bool) -> Result<Briefing, Fault> {
    const BACKGROUNDS: [(&str, u8); 4] = [
        ("human", 0),
        ("orc", 1),
        ("humanExpansion", 2),
        ("orcExpansion", 3),
    ];
    let p = |key: &str| format!("{at}/{key}");
    if top {
        if b.as_object().is_none() {
            return fault("bad_type", at);
        }
        keys(
            b,
            at,
            &["title", "text", "background", "objectives", "music"],
            &["text", "background"],
        )?;
    } else {
        args(b, at, &["text", "background"], &["title", "objectives", "music"])?;
    }
    Ok(Briefing {
        title: match b.get("title") {
            None => Vec::new(),
            Some(t) => template_limit(t, &p("title"), names, false, MAX_TEXT)?,
        },
        text: template_limit(have(b, "text"), &p("text"), names, true, MAX_BRIEFING_TEXT)?,
        background: choice(have(b, "background"), &p("background"), &BACKGROUNDS)?,
        objectives: match b.get("objectives") {
            None => Vec::new(),
            Some(v) => objective_list(v, &p("objectives"), names)?,
        },
        music: match b.get("music") {
            None => None,
            Some(v) => {
                // OPT-01, as `Names::feature` does it for a block.
                if names.features & FEATURE_MUSIC == 0 {
                    return fault("bad_value", &p("music"));
                }
                let song = text(v, &p("music"))?;
                match SONGS.iter().find(|&&id| id == song) {
                    Some(&id) => Some(id),
                    None => return fault("bad_value", &p("music")),
                }
            }
        },
    })
}

/// NXT-01: a file name of 1 to 64 bytes, no path separators, ending in `.pud`.
fn scenario_file(v: &Value, at: &str) -> Result<String, Fault> {
    let name = text(v, at)?;
    let bytes = name.as_bytes();
    let plain = bytes
        .iter()
        .all(|&b| (0x20..=0x7e).contains(&b) && !b"\\/:*?\"<>|".contains(&b));
    if bytes.len() < 5
        || bytes.len() > MAX_SCENARIO_FILE
        || !plain
        || !name[name.len() - 4..].eq_ignore_ascii_case(".pud")
        || name.starts_with('.')
    {
        return fault("bad_value", at);
    }
    Ok(name.to_owned())
}

/// What a block's names resolve against: the whole document's declarations (VAL-01).
struct Names<'a> {
    locations: &'a [Location],
    vars: &'a [Var],
    unit_vars: &'a [UnitVar],
    features: u16,
    /// The `where` lists read so far; they end up in [`Document::filters`].
    filters: RefCell<Vec<Vec<Where>>>,
}

impl Names<'_> {
    /// OPT-01: a block of an optional feature the document does not list is `bad_value`.
    fn feature(&self, bit: u16, at: &str) -> Result<(), Fault> {
        if self.features & bit == 0 {
            return fault("bad_value", &format!("{at}/type"));
        }
        Ok(())
    }
}

/// `requires` (OPT-01): each a known feature, once; one this engine does not run fails the load.
fn feature_list(items: &[Value], at: &str) -> Result<u16, Fault> {
    let mut features = 0u16;
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        let bit = choice(item, &at, &FEATURE_NAMES)?;
        if features & bit != 0 {
            return fault("bad_value", &at);
        }
        if FEATURES & bit == 0 {
            return fault("unsupported", &at);
        }
        features |= bit;
    }
    Ok(features)
}

fn printable(s: &str) -> bool {
    s.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// As [`printable`], with newlines.
fn printable_lines(s: &str) -> bool {
    s.bytes().all(|b| (0x20..=0x7e).contains(&b) || b == b'\n')
}

fn location_list(items: &[Value], at: &str) -> Result<Vec<Location>, Fault> {
    let mut out: Vec<Location> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        keys(
            item,
            &at,
            &["id", "name", "rect", "layers"],
            &["id", "name", "rect"],
        )?;
        let id = int(have(item, "id"), &format!("{at}/id"), 1, 255)? as u8;
        if out.iter().any(|l| l.id == id) {
            return fault("bad_value", &format!("{at}/id"));
        }
        let name = text(have(item, "name"), &format!("{at}/name"))?;
        if name.is_empty() || name.len() > 64 || !printable(name) {
            return fault("bad_value", &format!("{at}/name"));
        }
        let rect_at = format!("{at}/rect");
        let Some(rect) = have(item, "rect").as_array() else {
            return fault("bad_type", &rect_at);
        };
        if rect.len() != 4 {
            return fault("bad_value", &rect_at);
        }
        let mut r = [0u8; 4];
        for (k, v) in rect.iter().enumerate() {
            r[k] = int(v, &format!("{rect_at}/{k}"), 0, 128)? as u8;
        }
        if r[0] >= r[2] || r[1] >= r[3] {
            return fault("bad_value", &rect_at);
        }
        let layers = match item.get("layers") {
            None => LAND | SEA | AIR,
            Some(v) => {
                let layers_at = format!("{at}/layers");
                let Some(list) = v.as_array() else {
                    return fault("bad_type", &layers_at);
                };
                let mut bits = 0;
                for (k, layer) in list.iter().enumerate() {
                    bits |= choice(
                        layer,
                        &format!("{layers_at}/{k}"),
                        &[("land", LAND), ("sea", SEA), ("air", AIR)],
                    )?;
                }
                if bits == 0 {
                    return fault("bad_value", &layers_at);
                }
                bits
            }
        };
        out.push(Location {
            id,
            name: name.to_owned(),
            left: r[0],
            top: r[1],
            right: r[2],
            bottom: r[3],
            layers,
        });
    }
    Ok(out)
}

fn switch_names(items: &[Value], at: &str) -> Result<Vec<(u16, String)>, Fault> {
    let mut seen: Vec<(u16, String)> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        keys(item, &at, &["id", "name"], &["id", "name"])?;
        let id = int(have(item, "id"), &format!("{at}/id"), 1, 256)?;
        if seen.iter().any(|(s, _)| i64::from(*s) == i64::from(id as u16)) {
            return fault("bad_value", &format!("{at}/id"));
        }
        let name = text(have(item, "name"), &format!("{at}/name"))?;
        if name.is_empty() || name.len() > 64 || !printable(name) {
            return fault("bad_value", &format!("{at}/name"));
        }
        seen.push((id as u16, name.to_owned()));
    }
    Ok(seen)
}

/// DOC-03: `[A-Za-z_][A-Za-z0-9_]{0,31}`.
fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 32
        && !bytes[0].is_ascii_digit()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

/// `"global"` (the default) or `"player"`: true for the second.
fn per_player(item: &Value, at: &str) -> Result<bool, Fault> {
    match item.get("scope") {
        None => Ok(false),
        Some(v) => choice(
            v,
            &format!("{at}/scope"),
            &[("global", false), ("player", true)],
        ),
    }
}

fn var_list(items: &[Value], at: &str) -> Result<Vec<Var>, Fault> {
    if items.len() > MAX_VARS {
        return fault("too_many", at);
    }
    let mut out: Vec<Var> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        keys(
            item,
            &at,
            &["name", "scope", "signed", "initial"],
            &["name"],
        )?;
        let name = text(have(item, "name"), &format!("{at}/name"))?;
        if !valid_name(name) || out.iter().any(|v| v.name == name) {
            return fault("bad_value", &format!("{at}/name"));
        }
        let per_player = per_player(item, &at)?;
        let signed = match item.get("signed") {
            None => false,
            Some(v) => boolean(v, &format!("{at}/signed"))?,
        };
        let initial = match item.get("initial") {
            None => 0,
            Some(v) => {
                let (min, max) = value_range(signed);
                whole(v, &format!("{at}/initial"), min, max)? as u32
            }
        };
        out.push(Var {
            name: name.to_owned(),
            per_player,
            signed,
            initial,
        });
    }
    Ok(out)
}

fn unit_var_list(items: &[Value], at: &str, vars: &[Var]) -> Result<Vec<UnitVar>, Fault> {
    if items.len() > MAX_VARS {
        return fault("too_many", at);
    }
    let mut out: Vec<UnitVar> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        keys(item, &at, &["name", "scope", "placed"], &["name"])?;
        let name = text(have(item, "name"), &format!("{at}/name"))?;
        // Names are unique across both lists (DOC-03).
        if !valid_name(name)
            || out.iter().any(|v| v.name == name)
            || vars.iter().any(|v| v.name == name)
        {
            return fault("bad_value", &format!("{at}/name"));
        }
        let per_player = per_player(item, &at)?;
        let placed = match item.get("placed") {
            None => None,
            // A placed unit is one unit: a variable with a value for each player cannot start
            // with it.
            Some(_) if per_player => return fault("bad_value", &format!("{at}/placed")),
            Some(v) => Some(int(v, &format!("{at}/placed"), 0, u32::from(u16::MAX))? as u16),
        };
        out.push(UnitVar {
            name: name.to_owned(),
            per_player,
            placed,
        });
    }
    Ok(out)
}

/// The values a variable can hold, as the numbers a document writes.
fn value_range(signed: bool) -> (i64, i64) {
    if signed {
        (i64::from(i32::MIN), i64::from(i32::MAX))
    } else {
        (0, i64::from(u32::MAX))
    }
}

/// Checks that `v` is an object with only `allowed` keys and every `required` one.
fn keys(v: &Value, at: &str, allowed: &[&str], required: &[&str]) -> Result<(), Fault> {
    let Some(pairs) = v.as_object() else {
        return fault("bad_type", at);
    };
    if let Some((key, _)) = pairs.iter().find(|(k, _)| !allowed.contains(&k.as_str())) {
        return fault("unknown_field", &format!("{at}/{key}"));
    }
    if let Some(key) = required.iter().find(|k| v.get(k).is_none()) {
        return fault("missing_field", &format!("{at}/{key}"));
    }
    Ok(())
}

/// A key that `keys` or `args` has already found to be there.
fn have<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).expect("checked to be present")
}

fn text<'a>(v: &'a Value, at: &str) -> Result<&'a str, Fault> {
    match v.as_str() {
        Some(s) => Ok(s),
        None => fault("bad_type", at),
    }
}

/// A whole number written out, in `min..=max`.
fn whole(v: &Value, at: &str, min: i64, max: i64) -> Result<i64, Fault> {
    let Some(number) = v.as_number() else {
        return fault("bad_type", at);
    };
    if !number.is_integer() {
        return fault("bad_value", at);
    }
    match number.text.parse::<i64>() {
        Ok(n) if (min..=max).contains(&n) => Ok(n),
        _ => fault("bad_value", at),
    }
}

/// A whole number written out, in `min..=max`, where no variable may stand.
fn int(v: &Value, at: &str, min: u32, max: u32) -> Result<u32, Fault> {
    Ok(whole(v, at, i64::from(min), i64::from(max))? as u32)
}

fn boolean(v: &Value, at: &str) -> Result<bool, Fault> {
    match v.as_bool() {
        Some(b) => Ok(b),
        None => fault("bad_type", at),
    }
}

fn choice<T: Copy>(v: &Value, at: &str, table: &[(&str, T)]) -> Result<T, Fault> {
    let s = text(v, at)?;
    match table.iter().find(|(name, _)| *name == s) {
        Some((_, value)) => Ok(*value),
        None => fault("bad_value", at),
    }
}

fn player_number(s: &str) -> Option<u8> {
    let digit = s.strip_prefix('P')?;
    match digit.as_bytes() {
        [d @ b'1'..=b'8'] => Some(d - b'1'),
        _ => None,
    }
}

/// `neutral`: whether the block can be about the neutral player (it has units, but no stores
/// and no variables).
fn players(v: &Value, at: &str, neutral: bool) -> Result<Players, Fault> {
    let s = text(v, at)?;
    if let Some(p) = player_number(s) {
        return Ok(Players::P(p));
    }
    match s {
        "Current" => Ok(Players::Current),
        "All" => Ok(Players::All),
        "Humans" => Ok(Players::Humans),
        "Computers" => Ok(Players::Computers),
        "Allies" => Ok(Players::Allies),
        "Foes" => Ok(Players::Foes),
        "Neutral" if neutral => Ok(Players::Neutral),
        _ => fault("bad_value", at),
    }
}

/// One player, not a group.
fn who(v: &Value, at: &str, neutral: bool) -> Result<Who, Fault> {
    let s = text(v, at)?;
    if let Some(p) = player_number(s) {
        return Ok(Who::P(p));
    }
    match s {
        "Current" => Ok(Who::Current),
        "Neutral" if neutral => Ok(Who::Neutral),
        _ => fault("bad_value", at),
    }
}

/// A declared variable's place, from its name.
fn var_index(v: &Value, at: &str, names: &Names) -> Result<u16, Fault> {
    let name = text(v, at)?;
    match names.vars.iter().position(|var| var.name == name) {
        Some(i) => Ok(i as u16),
        None => fault("unknown_name", at),
    }
}

/// A variable to read, from the keys `var` and `player` of `holder` (VAR-03, PLY-02). A
/// per-player variable without `player` is the current player's.
fn var_ref(holder: &Value, at: &str, names: &Names) -> Result<VarRef, Fault> {
    let var = var_index(have(holder, "var"), &format!("{at}/var"), names)?;
    let player_at = format!("{at}/player");
    let player = match (
        names.vars[usize::from(var)].per_player,
        holder.get("player"),
    ) {
        (false, None) => None,
        (false, Some(_)) => return fault("unknown_field", &player_at),
        (true, None) => Some(Who::Current),
        (true, Some(p)) => Some(who(p, &player_at, false)?),
    };
    Ok(VarRef { var, player })
}

/// A variable to change: as [`var_ref`], but `player` may be a group.
fn var_target(holder: &Value, at: &str, names: &Names) -> Result<VarTarget, Fault> {
    let var = var_index(have(holder, "var"), &format!("{at}/var"), names)?;
    let player_at = format!("{at}/player");
    let players = match (
        names.vars[usize::from(var)].per_player,
        holder.get("player"),
    ) {
        (false, None) => None,
        (false, Some(_)) => return fault("unknown_field", &player_at),
        (true, None) => Some(Players::Current),
        (true, Some(p)) => Some(players(p, &player_at, false)?),
    };
    Ok(VarTarget { var, players })
}

/// A `UnitRef`: a unit variable's name, or `{"var": name, "player": Player}` (UV-02).
fn unit_ref(v: &Value, at: &str, names: &Names) -> Result<UnitRef, Fault> {
    let (name_value, name_at, player) = match v {
        Value::String(_) => (v, at.to_owned(), None),
        Value::Object(_) => {
            keys(v, at, &["var", "player"], &["var"])?;
            (have(v, "var"), format!("{at}/var"), v.get("player"))
        }
        _ => return fault("bad_type", at),
    };
    let name = text(name_value, &name_at)?;
    let Some(var) = names.unit_vars.iter().position(|u| u.name == name) else {
        return fault("unknown_name", &name_at);
    };
    let player_at = format!("{at}/player");
    let player = match (names.unit_vars[var].per_player, player) {
        (false, None) => None,
        (false, Some(_)) => return fault("unknown_field", &player_at),
        (true, None) => Some(Who::Current),
        (true, Some(p)) => Some(who(p, &player_at, false)?),
    };
    Ok(UnitRef {
        var: var as u16,
        player,
    })
}

/// An `Int`, `Count` or `Ticks`: a number in `min..=max`, or a variable (NUM-01), whose value is
/// brought into the range when the block runs.
fn num(v: &Value, at: &str, min: i64, max: i64, names: &Names) -> Result<Num, Fault> {
    if v.as_object().is_some() {
        keys(v, at, &["var", "player"], &["var"])?;
        return Ok(Num::Var(var_ref(v, at, names)?));
    }
    Ok(Num::N(whole(v, at, min, max)?))
}

const CMP: [(&str, Cmp); 3] = [
    ("atLeast", Cmp::AtLeast),
    ("atMost", Cmp::AtMost),
    ("exactly", Cmp::Exactly),
];
const RESOURCE: [(&str, Resource); 4] = [
    ("gold", Resource::Gold),
    ("lumber", Resource::Lumber),
    ("oil", Resource::Oil),
    ("all", Resource::All),
];
/// `set`, `add`, `subtract`: what a game value takes. A variable takes the other three too.
const MOD: [(&str, Mod); 6] = [
    ("set", Mod::Set),
    ("add", Mod::Add),
    ("subtract", Mod::Subtract),
    ("multiply", Mod::Multiply),
    ("divide", Mod::Divide),
    ("mod", Mod::Mod),
];
const TICKS_MAX: i64 = (1 << 31) - 1;
const INT_MAX: i64 = u32::MAX as i64;
/// An `Int` that may be compared to or put in a signed variable.
const INT_MIN: i64 = i32::MIN as i64;

fn trigger(v: &Value, at: &str, names: &Names) -> Result<Trigger, Fault> {
    keys(
        v,
        at,
        &["name", "comment", "players", "conditions", "actions"],
        &["players", "conditions", "actions"],
    )?;
    for (key, max) in [("name", 64), ("comment", 1024)] {
        if let Some(t) = v.get(key) {
            if text(t, &format!("{at}/{key}"))?.len() > max {
                return fault("bad_value", &format!("{at}/{key}"));
            }
        }
    }
    let owners_at = format!("{at}/players");
    let Some(list) = have(v, "players").as_array() else {
        return fault("bad_type", &owners_at);
    };
    if list.is_empty() || list.len() > 9 {
        return fault("too_many", &owners_at);
    }
    let mut owners = 0u8;
    let mut seen: Vec<&str> = Vec::new();
    for (i, item) in list.iter().enumerate() {
        let item_at = format!("{owners_at}/{i}");
        let s = text(item, &item_at)?;
        if seen.contains(&s) {
            return fault("bad_value", &item_at);
        }
        seen.push(s);
        match (s, player_number(s)) {
            (_, Some(p)) => owners |= 1 << p,
            ("All", _) => owners = 0xff,
            _ => return fault("bad_value", &item_at),
        }
    }
    let conditions = blocks(v, at, "conditions", 16, names, condition)?;
    let actions = blocks(v, at, "actions", 64, names, action)?;
    let name = match v.get("name") {
        Some(n) => text(n, &format!("{at}/name"))?.to_owned(),
        None => String::new(),
    };
    Ok(Trigger {
        name,
        owners,
        conditions,
        actions,
    })
}

fn blocks<T>(
    v: &Value,
    at: &str,
    key: &str,
    max: usize,
    names: &Names,
    read: fn(&Value, &str, &str, &Names) -> Result<T, Fault>,
) -> Result<Vec<T>, Fault> {
    let list_at = format!("{at}/{key}");
    let Some(list) = have(v, key).as_array() else {
        return fault("bad_type", &list_at);
    };
    if list.len() > max {
        return fault("too_many", &list_at);
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, block) in list.iter().enumerate() {
        let block_at = format!("{list_at}/{i}");
        if block.as_object().is_none() {
            return fault("bad_type", &block_at);
        }
        let Some(kind) = block.get("type") else {
            return fault("missing_field", &format!("{block_at}/type"));
        };
        let kind = text(kind, &format!("{block_at}/type"))?;
        out.push(read(block, &block_at, kind, names)?);
    }
    Ok(out)
}

/// A block's keys: `type`, the `required` arguments and any of the `optional` ones.
fn args(block: &Value, at: &str, required: &[&str], optional: &[&str]) -> Result<(), Fault> {
    let mut allowed = vec!["type"];
    allowed.extend_from_slice(required);
    allowed.extend_from_slice(optional);
    keys(block, at, &allowed, required)
}

/// A `Location`: 0 (anywhere) or a declared id.
fn location(v: &Value, at: &str, names: &Names) -> Result<u8, Fault> {
    let id = int(v, at, 0, 255)? as u8;
    if id != 0 && !names.locations.iter().any(|l| l.id == id) {
        return fault("unknown_name", at);
    }
    Ok(id)
}

/// An optional `Location` argument: anywhere when it is left out.
fn location_or_anywhere(block: &Value, at: &str, names: &Names) -> Result<u8, Fault> {
    match block.get("location") {
        None => Ok(0),
        Some(l) => location(l, &format!("{at}/location"), names),
    }
}

/// An optional bool argument that is false when left out.
fn flag(block: &Value, at: &str, key: &str) -> Result<bool, Fault> {
    match block.get(key) {
        None => Ok(false),
        Some(v) => boolean(v, &format!("{at}/{key}")),
    }
}

fn unit_type(v: &Value, at: &str) -> Result<u8, Fault> {
    Ok(int(v, at, 0, u32::from(UNIT_TYPE_MAX))? as u8)
}

fn unit_filter(v: &Value, at: &str) -> Result<UnitFilter, Fault> {
    if v.as_str().is_some() {
        return choice(
            v,
            at,
            &[
                ("any", UnitFilter::Any),
                ("men", UnitFilter::Men),
                ("buildings", UnitFilter::Buildings),
                ("workers", UnitFilter::Workers),
            ],
        );
    }
    Ok(UnitFilter::Type(unit_type(v, at)?))
}

/// One `where` filter (UNI-04): an object whose first key says which it is.
fn filter(v: &Value, at: &str, names: &Names) -> Result<Where, Fault> {
    let Some(pairs) = v.as_object() else {
        return fault("bad_type", at);
    };
    let p = |key: &str| format!("{at}/{key}");
    if let Some(cmp) = v.get("hp") {
        keys(v, at, &["hp", "n", "percent"], &["n"])?;
        return Ok(Where::Hp {
            cmp: choice(cmp, &p("hp"), &CMP)?,
            n: num(have(v, "n"), &p("n"), 0, INT_MAX, names)?,
            percent: flag(v, at, "percent")?,
        });
    }
    if let Some(cmp) = v.get("mana") {
        keys(v, at, &["mana", "n"], &["n"])?;
        return Ok(Where::Mana {
            cmp: choice(cmp, &p("mana"), &CMP)?,
            n: num(have(v, "n"), &p("n"), 0, INT_MAX, names)?,
        });
    }
    if let Some(finished) = v.get("finished") {
        keys(v, at, &["finished"], &[])?;
        return Ok(Where::Finished(boolean(finished, &p("finished"))?));
    }
    if let Some(cargo) = v.get("carrying") {
        keys(v, at, &["carrying"], &[])?;
        const CARGO: [(&str, Cargo); 4] = [
            ("gold", Cargo::Gold),
            ("lumber", Cargo::Lumber),
            ("any", Cargo::Any),
            ("none", Cargo::None),
        ];
        return Ok(Where::Carrying(choice(cargo, &p("carrying"), &CARGO)?));
    }
    if let Some(kind) = v.get("type") {
        keys(v, at, &["type"], &[])?;
        return Ok(Where::Type(unit_filter(kind, &p("type"))?));
    }
    match pairs.first() {
        Some((key, _)) => fault("unknown_field", &p(key)),
        None => fault("missing_field", at),
    }
}

/// A selection's `where` list, kept in `names`: 0 for none, else its place plus one.
fn filters(v: &Value, at: &str, names: &Names) -> Result<u16, Fault> {
    let Some(list) = v.get("where") else {
        return Ok(0);
    };
    let at = format!("{at}/where");
    let Some(items) = list.as_array() else {
        return fault("bad_type", &at);
    };
    if items.len() > 8 {
        return fault("too_many", &at);
    }
    if items.is_empty() {
        return Ok(0);
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        out.push(filter(item, &format!("{at}/{i}"), names)?);
    }
    let mut kept = names.filters.borrow_mut();
    if kept.len() >= usize::from(u16::MAX) - 1 {
        return fault("too_many", &at);
    }
    kept.push(out);
    Ok(kept.len() as u16)
}

/// A unit selection (UNI-01).
fn units(v: &Value, at: &str, names: &Names) -> Result<Units, Fault> {
    if v.as_object().is_none() {
        return fault("bad_type", at);
    }
    if v.get("var").is_some() {
        return Ok(Units::Var(unit_ref(v, at, names)?));
    }
    keys(
        v,
        at,
        &["count", "unit", "player", "location", "where"],
        &["unit", "player"],
    )?;
    Ok(Units::Pick {
        count: match v.get("count") {
            None => Num::N(0),
            Some(n) => num(n, &format!("{at}/count"), 0, 255, names)?,
        },
        unit: unit_filter(have(v, "unit"), &format!("{at}/unit"))?,
        player: players(have(v, "player"), &format!("{at}/player"), true)?,
        location: location_or_anywhere(v, at, names)?,
        filters: filters(v, at, names)?,
    })
}

const MEM: [(&str, Mem); 16] = [
    ("gold", Mem::Gold),
    ("lumber", Mem::Lumber),
    ("oil", Mem::Oil),
    ("goldMined", Mem::GoldMined),
    ("lumberMined", Mem::LumberMined),
    ("oilMined", Mem::OilMined),
    ("unitsAlive", Mem::UnitsAlive),
    ("buildingsStanding", Mem::BuildingsStanding),
    ("unitsLost", Mem::UnitsLost),
    ("buildingsLost", Mem::BuildingsLost),
    ("kills", Mem::Kills),
    ("razings", Mem::Razings),
    ("rescued", Mem::Rescued),
    ("delivered", Mem::Delivered),
    ("race", Mem::Race),
    ("controller", Mem::Controller),
];

/// The player of a memory value that is read: the current one when left out (PLY-02).
fn mem_player(holder: &Value, at: &str) -> Result<Who, Fault> {
    match holder.get("player") {
        None => Ok(Who::Current),
        Some(p) => who(p, &format!("{at}/player"), false),
    }
}

/// How a spell is aimed in the spec's table (§9.3).
#[derive(Clone, Copy)]
enum AimKind {
    Unit,
    Location,
    None,
}

/// The spells by name: the game's order id, the bit of the known-spells word, and the target.
/// The game's bits skip one (12) after Bloodlust. `fireball` is not in the spec's table.
const SPELLS: [(&str, u8, u8, AimKind); 18] = [
    ("holyVision", 38, 0, AimKind::Location),
    ("healing", 39, 1, AimKind::Unit),
    ("exorcism", 41, 3, AimKind::Unit),
    ("flameShield", 42, 4, AimKind::Unit),
    ("fireball", 43, 5, AimKind::Location),
    ("slow", 44, 6, AimKind::Unit),
    ("invisibility", 45, 7, AimKind::Unit),
    ("polymorph", 46, 8, AimKind::Unit),
    ("blizzard", 47, 9, AimKind::Location),
    ("eyeOfKilrogg", 48, 10, AimKind::None),
    ("bloodlust", 49, 11, AimKind::Unit),
    ("raiseDead", 50, 13, AimKind::None),
    ("deathCoil", 51, 14, AimKind::Unit),
    ("whirlwind", 52, 15, AimKind::Location),
    ("haste", 53, 16, AimKind::Unit),
    ("unholyArmor", 54, 17, AimKind::Unit),
    ("runes", 55, 18, AimKind::Location),
    ("deathAndDecay", 56, 19, AimKind::Location),
];

/// The bit of the game's allowed-units word for a unit type. The two races share a bit (a footman
/// and a grunt are both bit 0). A type the game keeps no bit for (a hero, a critter, a guard
/// tower) has none. Bit 31 is the wall, which the game offers only in a networked match.
fn allow_unit_bit(unit: u8) -> Option<u8> {
    /// The human type of each bit's pair; the orc type is the next number.
    const PAIRS: [u8; 30] = [
        0x00, 0x02, 0x04, 0x06, 0x08, 0x0a, 0x1a, 0x1e, 0x1c, 0x20, 0x26, 0x28, 0x2a, 0x0e, 0x46,
        0x3a, 0x3c, 0x4c, 0x42, 0x50, 0x4e, 0x54, 0x44, 0x3e, 0x40, 0x4a, 0x58, 0x5a, 0x52, 0x48,
    ];
    /// The bits of `PAIRS`, in the same order: the game skips bit 13.
    const BITS: [u8; 30] = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
        26, 27, 28, 29, 30,
    ];
    /// The human and the orc wall.
    const WALLS: [u8; 2] = [103, 104];
    if WALLS.contains(&unit) {
        return Some(31);
    }
    PAIRS.iter().position(|&human| human == unit & !1).map(|at| BITS[at])
}

/// The bit of the game's allowed-upgrades word for each research (upgrade ids 0 to 33), as the
/// game's own upgrade table gives it. The two races share a bit. Arrow 2 (id 5) has Arrow 1's bit
/// in that table. Ids 34 to 51 are the spells, which `what: "spell"` names.
const UPGRADE_BITS: [u8; 34] = [
    2, 3, 2, 3, 0, 0, 0, 1, 4, 5, 4, 5, 6, 7, 6, 7, 8, 9, 8, 9, 12, 13, 12, 13, 16, 17, 18, 19, 16,
    17, 18, 19, 20, 20,
];

/// `act.allow`'s `id` as the bit of the game's table: a unit type, an upgrade id or a spell name.
/// One the game keeps no bit for is refused.
fn allow_bit(what: Allow, v: &Value, at: &str) -> Result<u8, Fault> {
    match what {
        Allow::Unit => match allow_unit_bit(unit_type(v, at)?) {
            Some(bit) => Ok(bit),
            None => fault("bad_value", at),
        },
        Allow::Upgrade => match UPGRADE_BITS.get(int(v, at, 0, 51)? as usize) {
            Some(&bit) => Ok(bit),
            None => fault("bad_value", at),
        },
        Allow::Spell => {
            let name = text(v, at)?;
            match SPELLS.iter().find(|(spell, ..)| *spell == name) {
                Some(&(_, _, bit, _)) => Ok(bit),
                None => fault("bad_value", at),
            }
        }
    }
}

/// A `Text` with its placeholders resolved (TXT-01): `{name}`, `{name:P1}`, `{{` and `}}`.
fn template(v: &Value, at: &str, names: &Names) -> Result<Vec<TextPart>, Fault> {
    template_limit(v, at, names, false, MAX_TEXT)
}

/// A `Text` with newlines allowed or not, and at most `max` bytes of literal text.
fn template_limit(
    v: &Value,
    at: &str,
    names: &Names,
    newlines: bool,
    max: usize,
) -> Result<Vec<TextPart>, Fault> {
    let source = text(v, at)?;
    if !(if newlines {
        printable_lines(source)
    } else {
        printable(source)
    }) {
        return fault("bad_value", at);
    }
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut literal_bytes = 0;
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("{{").or_else(|| rest.strip_prefix("}}")) {
            lit.push(c);
            literal_bytes += 1;
            rest = after;
        } else if c == '{' {
            let Some(end) = rest.find('}') else {
                return fault("bad_value", at);
            };
            let inner = &rest[1..end];
            let (name, player) = match inner.split_once(':') {
                Some((name, player)) => (name, Some(player)),
                None => (inner, None),
            };
            let Some(var) = names.vars.iter().position(|v| v.name == name) else {
                return fault(
                    if valid_name(name) {
                        "unknown_name"
                    } else {
                        "bad_value"
                    },
                    at,
                );
            };
            let player = match (names.vars[var].per_player, player) {
                (false, None) => None,
                (true, None) => Some(Who::Current),
                (true, Some(p)) => match player_number(p) {
                    Some(p) => Some(Who::P(p)),
                    None => return fault("bad_value", at),
                },
                (false, Some(_)) => return fault("bad_value", at),
            };
            if !lit.is_empty() {
                parts.push(TextPart::Lit(core::mem::take(&mut lit)));
            }
            parts.push(TextPart::Var(VarRef {
                var: var as u16,
                player,
            }));
            rest = &rest[end + 1..];
        } else if c == '}' {
            return fault("bad_value", at);
        } else {
            lit.push(c);
            literal_bytes += 1;
            rest = &rest[1..];
        }
    }
    if literal_bytes > max {
        return fault("bad_value", at);
    }
    if !lit.is_empty() {
        parts.push(TextPart::Lit(lit));
    }
    Ok(parts)
}

fn condition(b: &Value, at: &str, kind: &str, names: &Names) -> Result<Condition, Fault> {
    let p = |key: &str| format!("{at}/{key}");
    let unit = |key: &str| unit_ref(have(b, key), &p(key), names);
    Ok(match kind {
        "cond.always" => {
            args(b, at, &[], &[])?;
            Condition::Always
        }
        "cond.never" => {
            args(b, at, &[], &[])?;
            Condition::Never
        }
        "cond.elapsed" => {
            args(b, at, &["cmp", "n"], &[])?;
            Condition::Elapsed {
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, TICKS_MAX, names)?,
            }
        }
        "cond.switch" => {
            args(b, at, &["switch", "set"], &[])?;
            Condition::Switch {
                switch: int(have(b, "switch"), &p("switch"), 1, 256)? as u16,
                set: boolean(have(b, "set"), &p("set"))?,
            }
        }
        "cond.var" => {
            args(b, at, &["var", "cmp", "n"], &["player"])?;
            let var = var_ref(b, at, names)?;
            let (min, max) = value_range(names.vars[usize::from(var.var)].signed);
            Condition::Var {
                var,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), min, max, names)?,
            }
        }
        "cond.accumulate" => {
            args(b, at, &["player", "cmp", "n", "resource"], &[])?;
            Condition::Accumulate {
                player: players(have(b, "player"), &p("player"), false)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                resource: choice(have(b, "resource"), &p("resource"), &RESOURCE)?,
            }
        }
        "cond.command" => {
            args(b, at, &["player", "cmp", "n", "unit"], &["location"])?;
            Condition::Command {
                player: players(have(b, "player"), &p("player"), true)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                unit: unit_filter(have(b, "unit"), &p("unit"))?,
                location: location_or_anywhere(b, at, names)?,
            }
        }
        "cond.unit.alive" => {
            args(b, at, &["unit", "alive"], &[])?;
            Condition::UnitAlive {
                unit: unit("unit")?,
                alive: boolean(have(b, "alive"), &p("alive"))?,
            }
        }
        "cond.unit.in" => {
            args(b, at, &["unit", "location"], &[])?;
            Condition::UnitIn {
                unit: unit("unit")?,
                location: location(have(b, "location"), &p("location"), names)?,
            }
        }
        "cond.unit.type" => {
            args(b, at, &["unit", "is"], &[])?;
            Condition::UnitType {
                unit: unit("unit")?,
                is: unit_filter(have(b, "is"), &p("is"))?,
            }
        }
        "cond.unit.owner" => {
            args(b, at, &["unit", "player"], &[])?;
            Condition::UnitOwner {
                unit: unit("unit")?,
                player: players(have(b, "player"), &p("player"), true)?,
            }
        }
        "cond.unit.hp" => {
            args(b, at, &["unit", "cmp", "n"], &["percent"])?;
            Condition::UnitHp {
                unit: unit("unit")?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                percent: flag(b, at, "percent")?,
            }
        }
        "cond.unit.mana" => {
            args(b, at, &["unit", "cmp", "n"], &[])?;
            Condition::UnitMana {
                unit: unit("unit")?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "cond.unit.same" => {
            args(b, at, &["unit", "other"], &[])?;
            Condition::UnitSame {
                unit: unit("unit")?,
                other: unit("other")?,
            }
        }
        "cond.timer" => {
            names.feature(FEATURE_TIMER, at)?;
            args(b, at, &["cmp", "n"], &[])?;
            Condition::Timer {
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, TICKS_MAX, names)?,
            }
        }
        "cond.commandMost" => {
            names.feature(FEATURE_COMMAND_MOST, at)?;
            args(b, at, &["unit"], &["location"])?;
            Condition::CommandMost {
                unit: unit_filter(have(b, "unit"), &p("unit"))?,
                location: location_or_anywhere(b, at, names)?,
            }
        }
        "cond.commandLeast" => {
            names.feature(FEATURE_COMMAND_MOST, at)?;
            args(b, at, &["unit"], &["location"])?;
            Condition::CommandLeast {
                unit: unit_filter(have(b, "unit"), &p("unit"))?,
                location: location_or_anywhere(b, at, names)?,
            }
        }
        "cond.score" => {
            names.feature(FEATURE_SCORE, at)?;
            args(b, at, &["player", "cmp", "n"], &[])?;
            Condition::Score {
                player: who(have(b, "player"), &p("player"), false)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "cond.rank" => {
            names.feature(FEATURE_SCORE, at)?;
            args(b, at, &["of", "rank"], &[])?;
            const OF: [(&str, RankOf); 7] = [
                ("kills", RankOf::Kills),
                ("razings", RankOf::Razings),
                ("both", RankOf::Both),
                ("custom", RankOf::Custom),
                ("gold", RankOf::Gold),
                ("lumber", RankOf::Lumber),
                ("oil", RankOf::Oil),
            ];
            const RANK: [(&str, bool); 2] = [("most", true), ("least", false)];
            Condition::Rank {
                of: choice(have(b, "of"), &p("of"), &OF)?,
                most: choice(have(b, "rank"), &p("rank"), &RANK)?,
            }
        }
        "cond.kills" => {
            args(b, at, &["player", "cmp", "n", "of"], &[])?;
            const OF: [(&str, KillsOf); 3] = [
                ("units", KillsOf::Units),
                ("buildings", KillsOf::Buildings),
                ("both", KillsOf::Both),
            ];
            Condition::Kills {
                player: players(have(b, "player"), &p("player"), false)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                of: choice(have(b, "of"), &p("of"), &OF)?,
            }
        }
        "cond.opponents" => {
            args(b, at, &["player", "cmp", "n"], &[])?;
            Condition::Opponents {
                player: who(have(b, "player"), &p("player"), false)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "cond.mem" => {
            args(b, at, &["value", "cmp", "n"], &["player"])?;
            Condition::Mem {
                value: choice(have(b, "value"), &p("value"), &MEM)?,
                player: mem_player(b, at)?,
                cmp: choice(have(b, "cmp"), &p("cmp"), &CMP)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "cond.allied" => {
            args(b, at, &["player", "with"], &["mutual"])?;
            Condition::Allied {
                player: who(have(b, "player"), &p("player"), false)?,
                with: players(have(b, "with"), &p("with"), false)?,
                mutual: flag(b, at, "mutual")?,
            }
        }
        _ => return fault("unknown_block", &p("type")),
    })
}

/// An optional bool argument that is true when left out.
fn flag_on(block: &Value, at: &str, key: &str) -> Result<bool, Fault> {
    match block.get(key) {
        None => Ok(true),
        Some(v) => boolean(v, &format!("{at}/{key}")),
    }
}

/// A `mod` for a game value: `multiply`, `divide` and `mod` are for variables only (VAR-02).
fn game_mod(b: &Value, at: &str) -> Result<Mod, Fault> {
    choice(have(b, "mod"), &format!("{at}/mod"), &MOD[..3])
}

fn from(v: &Value, at: &str, target: &Var, names: &Names) -> Result<From, Fault> {
    let Some(pairs) = v.as_object() else {
        return fault("bad_type", at);
    };
    let p = |key: &str| format!("{at}/{key}");
    if v.get("var").is_some() {
        keys(v, at, &["var", "player"], &["var"])?;
        return Ok(From::Var(var_ref(v, at, names)?));
    }
    if let Some(range) = v.get("random") {
        keys(v, at, &["random"], &[])?;
        let Some(ends) = range.as_array() else {
            return fault("bad_type", &p("random"));
        };
        if ends.len() != 2 {
            return fault("bad_value", &p("random"));
        }
        let (min, max) = value_range(target.signed);
        let lo = whole(&ends[0], &format!("{at}/random/0"), min, max)?;
        let hi = whole(&ends[1], &format!("{at}/random/1"), min, max)?;
        if lo > hi {
            return fault("bad_value", &p("random"));
        }
        return Ok(From::Random(lo, hi));
    }
    if let Some(selection) = v.get("count") {
        keys(v, at, &["count"], &[])?;
        return Ok(From::Count(units(selection, &p("count"), names)?));
    }
    if let Some(unit) = v.get("unit") {
        keys(v, at, &["unit", "field"], &["field"])?;
        const FIELD: [(&str, Field); 6] = [
            ("hp", Field::Hp),
            ("mana", Field::Mana),
            ("x", Field::X),
            ("y", Field::Y),
            ("type", Field::Type),
            ("owner", Field::Owner),
        ];
        return Ok(From::Unit(
            unit_ref(unit, &p("unit"), names)?,
            choice(have(v, "field"), &p("field"), &FIELD)?,
        ));
    }
    if let Some(value) = v.get("mem") {
        keys(v, at, &["mem", "player"], &[])?;
        return Ok(From::Mem(
            choice(value, &p("mem"), &MEM)?,
            mem_player(v, at)?,
        ));
    }
    match pairs.first() {
        Some((key, _)) => fault("unknown_field", &p(key)),
        None => fault("missing_field", at),
    }
}

fn order(b: &Value, at: &str, names: &Names) -> Result<Order, Fault> {
    #[derive(Clone, Copy)]
    enum Kind {
        Stop,
        Stand,
        Move,
        Patrol,
        Attack,
        Follow,
        Board,
        Unload,
    }
    let p = |key: &str| format!("{at}/{key}");
    let kind = choice(
        have(b, "order"),
        &p("order"),
        &[
            ("stop", Kind::Stop),
            ("stand", Kind::Stand),
            ("move", Kind::Move),
            ("patrol", Kind::Patrol),
            ("attack", Kind::Attack),
            ("follow", Kind::Follow),
            ("board", Kind::Board),
            ("unload", Kind::Unload),
        ],
    )?;
    let place = |required| -> Result<u8, Fault> {
        args(b, at, required, &[])?;
        location(have(b, "location"), &p("location"), names)
    };
    let target = |required| -> Result<UnitRef, Fault> {
        args(b, at, required, &[])?;
        unit_ref(have(b, "target"), &p("target"), names)
    };
    Ok(match kind {
        Kind::Stop | Kind::Stand | Kind::Unload => {
            args(b, at, &["units", "order"], &[])?;
            match kind {
                Kind::Stop => Order::Stop,
                Kind::Stand => Order::Stand,
                _ => Order::Unload,
            }
        }
        Kind::Move => Order::Move(place(&["units", "order", "location"])?),
        Kind::Patrol => Order::Patrol(place(&["units", "order", "location"])?),
        Kind::Follow => Order::Follow(target(&["units", "order", "target"])?),
        Kind::Board => Order::Board(target(&["units", "order", "target"])?),
        // Exactly one of a location (attack-move) and a target.
        Kind::Attack => match (b.get("location").is_some(), b.get("target").is_some()) {
            (true, true) => return fault("bad_value", &p("target")),
            (true, false) => Order::AttackAt(place(&["units", "order", "location"])?),
            (false, true) => Order::AttackUnit(target(&["units", "order", "target"])?),
            (false, false) => return fault("missing_field", &p("location")),
        },
    })
}

fn action(b: &Value, at: &str, kind: &str, names: &Names) -> Result<Action, Fault> {
    let p = |key: &str| format!("{at}/{key}");
    let unit = |key: &str| unit_ref(have(b, key), &p(key), names);
    let selection = |key: &str| units(have(b, key), &p(key), names);
    Ok(match kind {
        "act.victory" => {
            args(b, at, &[], &[])?;
            Action::Victory
        }
        "act.defeat" => {
            args(b, at, &[], &[])?;
            Action::Defeat
        }
        "act.preserve" => {
            args(b, at, &[], &[])?;
            Action::Preserve
        }
        "act.wait" => {
            args(b, at, &["n"], &[])?;
            Action::Wait(num(have(b, "n"), &p("n"), 0, TICKS_MAX, names)?)
        }
        "act.comment" => {
            args(b, at, &["text"], &[])?;
            text(have(b, "text"), &p("text"))?;
            Action::Comment
        }
        "act.text" => {
            args(b, at, &["text"], &["colour", "seconds"])?;
            Action::Text {
                text: template(have(b, "text"), &p("text"), names)?,
                yellow: match b.get("colour") {
                    None => false,
                    Some(c) => choice(c, &p("colour"), &[("default", false), ("yellow", true)])?,
                },
                seconds: match b.get("seconds") {
                    None => 8,
                    Some(n) => int(n, &p("seconds"), 1, 60)? as u8,
                },
            }
        }
        "act.briefing" => Action::Briefing(briefing_block(b, at, names, false)?),
        "act.nextScenario" => {
            args(b, at, &["map"], &[])?;
            Action::NextScenario(scenario_file(have(b, "map"), &p("map"))?)
        }
        "act.switch" => {
            args(b, at, &["switch", "do"], &[])?;
            const DO: [(&str, SwitchDo); 4] = [
                ("set", SwitchDo::Set),
                ("clear", SwitchDo::Clear),
                ("toggle", SwitchDo::Toggle),
                ("random", SwitchDo::Random),
            ];
            Action::Switch {
                switch: int(have(b, "switch"), &p("switch"), 1, 256)? as u16,
                what: choice(have(b, "do"), &p("do"), &DO)?,
            }
        }
        "act.var" => {
            args(b, at, &["var", "mod", "n"], &["player"])?;
            let var = var_target(b, at, names)?;
            let (min, max) = value_range(names.vars[usize::from(var.var)].signed);
            Action::Var {
                var,
                modify: choice(have(b, "mod"), &p("mod"), &MOD)?,
                n: num(have(b, "n"), &p("n"), min, max, names)?,
            }
        }
        "act.var.copy" => {
            args(b, at, &["var", "from"], &["player"])?;
            let var = var_target(b, at, names)?;
            Action::VarCopy {
                var,
                from: from(
                    have(b, "from"),
                    &p("from"),
                    &names.vars[usize::from(var.var)],
                    names,
                )?,
            }
        }
        "act.location" => {
            args(b, at, &["location", "to"], &[])?;
            let id = location(have(b, "location"), &p("location"), names)?;
            // Anywhere is fixed (LOC-01).
            if id == 0 {
                return fault("bad_value", &p("location"));
            }
            Action::Location {
                location: id,
                to: selection("to")?,
            }
        }
        "act.create" => {
            args(b, at, &["count", "unit", "location", "player"], &["keep"])?;
            Action::Create {
                count: num(have(b, "count"), &p("count"), 1, 255, names)?,
                unit: unit_type(have(b, "unit"), &p("unit"))?,
                location: location(have(b, "location"), &p("location"), names)?,
                player: who(have(b, "player"), &p("player"), false)?,
                keep: match b.get("keep") {
                    None => None,
                    Some(k) => Some(unit_ref(k, &p("keep"), names)?),
                },
            }
        }
        "act.kill" => {
            args(b, at, &["units"], &[])?;
            Action::Kill(selection("units")?)
        }
        "act.remove" => {
            args(b, at, &["units"], &[])?;
            Action::Remove(selection("units")?)
        }
        "act.move" => {
            args(b, at, &["units", "location"], &[])?;
            Action::Move {
                units: selection("units")?,
                location: location(have(b, "location"), &p("location"), names)?,
            }
        }
        "act.give" => {
            args(b, at, &["units", "to"], &[])?;
            Action::Give {
                units: selection("units")?,
                to: who(have(b, "to"), &p("to"), true)?,
            }
        }
        "act.order" => {
            args(b, at, &["units", "order"], &["location", "target"])?;
            Action::Order {
                units: selection("units")?,
                order: order(b, at, names)?,
            }
        }
        "act.hp" => {
            args(b, at, &["units", "mod", "n"], &["percent"])?;
            Action::Hp {
                units: selection("units")?,
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                percent: flag(b, at, "percent")?,
            }
        }
        "act.mana" => {
            args(b, at, &["units", "mod", "n"], &[])?;
            Action::Mana {
                units: selection("units")?,
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "act.resources" => {
            args(b, at, &["player", "mod", "n", "resource"], &[])?;
            Action::Resources {
                player: players(have(b, "player"), &p("player"), false)?,
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
                resource: choice(have(b, "resource"), &p("resource"), &RESOURCE)?,
            }
        }
        "act.uvar.set" => {
            args(b, at, &["var", "pick", "units"], &[])?;
            const PICK: [(&str, Pick); 5] = [
                ("first", Pick::First),
                ("random", Pick::Random),
                ("nearest", Pick::Nearest),
                ("mostHp", Pick::MostHp),
                ("leastHp", Pick::LeastHp),
            ];
            Action::UvarSet {
                var: unit("var")?,
                pick: choice(have(b, "pick"), &p("pick"), &PICK)?,
                units: selection("units")?,
            }
        }
        "act.uvar.copy" => {
            args(b, at, &["var", "from"], &[])?;
            Action::UvarCopy {
                var: unit("var")?,
                from: unit("from")?,
            }
        }
        "act.uvar.clear" => {
            args(b, at, &["var"], &[])?;
            Action::UvarClear { var: unit("var")? }
        }
        "act.timer" => {
            names.feature(FEATURE_TIMER, at)?;
            args(b, at, &["mod", "n"], &[])?;
            Action::Timer {
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, TICKS_MAX, names)?,
            }
        }
        "act.timer.pause" | "act.timer.resume" => {
            names.feature(FEATURE_TIMER, at)?;
            args(b, at, &[], &[])?;
            Action::TimerPause(kind == "act.timer.pause")
        }
        "act.cast" => {
            args(b, at, &["caster", "spell"], &["target", "location", "free"])?;
            let name = text(have(b, "spell"), &p("spell"))?;
            let Some(&(_, order, bit, aim)) = SPELLS.iter().find(|(n, ..)| *n == name) else {
                return fault("bad_value", &p("spell"));
            };
            // A missing target, or one of the wrong kind, is `bad_value` (§9.3).
            let aim = match (aim, b.get("target"), b.get("location")) {
                (AimKind::Unit, Some(t), None) => Aim::Unit(unit_ref(t, &p("target"), names)?),
                (AimKind::Location, None, Some(l)) => {
                    Aim::Location(location(l, &p("location"), names)?)
                }
                (AimKind::None, None, None) => Aim::Caster,
                (AimKind::Unit, ..) => return fault("bad_value", &p("target")),
                (AimKind::Location, ..) => return fault("bad_value", &p("location")),
                (AimKind::None, Some(_), _) => return fault("bad_value", &p("target")),
                (AimKind::None, None, Some(_)) => return fault("bad_value", &p("location")),
            };
            Action::Cast {
                caster: unit("caster")?,
                spell: Spell { order, bit },
                aim,
                free: flag(b, at, "free")?,
            }
        }
        "act.invincible" => {
            names.feature(FEATURE_INVINCIBLE, at)?;
            args(b, at, &["units", "do"], &[])?;
            const DO: [(&str, Toggle); 3] = [
                ("on", Toggle::On),
                ("off", Toggle::Off),
                ("toggle", Toggle::Toggle),
            ];
            Action::Invincible {
                units: selection("units")?,
                what: choice(have(b, "do"), &p("do"), &DO)?,
            }
        }
        "act.mine" => {
            args(b, at, &["units", "mod", "n"], &[])?;
            Action::Mine {
                units: selection("units")?,
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "act.mem" => {
            args(b, at, &["value", "mod", "n"], &["player"])?;
            let value = choice(have(b, "value"), &p("value"), &MEM)?;
            if !value.writable() {
                return fault("bad_value", &p("value"));
            }
            Action::Mem {
                value,
                player: match b.get("player") {
                    None => Players::Current,
                    Some(who) => players(who, &p("player"), false)?,
                },
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "act.score" => {
            names.feature(FEATURE_SCORE, at)?;
            args(b, at, &["mod", "n"], &["player"])?;
            Action::Score {
                player: match b.get("player") {
                    None => Players::Current,
                    Some(who) => players(who, &p("player"), false)?,
                },
                modify: game_mod(b, at)?,
                n: num(have(b, "n"), &p("n"), 0, INT_MAX, names)?,
            }
        }
        "act.transform" => {
            args(b, at, &["units", "to"], &[])?;
            Action::Transform {
                units: selection("units")?,
                to: unit_type(have(b, "to"), &p("to"))?,
            }
        }
        "act.alliance" => {
            args(b, at, &["player", "with", "do"], &["mutual"])?;
            Action::Alliance {
                player: players(have(b, "player"), &p("player"), false)?,
                with: players(have(b, "with"), &p("with"), false)?,
                ally: choice(have(b, "do"), &p("do"), &[("ally", true), ("enemy", false)])?,
                mutual: flag_on(b, at, "mutual")?,
            }
        }
        "act.vision" => {
            args(b, at, &["player", "with", "do"], &["mutual"])?;
            Action::Vision {
                player: players(have(b, "player"), &p("player"), false)?,
                with: players(have(b, "with"), &p("with"), false)?,
                share: choice(
                    have(b, "do"),
                    &p("do"),
                    &[("share", true), ("unshare", false)],
                )?,
                mutual: flag_on(b, at, "mutual")?,
            }
        }
        "act.reveal" => {
            args(b, at, &["players", "location"], &[])?;
            Action::Reveal {
                players: players(have(b, "players"), &p("players"), false)?,
                location: location(have(b, "location"), &p("location"), names)?,
            }
        }
        "act.allow" => {
            args(b, at, &["player", "what", "id", "allow"], &[])?;
            const WHAT: [(&str, Allow); 3] = [
                ("unit", Allow::Unit),
                ("upgrade", Allow::Upgrade),
                ("spell", Allow::Spell),
            ];
            let what = choice(have(b, "what"), &p("what"), &WHAT)?;
            Action::Allow {
                player: players(have(b, "player"), &p("player"), false)?,
                what,
                id: allow_bit(what, have(b, "id"), &p("id"))?,
                allow: boolean(have(b, "allow"), &p("allow"))?,
            }
        }
        "act.terrain" => {
            names.feature(FEATURE_TERRAIN, at)?;
            args(b, at, &["location", "remove"], &[])?;
            const REMOVE: [(&str, Terrain); 3] = [
                ("trees", Terrain::Trees),
                ("rocks", Terrain::Rocks),
                ("walls", Terrain::Walls),
            ];
            Action::Terrain {
                location: location(have(b, "location"), &p("location"), names)?,
                remove: choice(have(b, "remove"), &p("remove"), &REMOVE)?,
            }
        }
        "act.ai" => {
            names.feature(FEATURE_AI, at)?;
            args(b, at, &["player", "script"], &[])?;
            let script = have(b, "script");
            Action::Ai {
                player: players(have(b, "player"), &p("player"), false)?,
                script: if script.as_str().is_some() {
                    choice(script, &p("script"), &AI_SCRIPTS)?
                } else {
                    int(script, &p("script"), 0, 127)? as u8
                },
            }
        }
        "act.center" | "act.ping" => {
            names.feature(FEATURE_CUES, at)?;
            args(b, at, &["player", "location"], &[])?;
            let player = players(have(b, "player"), &p("player"), false)?;
            let location = location(have(b, "location"), &p("location"), names)?;
            if kind == "act.center" {
                Action::Center { player, location }
            } else {
                Action::Ping { player, location }
            }
        }
        "act.sound" => {
            names.feature(FEATURE_CUES, at)?;
            args(b, at, &["player", "sound"], &[])?;
            let sound = text(have(b, "sound"), &p("sound"))?;
            if sound.is_empty() || sound.len() > 64 || !sound.bytes().all(|c| (0x20..0x7f).contains(&c)) {
                return fault("bad_value", &p("sound"));
            }
            Action::Sound {
                player: players(have(b, "player"), &p("player"), false)?,
                sound: sound.to_owned(),
            }
        }
        "act.pause" => {
            names.feature(FEATURE_PAUSE, at)?;
            args(b, at, &[], &[])?;
            Action::Pause { on: true }
        }
        "act.objectives" => {
            names.feature(FEATURE_OBJECTIVES, at)?;
            args(b, at, &["objectives"], &[])?;
            let at = p("objectives");
            let list = objective_list(have(b, "objectives"), &at, names)?;
            // An empty line would be no line on the HUD.
            if let Some(i) = list.iter().position(Vec::is_empty) {
                return fault("bad_value", &format!("{at}/{i}"));
            }
            Action::Objectives(list)
        }
        k if LATER_ACTIONS.contains(&k) => return fault("unsupported", &p("type")),
        _ => return fault("unknown_block", &p("type")),
    })
}

// `INT_MIN` documents the low end of an `Int` for a signed variable; `value_range` is what the
// blocks use.
const _: () = assert!(INT_MIN == i32::MIN as i64);

#[cfg(test)]
mod tests;

/// BRF-01: a briefing's objectives, up to `MAX_OBJECTIVES` lines of text (variables allowed), each
/// at most `MAX_OBJECTIVE` bytes once printed.
fn objective_list(v: &Value, at: &str, names: &Names) -> Result<Vec<Vec<TextPart>>, Fault> {
    text_list(v, at, names, MAX_OBJECTIVES, MAX_OBJECTIVE)
}

/// Up to `most` one-line texts (variables allowed), each at most `max` bytes once printed.
fn text_list(v: &Value, at: &str, names: &Names, most: usize, max: usize) -> Result<Vec<Vec<TextPart>>, Fault> {
    let Some(items) = v.as_array() else {
        return fault("bad_type", at);
    };
    if items.len() > most {
        return fault("too_many", at);
    }
    items
        .iter()
        .enumerate()
        .map(|(i, item)| template_limit(item, &format!("{at}/{i}"), names, false, max))
        .collect()
}
