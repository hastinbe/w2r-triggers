//! The W2R Mod Loader plugin (32-bit only, like the game): hands the map's `TRIG` section to the
//! parser and each game step to the engine (w2r-sdk `docs/abi.md`, "Map sections" and "The game
//! step").
//!
//! - `W2R_EVT_MAP_SECTION`: the document is parsed and checked. A bad one refuses the map with the
//!   validation code and the JSON pointer; a good one becomes a new engine, not yet started.
//! - `W2R_EVT_SIM_STEP`: the engine runs one step. The first step starts it (RUN-02).
//! - `W2R_EVT_MATCH_END`, and a new match starting while an engine is running: the engine is dropped,
//!   so the next map, which may have no triggers, starts clean.
//!
//! Three things reach into the game beyond reading and writing player values:
//!
//! - **Results** (LDR-06): the engine's victory or defeat is written to `PlayerMatchResult`, and for
//!   the local player the game's own `MissionWon` or `MissionLost` then shows the box and the score
//!   screen.
//! - **Game rules off** (RUN-09): the game calls the function in `VictoryFn` every 50 cycles to
//!   decide victory and defeat by its own rules. While a document with `gameRules` `"off"` runs,
//!   that pointer holds a function of ours that does nothing.
//! - **Campaign progress**: the game's win routines mark a campaign mission as finished whatever map
//!   was played. While a trigger map is up, that call (`GlobalSaveRecordMission`) is swallowed.
//!
//! - **Invincible units**: while a document that asks for the feature is up, the game's
//!   `ApplyDamage` is hooked, and damage to a unit the engine has marked is dropped.
//!
//! Game values are found by symbol name (LDR-04); this file holds no addresses. All of it runs on
//! the game's main thread.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use w2r_abi::*;

use crate::doc::{self, Allow, Mem, Terrain};
use crate::engine::{
    BriefingWords, CARGO_GOLD, CARGO_LUMBER, CARGO_NONE, CARGO_OIL, Control, Engine, Game, Unit, UnitKind,
};

static HOST: AtomicPtr<W2rHost> = AtomicPtr::new(core::ptr::null_mut());
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static GAME: Mutex<Option<Addresses>> = Mutex::new(None);

/// The match being played, or about to be, is on a map with triggers.
static MAP_UP: AtomicBool = AtomicBool::new(false);
/// What `VictoryFn` held before [`no_rules`] replaced it; 0 when it is not replaced.
static GAME_RULES: AtomicUsize = AtomicUsize::new(0);
/// The game's `GlobalSaveRecordMission`, to call when no trigger map is up, and the hook's handle.
static RECORD_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static RECORD_HOOK: AtomicU32 = AtomicU32::new(0);

/// The game's `ApplyDamage`, the hook's handle (0: not hooked) and the symbol to hook.
static DAMAGE_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static DAMAGE_HOOK: AtomicU32 = AtomicU32::new(0);
static DAMAGE_SYMBOL: AtomicU32 = AtomicU32::new(0);
/// The invincible units, as (slot, serial), and how many there are, for the hook's quick way out.
static INVINCIBLE: Mutex<Vec<(u16, u32)>> = Mutex::new(Vec::new());
static INVINCIBLE_COUNT: AtomicUsize = AtomicUsize::new(0);
/// The countdown as it is on the screen, and the game's pace: when it was last measured, the step
/// then, and the steps a second found.
static TIMER_TEXT: Mutex<String> = Mutex::new(String::new());
static PACE: Mutex<Option<(Instant, u32, f32)>> = Mutex::new(None);
/// Steps a second until the pace has been measured: the game's default speed.
const DEFAULT_PACE: f32 = 75.0;
/// The HUD line the countdown is shown on.
const TIMER_KEY: &str = "countdown";
/// The HUD lines `act.objectives` shows the objectives on, top left, one each.
const OBJECTIVE_KEYS: [&str; doc::MAX_HUD_OBJECTIVES] = ["objective1", "objective2", "objective3"];

/// A briefing's `music` is set as the host's briefing song; given back when a briefing has none
/// and when the map's engine goes.
static BRIEFING_MUSIC: AtomicBool = AtomicBool::new(false);

/// The map's `UNIT` section as (x, y, type, owner), kept from the map's load for UV-03.
static PLACED: Mutex<Vec<(u16, u16, u8, u8)>> = Mutex::new(Vec::new());

/// `PlayerMatchResult` values.
const RESULT_DEFEAT: u8 = 2;
const RESULT_VICTORY: u8 = 3;

type VoidFn = unsafe extern "C" fn();
type KillFn = unsafe extern "C" fn(*mut c_void);
type CreateFn = unsafe extern "C" fn(u32, u32, u32, u32) -> *mut c_void;
type PlaceFn = unsafe extern "C" fn(u32, u32, u32, u32, *const c_void) -> *mut c_void;
type GiveFn = unsafe extern "C" fn(*mut c_void, u32, i32);
type OrderFn = unsafe extern "C" fn(*mut c_void, i32, i32, *mut c_void, usize);
type PushFn = unsafe extern "C" fn(*const u8, i32, u32);
type TileFn = unsafe extern "C" fn(*mut c_void);
type TileFreeFn = unsafe extern "C" fn(*const i16) -> bool;
type RetypeFn = unsafe extern "C" fn(*mut c_void, u32);
type TileAtFn = unsafe extern "C" fn(i32, i32);
type DamageFn = unsafe extern "C" fn(*mut c_void, *mut c_void, u32);

/// The game's unit record: its size and the fields read here.
const UNIT_SIZE: usize = 0x98;
/// Its position in pixels (two u16), 32 to a tile.
const UNIT_PIXEL_X: usize = 0;
const UNIT_PIXEL_Y: usize = 2;
const UNIT_SERIAL: usize = 0x14;
const UNIT_TILE_X: usize = 0x18;
const UNIT_TILE_Y: usize = 0x1a;
const UNIT_STATE: usize = 0x1e;
const UNIT_HP: usize = 0x22;
const UNIT_MANA: usize = 0x26;
const UNIT_KIND: usize = 0x27;
const UNIT_MOVE_CLASS: usize = 0x2a;
const UNIT_OWNER: usize = 0x2c;
/// A byte of flags; this bit asks the game to draw the unit again.
const UNIT_DRAW: usize = 6;
const DRAW_AGAIN: u8 = 0x20;
/// A worker's or a tanker's flags, and the bits read here: it carries a load; a worker's load is
/// gold (else lumber).
const UNIT_WORK: usize = 0x75;
const WORK_CARRYING: u8 = 0x20;
const WORK_GOLD: u8 = 0x80;
/// What is left in a mine, an oil patch or a platform: a u16 of loads of 100.
const UNIT_LOADS: usize = 0x82;
const LOAD: u32 = 100;
/// The tile it is heading for (two u16); its own tile when it stands.
const UNIT_GOAL_X: usize = 0x6c;
const UNIT_GOAL_Y: usize = 0x6e;
/// A u32 the game's order routine leaves set and the next order must find clear.
const UNIT_ORDER_PENDING: usize = 0x54;
/// State bits: any of the low three means free, dying or dead.
const STATE_GONE: u16 = 7;
const STATE_INSIDE: u16 = 8;
const STATE_FINISHED: u16 = 0x80;
/// Not on the map as a unit that can take an order: free, dying, dead, or inside something. (Bit
/// 0x4000 is not here: the game sets it on a unit that has just been stopped, and a move order
/// right after is accepted.)
const STATE_NO_ORDERS: u16 = 0x000f;
/// Movement classes other than land.
const CLASS_AIR: u8 = 1;
const CLASS_WATER: u8 = 2;
const CLASS_SHORE: u8 = 3;
/// The game's unit array never holds more than this.
const MAX_UNITS: usize = 1600;
/// The game's unit type tables have this many entries.
const UNIT_KINDS: u8 = 110;
/// `UnitTypeFlags` bits.
const KIND_BUILDING: u32 = 0x20;
const KIND_WORKER: u32 = 0x100;
const KIND_TANKER: u32 = 0x200;
const KIND_ON_RESOURCE: u32 = 0x800;
const KIND_HAS_MANA: u32 = 0x20000;
const KIND_CAN_ATTACK: u32 = 0x80000;
/// Any of these: the type can move.
const KIND_MOBILE: u32 = 0x1f;
/// The game's order id for stop.
const ORDER_STOP: u8 = 2;
/// An order whose `OrderAllowed` entry has this bit is a spell: not given as a plain order.
const ORDER_IS_SPELL: u32 = 0x20000;
/// The unit types that hold a resource: the two oil platforms, the gold mine, the oil patch.
const KINDS_WITH_RESOURCE: [u8; 4] = [86, 87, 92, 93];
/// The oil patch, and the two oil platforms (human, orc).
const OIL_PATCH: u8 = 93;
const OIL_PLATFORMS: [u8; 2] = [86, 87];
/// A tile's kind: a forest tile, one a worker is chopping, a rock tile. Open ground holds its
/// pathing region instead: a value with `KIND_REGION` set, below `KIND_MARKS`.
const KIND_TREE: u16 = 0xFFFE;
const KIND_TREE_TAKEN: u16 = 0xFFFC;
const KIND_ROCK: u16 = 0xFFFD;
const KIND_REGION: u16 = 0x4000;
const KIND_MARKS: u16 = 0xFFFA;
/// A tile's flags: either bit says a wall stands on it.
const TILE_WALL: u16 = 0x0C;
/// A wall has fewer stages than this; the count only bounds the loop.
const WALL_STAGES: usize = 8;
/// The fog's shade and explored maps hold this for a tile in the dark, and 0 for one in full view.
const FOG_DARK: u8 = 0x10;
/// How far from the tile asked for a place is searched, as the game does for a trained unit.
const PLACE_RADIUS: i32 = 12;
type RecordFn = unsafe extern "thiscall" fn(*mut c_void, u32);

fn s(text: &str) -> W2rStr {
    W2rStr {
        ptr: text.as_ptr().cast(),
        len: text.len() as u32,
    }
}

fn log(host: &W2rHost, level: u32, text: &str) {
    unsafe { (host.log)(host.token, level, s(text)) };
}

fn host() -> Option<&'static W2rHost> {
    unsafe { HOST.load(Ordering::Acquire).as_ref() }
}

fn addresses() -> Option<Addresses> {
    *GAME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the game keeps what the engine reads and writes, found once at load.
#[derive(Clone, Copy)]
struct Addresses {
    /// u32 for each player: stored gold, lumber, oil.
    stores: [usize; 3],
    /// u8 for each player: who controls it (0 human, 1 computer, 2 passive, 3 nobody).
    owner: usize,
    /// u8 for each player: 0 while playing, else the match result.
    result: usize,
    /// u8 for each player: the AI script number; one 0x30-byte state block for each player; the loaded
    /// `ai.bin` (a pointer to its image).
    ai_id: usize,
    ai_state: usize,
    ai_bin: usize,
    /// i32 camera x then y; u16 view width and height in pixels; the game's clamp; the pause flag byte; the
    /// post-effect setter and the pause button refresh; the interface redraw flag.
    camera: usize,
    view_w: usize,
    view_h: usize,
    clamp_camera: usize,
    pause_flags: usize,
    set_post_effect: usize,
    refresh_pause: usize,
    redraw: usize,
    /// u32: the synced random seed.
    seed: usize,
    /// The pointer to the function that applies the game's own victory and defeat rules.
    victory_fn: usize,
    /// The game's routines that end the local player's match.
    mission_won: usize,
    mission_lost: usize,
    /// The pointer to the unit array, and the u32 count of its records.
    units: usize,
    unit_count: usize,
    /// For each unit type: a u32 of flags, and its footprint as two i16 (width, height).
    kind_flags: usize,
    footprint: usize,
    /// u8: the map's width and height in tiles.
    map_side: usize,
    /// The game's routines that kill a unit and that create one on the nearest free tile.
    kill: usize,
    place: usize,
    /// The game's plain unit creation, and the u16 that is 1 while a scenario is being set up.
    create: usize,
    setup: usize,
    /// For each unit type: a u16, the most hit points.
    max_hp: usize,
    /// The game's routine that changes a unit's owner.
    change_owner: usize,
    /// Orders: the routine that gives one to a unit, the u16 it reads the order id from, and for
    /// each order id a handler (pointer), the type flags a unit needs (u32) and whether it is an
    /// attack (u8).
    unit_order: usize,
    order_current: usize,
    order_handlers: usize,
    order_allowed: usize,
    order_attack: usize,
    /// The game's routine that puts a line on the message line.
    push_message: usize,
    /// The game's routines that take a unit off its tile and put it on the tile its record names.
    tile_clear: usize,
    tile_set: usize,
    /// The game's test for a tile a unit may be placed on, and the two variables it reads: the
    /// movement class (u16) and whether the tile must be in one region (u8). For each unit type,
    /// a u8: its movement class.
    tile_free: usize,
    place_class: usize,
    place_region: usize,
    kind_class: usize,
    /// 16 bytes for each player: 1 where it treats the other player as an ally. The routine
    /// brings the colours the local player sees others in up to date.
    stance: usize,
    relation_colours: usize,
    /// u8 for each player: a bit for each player that sees what it sees.
    vision: usize,
    /// Pointers to the fog's maps, a byte a tile: what the local player has explored, how dark
    /// each tile is drawn, and for the game's rules a bit for each player that does not see it.
    fog_explored: usize,
    fog_shade: usize,
    fog_hidden: usize,
    /// For each player: u16 counts, then u32 totals mined, the race (u8).
    units_alive: usize,
    buildings_standing: usize,
    units_lost: usize,
    buildings_lost: usize,
    kills: usize,
    razings: usize,
    rescued: usize,
    delivered: usize,
    mined: [usize; 3],
    races: usize,
    /// u32 for each player, a bit for each: what it may build, research and learn, and what it
    /// has researched. For each order id a u16: a spell's mana cost.
    allowed: [usize; 3],
    learned: usize,
    spell_cost: usize,
    /// The game's routines that take a unit out of its count tables, change its type, and put it
    /// back in the tables.
    tables_remove: usize,
    retype: usize,
    tables_add: usize,
    /// Pointers to a u16 a tile: its flags, and its kind (a forest or rock mark, or the pathing
    /// region of open ground). The u16 is the region a cleared tile gets; the routines clear a
    /// forest tile, clear a rock tile, and take a wall tile one stage down.
    tile_flags: usize,
    tile_kind: usize,
    fill_region: usize,
    remove_tree: usize,
    remove_rock: usize,
    wall_damage: usize,
}

fn lookup(host: &W2rHost, name: &str) -> Result<(W2rHandle, usize), String> {
    let mut handle: W2rHandle = 0;
    let mut address = 0usize;
    let found = unsafe { (host.symbol_lookup)(host.token, s(name), &mut handle) };
    if found != W2R_OK {
        return Err(format!("the loader does not know {name} ({found})"));
    }
    let status = unsafe { (host.symbol_address)(host.token, handle, &mut address) };
    if status != W2R_OK || address == 0 {
        return Err(format!("no address for {name} ({status})"));
    }
    Ok((handle, address))
}

impl Addresses {
    fn find(host: &W2rHost) -> Result<Self, String> {
        let get = |name: &str| lookup(host, name).map(|(_, address)| address);
        Ok(Addresses {
            stores: [get("PlayerGold")?, get("PlayerLumber")?, get("PlayerOil")?],
            owner: get("PlayerOwner")?,
            ai_id: get("AiScriptId")?,
            ai_state: get("AiScriptState")?,
            ai_bin: get("AiScriptBin")?,
            camera: get("CameraScrollX")?,
            view_w: get("ViewportWidth")?,
            view_h: get("ViewportHeight")?,
            clamp_camera: get("ClampCamera")?,
            pause_flags: get("MatchPauseFlags")?,
            set_post_effect: get("SetPostEffect")?,
            refresh_pause: get("RefreshPauseButtons")?,
            redraw: get("UiRedrawFlag")?,
            result: get("PlayerMatchResult")?,
            seed: get("GameSeed")?,
            victory_fn: get("VictoryFn")?,
            mission_won: get("MissionWon")?,
            mission_lost: get("MissionLost")?,
            units: get("UnitArrayPtr")?,
            unit_count: get("UnitCount")?,
            kind_flags: get("UnitTypeFlags")?,
            footprint: get("UnitTypeFootprint")?,
            map_side: get("MapSide")?,
            kill: get("KillUnit")?,
            place: get("PlaceTrainedUnit")?,
            create: get("UnitCreate")?,
            setup: get("ScenarioSetup")?,
            max_hp: get("UnitTypeMaxHp")?,
            change_owner: get("UnitChangeOwner")?,
            unit_order: get("UnitOrder")?,
            order_current: get("OrderCurrent")?,
            order_handlers: get("OrderHandlers")?,
            order_allowed: get("OrderAllowed")?,
            order_attack: get("OrderNeedsAttack")?,
            push_message: get("PushMapMessage")?,
            tile_clear: get("UnitTileClear")?,
            tile_set: get("UnitTileSet")?,
            tile_free: get("PlaceTileFree")?,
            place_class: get("PlaceMoveClass")?,
            place_region: get("PlaceSameRegion")?,
            kind_class: get("UnitTypeMoveClass")?,
            stance: get("DiplomacyStance")?,
            relation_colours: get("RelationColours")?,
            vision: get("VisionMasks")?,
            fog_explored: get("FogExploredPtr")?,
            fog_shade: get("FogShadePtr")?,
            fog_hidden: get("FogVisibilityPtr")?,
            units_alive: get("PlayerUnitsAlive")?,
            buildings_standing: get("PlayerBuildingsStanding")?,
            units_lost: get("ScoreUnitsLost")?,
            buildings_lost: get("ScoreBuildingsLost")?,
            kills: get("ScoreUnitsKilled")?,
            razings: get("ScoreBuildingsRazed")?,
            rescued: get("ScoreRescued")?,
            delivered: get("ScoreDelivered")?,
            mined: [
                get("ScoreGoldMined")?,
                get("ScoreLumberMined")?,
                get("ScoreOilMined")?,
            ],
            races: get("PlayerRaces")?,
            allowed: [
                get("AllowedUnits")?,
                get("AllowedUpgrades")?,
                get("AllowedSpells")?,
            ],
            learned: get("LearnedSpells")?,
            spell_cost: get("SpellManaCost")?,
            tables_remove: get("UnitRemoveFromTables")?,
            retype: get("UnitSetType")?,
            tables_add: get("UnitAddToTables")?,
            tile_flags: get("TileFlagsPtr")?,
            tile_kind: get("TileKindPtr")?,
            fill_region: get("TerrainFillRegion")?,
            remove_tree: get("TerrainRemoveTree")?,
            remove_rock: get("TerrainRemoveRock")?,
            wall_damage: get("WallDamage")?,
        })
    }

    fn byte(&self, base: usize, player: u8) -> u8 {
        // SAFETY: the game's per-player byte arrays hold at least 8 players; `player` is 0 to 7.
        unsafe { core::ptr::read_volatile((base + usize::from(player)) as *const u8) }
    }

    /// Puts [`no_rules`] where the game keeps its rules function, remembering the game's.
    /// Called on every step of a match with the rules off, so a pointer the game sets again is
    /// replaced again.
    fn rules_off(&self) {
        let ours = no_rules as *const () as usize;
        // SAFETY: `VictoryFn` is a pointer variable of the game.
        unsafe {
            let now = core::ptr::read_volatile(self.victory_fn as *const usize);
            if now != ours {
                GAME_RULES.store(now, Ordering::Release);
                core::ptr::write_volatile(self.victory_fn as *mut usize, ours);
            }
        }
    }

    /// Gives the game its rules function back, if ours is still where we put it.
    fn rules_back(&self) {
        let game = GAME_RULES.swap(0, Ordering::AcqRel);
        if game == 0 {
            return;
        }
        // SAFETY: as `rules_off`.
        unsafe {
            if core::ptr::read_volatile(self.victory_fn as *const usize)
                == no_rules as *const () as usize
            {
                core::ptr::write_volatile(self.victory_fn as *mut usize, game);
            }
        }
    }
}

/// What the game calls in place of its own victory and defeat rules while they are off.
unsafe extern "C" fn no_rules() {}

/// The game for one step of the engine: the addresses, the local player (for what is only shown,
/// never for game state) and the results the engine gave.
struct Live {
    a: Addresses,
    local: u8,
    results: Vec<(u8, bool)>,
}

impl Live {
    /// The unit array's address and how many records it holds; 0 records when there is none.
    fn unit_array(&self) -> (usize, usize) {
        // SAFETY: two variables of the game.
        unsafe {
            let base = core::ptr::read_unaligned(self.a.units as *const usize);
            let count = core::ptr::read_unaligned(self.a.unit_count as *const u32) as usize;
            if base == 0 {
                (0, 0)
            } else {
                (base, count.min(MAX_UNITS))
            }
        }
    }

    fn kind_flags(&self, kind: u8) -> u32 {
        if kind >= UNIT_KINDS {
            return 0;
        }
        // SAFETY: the game's table of a u32 for each unit type.
        unsafe {
            core::ptr::read_unaligned((self.a.kind_flags + usize::from(kind) * 4) as *const u32)
        }
    }
}

impl Live {
    /// A finished building on the nearest place to the tile where its whole footprint fits.
    ///
    /// The game's placing routine tests one tile, so it cannot place a building. Here the game's
    /// own `UnitCreate` is tried on each tile outward from the one given, in a fixed order, until
    /// it accepts one: it refuses a place where the footprint does not fit. `UnitCreate` makes a
    /// building complete only while the game's scenario-setup flag is set, as it is when a map's
    /// own units are placed, so the flag is set for the call and put back.
    fn create_building(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> *mut c_void {
        let side = i32::from(self.map_side());
        let create: CreateFn = unsafe { core::mem::transmute(self.a.create) };
        // SAFETY: a u16 of the game, read and written on the main thread inside the step.
        let before = unsafe { core::ptr::read_unaligned(self.a.setup as *const u16) };
        unsafe { core::ptr::write_unaligned(self.a.setup as *mut u16, 1) };
        let mut made = core::ptr::null_mut();
        'search: for radius in 0..=PLACE_RADIUS {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius {
                        continue;
                    }
                    let (tx, ty) = (i32::from(x) + dx, i32::from(y) + dy);
                    if tx < 0 || ty < 0 || tx >= side || ty >= side {
                        continue;
                    }
                    // SAFETY: the game's unit creation, with the tile's pixel position; it
                    // returns null, and keeps nothing, when the unit cannot stand there.
                    let unit = unsafe {
                        create(
                            tx as u32 * 32,
                            ty as u32 * 32,
                            u32::from(kind),
                            u32::from(owner),
                        )
                    };
                    if !unit.is_null() {
                        made = unit;
                        break 'search;
                    }
                }
            }
        }
        unsafe { core::ptr::write_unaligned(self.a.setup as *mut u16, before) };
        made
    }
}

impl Live {
    /// The record of the living unit in the slot.
    fn record(&self, slot: u16) -> Option<usize> {
        let (base, count) = self.unit_array();
        if usize::from(slot) >= count {
            return None;
        }
        let record = base + usize::from(slot) * UNIT_SIZE;
        // SAFETY: a record inside the game's unit array.
        let state = unsafe { core::ptr::read_unaligned((record + UNIT_STATE) as *const u16) };
        (state & STATE_GONE == 0).then_some(record)
    }

    /// The living oil patch nearest the tile, within the placing radius: its slot, tile and what is
    /// left in it.
    fn nearest_oil_patch(&self, x: u8, y: u8) -> Option<(u16, u8, u8, u16)> {
        let (base, count) = self.unit_array();
        let mut best: Option<(i32, u16, u8, u8, u16)> = None;
        for slot in 0..count as u16 {
            let Some(record) = self.record(slot) else { continue };
            // SAFETY: a record inside the game's unit array.
            let (kind, tx, ty, loads) = unsafe {
                (
                    core::ptr::read_volatile((record + UNIT_KIND) as *const u8),
                    core::ptr::read_unaligned((record + UNIT_TILE_X) as *const i16),
                    core::ptr::read_unaligned((record + UNIT_TILE_Y) as *const i16),
                    core::ptr::read_unaligned((record + UNIT_LOADS) as *const u16),
                )
            };
            if kind != OIL_PATCH || tx < 0 || ty < 0 || base == 0 {
                continue;
            }
            let d = (i32::from(tx) - i32::from(x)).abs().max((i32::from(ty) - i32::from(y)).abs());
            if d <= PLACE_RADIUS && best.map_or(true, |b| d < b.0) {
                best = Some((d, slot, tx as u8, ty as u8, loads));
            }
        }
        best.map(|(_, slot, tx, ty, loads)| (slot, tx, ty, loads))
    }

    /// The slot of a unit record the game returned.
    fn slot_of(&self, record: *mut c_void) -> Option<u16> {
        let (base, count) = self.unit_array();
        let offset = (record as usize).checked_sub(base)?;
        let slot = offset / UNIT_SIZE;
        (base != 0 && offset % UNIT_SIZE == 0 && slot < count).then_some(slot as u16)
    }

    fn read_unit(&self, slot: u16) -> Option<Unit> {
        let record = self.record(slot)?;
        // SAFETY: a record inside the game's unit array.
        let (state, kind, class, owner, x, y, serial, hp, mana) = unsafe {
            (
                core::ptr::read_unaligned((record + UNIT_STATE) as *const u16),
                core::ptr::read_volatile((record + UNIT_KIND) as *const u8),
                core::ptr::read_volatile((record + UNIT_MOVE_CLASS) as *const u8),
                core::ptr::read_volatile((record + UNIT_OWNER) as *const u8),
                core::ptr::read_unaligned((record + UNIT_TILE_X) as *const i16),
                core::ptr::read_unaligned((record + UNIT_TILE_Y) as *const i16),
                core::ptr::read_unaligned((record + UNIT_SERIAL) as *const u32),
                core::ptr::read_unaligned((record + UNIT_HP) as *const u16),
                core::ptr::read_volatile((record + UNIT_MANA) as *const u8),
            )
        };
        let layer = if self.kind_flags(kind) & KIND_BUILDING != 0 {
            doc::LAND
        } else {
            match class {
                CLASS_AIR => doc::AIR,
                CLASS_WATER | CLASS_SHORE => doc::SEA,
                _ => doc::LAND,
            }
        };
        Some(Unit {
            slot,
            serial,
            kind,
            owner,
            x: x.clamp(0, 255) as u8,
            y: y.clamp(0, 255) as u8,
            layer,
            hp,
            mana,
            finished: state & STATE_FINISHED != 0,
            inside: state & STATE_INSIDE != 0,
            cargo: self.cargo(record, kind),
        })
    }

    /// What a worker or a tanker carries; nothing for any other unit.
    fn cargo(&self, record: usize, kind: u8) -> u8 {
        let flags = self.kind_flags(kind);
        if flags & (KIND_WORKER | KIND_TANKER) == 0 {
            return CARGO_NONE;
        }
        // SAFETY: a byte of a living unit's record.
        let work = unsafe { core::ptr::read_volatile((record + UNIT_WORK) as *const u8) };
        match (work & WORK_CARRYING != 0, flags & KIND_TANKER != 0) {
            (false, _) => CARGO_NONE,
            (true, true) => CARGO_OIL,
            (true, false) if work & WORK_GOLD != 0 => CARGO_GOLD,
            (true, false) => CARGO_LUMBER,
        }
    }

    /// A u16 of a per-player table.
    fn count(&self, table: usize, player: u8) -> u32 {
        // SAFETY: the game's per-player u16 tables hold 16 players.
        u32::from(unsafe {
            core::ptr::read_unaligned((table + usize::from(player & 15) * 2) as *const u16)
        })
    }

    /// Sets or clears one bit of a per-player u32 table.
    fn set_bit(&self, table: usize, player: u8, bit: u8, on: bool) {
        let at = (table + usize::from(player & 15) * 4) as *mut u32;
        // SAFETY: the game's per-player u32 tables hold 16 players; on the main thread inside
        // the step.
        unsafe {
            let now = core::ptr::read_unaligned(at);
            let mask = 1u32 << (bit & 31);
            core::ptr::write_unaligned(at, if on { now | mask } else { now & !mask });
        }
    }
}

impl Game for Live {
    fn placed(&self, index: u16) -> Option<u16> {
        let (x, y, kind, owner) = *PLACED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(usize::from(index))?;
        // The game makes the map's units where the section says, before the first step, and no
        // unit has left its tile by the end of that step. It may have made the other race's unit
        // of the pair (a player who chose the other race), or none (a start location, a player
        // who is not in the game). The owner is the one the section names.
        let mut found = None;
        self.units(&mut |unit| {
            if found.is_none()
                && u16::from(unit.x) == x
                && u16::from(unit.y) == y
                && unit.owner == owner
                && unit.kind | 1 == kind | 1
            {
                found = Some(unit.slot);
            }
        });
        found
    }

    fn units(&self, each: &mut dyn FnMut(&Unit)) {
        let (_, count) = self.unit_array();
        for slot in 0..count {
            if let Some(unit) = self.read_unit(slot as u16) {
                each(&unit);
            }
        }
    }

    fn unit(&self, slot: u16) -> Option<Unit> {
        self.read_unit(slot)
    }

    fn unit_kind(&self, kind: u8) -> UnitKind {
        if kind >= UNIT_KINDS {
            return UnitKind {
                width: 1,
                height: 1,
                building: false,
                worker: false,
                max_hp: 1,
                mana: false,
                resource: false,
            };
        }
        let flags = self.kind_flags(kind);
        // SAFETY: the game's table of two i16 (width, height) for each unit type.
        let (width, height) = unsafe {
            let at = self.a.footprint + usize::from(kind) * 4;
            (
                core::ptr::read_unaligned(at as *const i16),
                core::ptr::read_unaligned((at + 2) as *const i16),
            )
        };
        UnitKind {
            width: width.clamp(1, 255) as u8,
            height: height.clamp(1, 255) as u8,
            building: flags & KIND_BUILDING != 0,
            worker: flags & KIND_WORKER != 0,
            // SAFETY: the game's table of a u16 for each unit type.
            max_hp: unsafe {
                core::ptr::read_unaligned((self.a.max_hp + usize::from(kind) * 2) as *const u16)
            },
            mana: flags & KIND_HAS_MANA != 0,
            resource: KINDS_WITH_RESOURCE.contains(&kind),
        }
    }

    fn kill(&mut self, slot: u16) {
        let Some(record) = self.record(slot) else {
            return;
        };
        // SAFETY: the game's own kill routine on a living unit's record, on the main thread
        // inside the step.
        unsafe { core::mem::transmute::<usize, KillFn>(self.a.kill)(record as *mut c_void) };
    }

    fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> Option<u16> {
        if kind >= UNIT_KINDS {
            return None;
        }
        let flags = self.kind_flags(kind);
        if flags & KIND_BUILDING != 0 {
            // An oil platform stands on the patch: as the game does when one is built, the patch goes
            // away unseen and the platform takes its place with what was left in it.
            if flags & KIND_ON_RESOURCE != 0 {
                if !OIL_PLATFORMS.contains(&kind) {
                    return None;
                }
                let (patch, px, py, loads) = self.nearest_oil_patch(x, y)?;
                self.remove(patch);
                let unit = self.create_building(px, py, kind, owner);
                let slot = self.slot_of(unit)?;
                if let Some(record) = self.record(slot) {
                    // SAFETY: the new platform's record, on the main thread inside the step.
                    unsafe { core::ptr::write_unaligned((record + UNIT_LOADS) as *mut u16, loads) };
                }
                return Some(slot);
            }
            let unit = self.create_building(x, y, kind, owner);
            return self.slot_of(unit);
        }
        let size = (self.a.footprint + usize::from(kind) * 4) as *const c_void;
        // SAFETY: the routine the game places a trained unit with: tile, type, owner and the
        // type's footprint entry. It searches outward for a free tile and returns the unit or null.
        let unit = unsafe {
            core::mem::transmute::<usize, PlaceFn>(self.a.place)(
                u32::from(x),
                u32::from(y),
                u32::from(kind),
                u32::from(owner),
                size,
            )
        };
        self.slot_of(unit)
    }

    fn remove(&mut self, slot: u16) {
        let Some(record) = self.record(slot) else {
            return;
        };
        // The game's own way to take a unit away unseen (it does this to the oil patch under a
        // new platform): mark it hidden, then kill it. A hidden unit leaves no body and a hidden
        // building no rubble, and while the scenario-setup flag is set the kill makes no sound.
        // SAFETY: the unit's state word and a u16 of the game, on the main thread inside the step;
        // then the game's kill routine on a living unit's record.
        unsafe {
            let state = core::ptr::read_unaligned((record + UNIT_STATE) as *const u16);
            core::ptr::write_unaligned((record + UNIT_STATE) as *mut u16, state | STATE_INSIDE);
            let before = core::ptr::read_unaligned(self.a.setup as *const u16);
            core::ptr::write_unaligned(self.a.setup as *mut u16, 1);
            core::mem::transmute::<usize, KillFn>(self.a.kill)(record as *mut c_void);
            core::ptr::write_unaligned(self.a.setup as *mut u16, before);
        }
    }

    fn relocate(&mut self, slot: u16, x: u8, y: u8) -> bool {
        let Some(record) = self.record(slot) else {
            return false;
        };
        let side = i32::from(self.map_side());
        // SAFETY: the unit's record, read on the main thread.
        let (state, kind, here_x, here_y) = unsafe {
            (
                core::ptr::read_unaligned((record + UNIT_STATE) as *const u16),
                core::ptr::read_volatile((record + UNIT_KIND) as *const u8),
                core::ptr::read_unaligned((record + UNIT_TILE_X) as *const i16),
                core::ptr::read_unaligned((record + UNIT_TILE_Y) as *const i16),
            )
        };
        let flags = self.kind_flags(kind);
        if kind >= UNIT_KINDS
            || state & STATE_NO_ORDERS != 0
            || flags & KIND_BUILDING != 0
            || flags & KIND_MOBILE == 0
        {
            self.note(&format!("act.move: unit {slot} (kind {kind}, state {state:#06x}) cannot be moved"));
            return false;
        }
        let free: TileFreeFn = unsafe { core::mem::transmute(self.a.tile_free) };
        // The game's test reads the movement class from a variable, as when it places a trained
        // unit, and a flag that would keep the search to one region. Both are put back.
        // SAFETY: variables and a table of the game, on the main thread inside the step.
        let (class_before, region_before) = unsafe {
            let class =
                core::ptr::read_volatile((self.a.kind_class + usize::from(kind)) as *const u8);
            let before = (
                core::ptr::read_unaligned(self.a.place_class as *const u16),
                core::ptr::read_volatile(self.a.place_region as *const u8),
            );
            core::ptr::write_unaligned(self.a.place_class as *mut u16, u16::from(class));
            core::ptr::write_volatile(self.a.place_region as *mut u8, 0);
            before
        };
        // Outward from the tile asked for, in the same fixed order a building is placed in.
        let mut found = None;
        'search: for radius in 0..=PLACE_RADIUS {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius {
                        continue;
                    }
                    let (tx, ty) = (i32::from(x) + dx, i32::from(y) + dy);
                    if tx < 0 || ty < 0 || tx >= side || ty >= side {
                        continue;
                    }
                    let tile = [tx as i16, ty as i16];
                    // Its own tile is as near as it gets: it stays.
                    // SAFETY: the game's test, given a tile on the map.
                    if tile == [here_x, here_y] || unsafe { free(tile.as_ptr()) } {
                        found = Some(tile);
                        break 'search;
                    }
                }
            }
        }
        // SAFETY: as above.
        unsafe {
            core::ptr::write_unaligned(self.a.place_class as *mut u16, class_before);
            core::ptr::write_volatile(self.a.place_region as *mut u8, region_before);
        }
        let Some([tx, ty]) = found else {
            return false;
        };
        if [tx, ty] == [here_x, here_y] {
            return true;
        }
        // What the game's unit creation writes for a new unit's place: the pixel position, the
        // tile and the tile it is heading for, between taking it off its old tile and putting it
        // on the new one.
        // SAFETY: the game's two tile routines on a living unit's record, and that record's
        // position fields, on the main thread inside the step.
        unsafe {
            core::mem::transmute::<usize, TileFn>(self.a.tile_clear)(record as *mut c_void);
            for (at, value) in [
                (UNIT_PIXEL_X, tx * 32),
                (UNIT_PIXEL_Y, ty * 32),
                (UNIT_TILE_X, tx),
                (UNIT_TILE_Y, ty),
                (UNIT_GOAL_X, tx),
                (UNIT_GOAL_Y, ty),
            ] {
                core::ptr::write_unaligned((record + at) as *mut i16, value);
            }
            core::mem::transmute::<usize, TileFn>(self.a.tile_set)(record as *mut c_void);
        }
        // It was walking somewhere else: it stops where it now is.
        self.order(slot, ORDER_STOP, tx as u8, ty as u8, None);
        true
    }

    fn give(&mut self, slot: u16, owner: u8) {
        let Some(record) = self.record(slot) else {
            return;
        };
        // The game's routine for a unit that changes sides counts a rescue for the new owner
        // whatever the reason. A rescue is the game's own event (a unit freed by one that walks
        // up to it), not something a trigger does, so the counter is put back as it was.
        let rescued = (self.a.rescued + usize::from(owner & 15) * 2) as *mut u16;
        // SAFETY: the game's own routine for a unit that changes sides, on a living unit's record,
        // on the main thread inside the step, and its u16 counter for the new owner. The last
        // argument: no message to the players.
        unsafe {
            let before = core::ptr::read_unaligned(rescued);
            core::mem::transmute::<usize, GiveFn>(self.a.change_owner)(
                record as *mut c_void,
                u32::from(owner),
                0,
            );
            core::ptr::write_unaligned(rescued, before);
        };
    }

    fn order(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>) {
        let Some(record) = self.record(slot) else {
            return;
        };
        let target = match target {
            None => core::ptr::null_mut(),
            Some(slot) => match self.record(slot) {
                Some(record) => record as *mut c_void,
                None => return,
            },
        };
        let side = self.map_side();
        // The checks the game makes before it gives a player's order to a unit: the unit is on
        // the map and can move, the order has a handler, an attack goes only to a unit that can
        // attack, and the unit's type is one the order allows.
        // SAFETY: the unit's record and the game's order tables, read on the main thread.
        unsafe {
            let state = core::ptr::read_unaligned((record + UNIT_STATE) as *const u16);
            let kind = core::ptr::read_volatile((record + UNIT_KIND) as *const u8);
            let flags = self.kind_flags(kind);
            let entry = usize::from(order);
            let handler =
                core::ptr::read_unaligned((self.a.order_handlers + entry * 4) as *const usize);
            let needs = core::ptr::read_unaligned((self.a.order_allowed + entry * 4) as *const u32);
            let attack = core::ptr::read_volatile((self.a.order_attack + entry) as *const u8);
            static LOGGED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
            let refused = state & STATE_NO_ORDERS != 0
                || flags & KIND_MOBILE == 0
                || handler == 0
                || x >= side
                || y >= side
                || (attack != 0 && flags & KIND_CAN_ATTACK == 0)
                || (needs != 0 && (needs & ORDER_IS_SPELL != 0 || flags & needs == 0));
            if refused && LOGGED.fetch_add(1, core::sync::atomic::Ordering::Relaxed) < 40 {
                if let Some(h) = host() {
                    log(
                        h,
                        W2R_LOG_INFO,
                        &format!(
                            "order {order} to unit {slot} kind {kind} -> {x},{y}: state {state:#06x} flags {flags:#010x} handler {} needs {needs:#x} attack {attack} side {side}: {}",
                            handler != 0,
                            if refused { "refused" } else { "given" }
                        ),
                    );
                }
            }
            if refused {
                return;
            }
            // The game's routine reads the order id from a variable, as when a player's order
            // arrives; it is put back to 0 after.
            core::ptr::write_unaligned(self.a.order_current as *mut u16, u16::from(order));
            core::mem::transmute::<usize, OrderFn>(self.a.unit_order)(
                record as *mut c_void,
                i32::from(x),
                i32::from(y),
                target,
                handler,
            );
            core::ptr::write_unaligned(self.a.order_current as *mut u16, 0);
            core::ptr::write_unaligned((record + UNIT_ORDER_PENDING) as *mut u32, 0);
        }
    }

    fn cast(&mut self, slot: u16, order: u8, x: u8, y: u8, target: Option<u16>) {
        let Some(record) = self.record(slot) else {
            return;
        };
        let target = match target {
            None => core::ptr::null_mut(),
            Some(slot) => match self.record(slot) {
                Some(record) => record as *mut c_void,
                None => return,
            },
        };
        let side = self.map_side();
        // A spell is an order like any other to the game's order routine, which a player's cast
        // reaches after the command card has checked the research. The spell's own routine then
        // walks the caster into range and takes the mana, or drops the order when there is not
        // enough.
        // SAFETY: the unit's record and the game's order tables, read on the main thread.
        unsafe {
            let state = core::ptr::read_unaligned((record + UNIT_STATE) as *const u16);
            let kind = core::ptr::read_volatile((record + UNIT_KIND) as *const u8);
            let entry = usize::from(order);
            let handler =
                core::ptr::read_unaligned((self.a.order_handlers + entry * 4) as *const usize);
            let needs = core::ptr::read_unaligned((self.a.order_allowed + entry * 4) as *const u32);
            if state & STATE_NO_ORDERS != 0
                || self.kind_flags(kind) & KIND_MOBILE == 0
                || handler == 0
                || needs & ORDER_IS_SPELL == 0
                || x >= side
                || y >= side
            {
                self.note(&format!("act.cast: the game would not take order {order} for unit {slot} (kind {kind}, state {state:#06x})"));
                return;
            }
            core::ptr::write_unaligned(self.a.order_current as *mut u16, u16::from(order));
            core::mem::transmute::<usize, OrderFn>(self.a.unit_order)(
                record as *mut c_void,
                i32::from(x),
                i32::from(y),
                target,
                handler,
            );
            core::ptr::write_unaligned(self.a.order_current as *mut u16, 0);
            core::ptr::write_unaligned((record + UNIT_ORDER_PENDING) as *mut u32, 0);
        }
    }

    fn set_hp(&mut self, slot: u16, hp: u16) {
        if let Some(record) = self.record(slot) {
            // SAFETY: the unit's hit points, written on the main thread inside the step.
            unsafe { core::ptr::write_unaligned((record + UNIT_HP) as *mut u16, hp) };
        }
    }

    fn note(&mut self, text: &str) {
        static LINES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
        // A map that does nothing in a loop must not fill the log.
        if LINES.fetch_add(1, core::sync::atomic::Ordering::Relaxed) < 60 {
            if let Some(h) = host() {
                log(h, W2R_LOG_WARN, text);
            }
        }
    }

    fn set_mana(&mut self, slot: u16, mana: u8) {
        if let Some(record) = self.record(slot) {
            // SAFETY: the unit's mana, written on the main thread inside the step.
            unsafe { core::ptr::write_volatile((record + UNIT_MANA) as *mut u8, mana) };
        }
    }

    fn text(&mut self, player: u8, text: &str, yellow: bool, seconds: u8) {
        // TXT-02: only on the machine whose local player the text is for. Nothing of the game's
        // state changes, so the machines stay in step.
        if player != self.local {
            return;
        }
        let mut line = text.as_bytes().to_vec();
        line.push(0);
        // SAFETY: the game's message line routine copies the NUL-terminated text it is given.
        unsafe {
            core::mem::transmute::<usize, PushFn>(self.a.push_message)(
                line.as_ptr(),
                i32::from(yellow),
                u32::from(seconds) * 1000,
            )
        };
    }

    fn briefing(&mut self, player: u8, words: &BriefingWords) {
        // BRF-02: only on the machine whose local player the briefing is for. In a networked
        // match the host shows it over the match without a pause (a skippable panel).
        if player != self.local {
            return;
        }
        set_objectives(words);
        show_briefing(words);
    }

    fn next_scenario(&mut self, file: &str) {
        let Some(host) = (unsafe { HOST.load(Ordering::Acquire).as_ref() }) else {
            return;
        };
        if host.struct_size >= W2R_HOST_BRIEFING_SIZE {
            // A refusal (a bad name) was already checked when the document was read.
            unsafe { (host.next_scenario_set)(host.token, s(file)) };
        }
    }

    fn map_side(&self) -> u8 {
        // SAFETY: a u8 of the game.
        unsafe { core::ptr::read_volatile(self.a.map_side as *const u8) }
    }

    fn present(&self, player: u8) -> bool {
        player < 8 && self.a.byte(self.a.owner, player) <= 2
    }

    fn in_game(&self, player: u8) -> bool {
        self.a.byte(self.a.owner, player) <= 1 && self.a.byte(self.a.result, player) == 0
    }

    fn is_human(&self, player: u8) -> bool {
        self.a.byte(self.a.owner, player) == 0
    }

    fn resource(&self, player: u8, which: usize) -> u32 {
        // SAFETY: the game's per-player u32 arrays; `player` is 0 to 7 and `which` 0 to 2.
        unsafe {
            core::ptr::read_unaligned(
                (self.a.stores[which] + usize::from(player) * 4) as *const u32,
            )
        }
    }

    fn set_resource(&mut self, player: u8, which: usize, value: u32) {
        // SAFETY: as above; written on the main thread inside the game's step.
        unsafe {
            core::ptr::write_unaligned(
                (self.a.stores[which] + usize::from(player) * 4) as *mut u32,
                value,
            )
        }
    }

    fn set_result(&mut self, player: u8, victory: bool) {
        let value = if victory {
            RESULT_VICTORY
        } else {
            RESULT_DEFEAT
        };
        // SAFETY: the game's per-player result bytes; written on the main thread inside the step.
        unsafe {
            core::ptr::write_volatile((self.a.result + usize::from(player)) as *mut u8, value)
        };
        self.results.push((player, victory));
    }

    fn seed(&self) -> u32 {
        // SAFETY: a u32 global of the game.
        unsafe { core::ptr::read_unaligned(self.a.seed as *const u32) }
    }

    fn mem(&self, value: Mem, player: u8) -> u32 {
        let mined = |which: usize| {
            // SAFETY: the game's per-player u32 totals.
            unsafe {
                core::ptr::read_unaligned(
                    (self.a.mined[which] + usize::from(player & 15) * 4) as *const u32,
                )
            }
        };
        match value {
            Mem::Gold => self.resource(player, 0),
            Mem::Lumber => self.resource(player, 1),
            Mem::Oil => self.resource(player, 2),
            Mem::GoldMined => mined(0),
            Mem::LumberMined => mined(1),
            Mem::OilMined => mined(2),
            Mem::UnitsAlive => self.count(self.a.units_alive, player),
            Mem::BuildingsStanding => self.count(self.a.buildings_standing, player),
            Mem::UnitsLost => self.count(self.a.units_lost, player),
            Mem::BuildingsLost => self.count(self.a.buildings_lost, player),
            Mem::Kills => self.count(self.a.kills, player),
            Mem::Razings => self.count(self.a.razings, player),
            Mem::Rescued => self.count(self.a.rescued, player),
            Mem::Delivered => self.count(self.a.delivered, player),
            Mem::Race => u32::from(self.a.byte(self.a.races, player)),
            Mem::Controller => u32::from(self.a.byte(self.a.owner, player)),
        }
    }

    fn allied(&self, a: u8, b: u8) -> bool {
        self.a
            .byte(self.a.stance + usize::from(a & 15) * 16, b & 15)
            != 0
    }

    fn set_allied(&mut self, a: u8, b: u8, allied: bool) {
        let at = self.a.stance + usize::from(a & 15) * 16 + usize::from(b & 15);
        // SAFETY: the game's alliance table, written on the main thread inside the step as the
        // game's own alliance order does; then its routine that works out the colours the local
        // player sees the others in.
        unsafe {
            core::ptr::write_volatile(at as *mut u8, u8::from(allied));
            core::mem::transmute::<usize, VoidFn>(self.a.relation_colours)();
        }
    }

    fn set_vision(&mut self, a: u8, b: u8, share: bool) {
        if a >= 8 || b >= 8 {
            return;
        }
        let at = (self.a.vision + usize::from(a)) as *mut u8;
        // SAFETY: the game's shared vision bytes, one for each of 8 players.
        unsafe {
            let now = core::ptr::read_volatile(at);
            let bit = 1u8 << b;
            core::ptr::write_volatile(at, if share { now | bit } else { now & !bit });
        }
    }

    fn reveal(&mut self, player: u8, left: u8, top: u8, right: u8, bottom: u8) {
        if player >= 8 {
            return;
        }
        let side = usize::from(self.map_side());
        // What the game's own sight does to a tile a unit sees at its brightest: for the rules,
        // the tile stops being hidden from the player and from those who share its vision; on
        // the screen of a machine whose player is one of those, it is explored and lit. The
        // game darkens what no unit sees again by itself.
        // SAFETY: the fog's three maps, `side * side` bytes each, and the shared vision bytes,
        // on the main thread inside the step.
        unsafe {
            let sees = core::ptr::read_volatile((self.a.vision + usize::from(player)) as *const u8)
                | (1 << player);
            let shown = self.local < 8 && sees & (1 << self.local) != 0;
            let hidden = core::ptr::read_unaligned(self.a.fog_hidden as *const usize) as *mut u8;
            let explored =
                core::ptr::read_unaligned(self.a.fog_explored as *const usize) as *mut u8;
            let shade = core::ptr::read_unaligned(self.a.fog_shade as *const usize) as *mut u8;
            if hidden.is_null() || explored.is_null() || shade.is_null() {
                return;
            }
            for y in usize::from(top)..usize::from(bottom).min(side) {
                for x in usize::from(left)..usize::from(right).min(side) {
                    let tile = y * side + x;
                    *hidden.add(tile) &= !sees;
                    if shown {
                        *explored.add(tile) = 0;
                        *shade.add(tile) = 0;
                    }
                }
            }
        }
        let _ = FOG_DARK;
    }

    fn spell_known(&self, player: u8, bit: u8) -> bool {
        // SAFETY: the game's per-player u32 of researched spells.
        let known = unsafe {
            core::ptr::read_unaligned((self.a.learned + usize::from(player & 15) * 4) as *const u32)
        };
        known & (1 << (bit & 31)) != 0
    }

    fn spell_cost(&self, order: u8) -> u8 {
        // SAFETY: the game's table of a u16 for each order id.
        let cost = unsafe {
            core::ptr::read_unaligned((self.a.spell_cost + usize::from(order) * 2) as *const u16)
        };
        cost.min(255) as u8
    }

    fn set_allowed(&mut self, player: u8, what: Allow, id: u8, allow: bool) {
        match what {
            Allow::Unit => self.set_bit(self.a.allowed[0], player, id, allow),
            Allow::Upgrade => self.set_bit(self.a.allowed[1], player, id, allow),
            // A spell the player may use is one it has: allowed and researched go together.
            Allow::Spell => {
                self.set_bit(self.a.allowed[2], player, id, allow);
                self.set_bit(self.a.learned, player, id, allow);
            }
        }
    }

    fn transform(&mut self, slot: u16, kind: u8) -> bool {
        let Some(record) = self.record(slot) else {
            return false;
        };
        if kind >= UNIT_KINDS {
            return false;
        }
        // SAFETY: the unit's record and the game's type tables, on the main thread.
        let (state, from) = unsafe {
            (
                core::ptr::read_unaligned((record + UNIT_STATE) as *const u16),
                core::ptr::read_volatile((record + UNIT_KIND) as *const u8),
            )
        };
        let class = |kind: u8| unsafe {
            core::ptr::read_volatile((self.a.kind_class + usize::from(kind)) as *const u8)
        };
        // The game's routine is the one research uses to turn every archer into a ranger: it is
        // for a man that becomes another man that moves the same way.
        let fixed = |kind: u8| {
            let flags = self.kind_flags(kind);
            flags & KIND_BUILDING != 0 || flags & KIND_MOBILE == 0
        };
        // A building becomes another building of the same footprint (a town hall to a keep) when it
        // is finished and not a resource; a man becomes a man that moves the same way.
        let building = |kind: u8| {
            let flags = self.kind_flags(kind);
            flags & KIND_BUILDING != 0 && flags & KIND_ON_RESOURCE == 0
        };
        let same_size = |a: u8, b: u8| unsafe {
            core::ptr::read_unaligned((self.a.footprint + usize::from(a) * 4) as *const u32)
                == core::ptr::read_unaligned((self.a.footprint + usize::from(b) * 4) as *const u32)
        };
        if from >= UNIT_KINDS || state & STATE_GONE != 0 {
            return false;
        }
        if building(from) || building(kind) {
            if !(building(from) && building(kind) && from != kind && state & STATE_FINISHED != 0 && state & STATE_NO_ORDERS == 0 && same_size(from, kind)) {
                return false;
            }
        } else if state & STATE_NO_ORDERS != 0 || fixed(from) || fixed(kind) || class(from) != class(kind) {
            return false;
        }
        // As the game does it: out of the count tables as the old type, the type changed, back
        // in as the new one, and drawn again.
        // SAFETY: the game's three routines on a living unit's record, on the main thread inside
        // the step.
        unsafe {
            core::mem::transmute::<usize, TileFn>(self.a.tables_remove)(record as *mut c_void);
            core::mem::transmute::<usize, RetypeFn>(self.a.retype)(
                record as *mut c_void,
                u32::from(kind),
            );
            core::mem::transmute::<usize, TileFn>(self.a.tables_add)(record as *mut c_void);
            let draw = (record + UNIT_DRAW) as *mut u8;
            core::ptr::write_volatile(draw, core::ptr::read_volatile(draw) | DRAW_AGAIN);
        }
        true
    }

    fn resource_left(&self, slot: u16) -> u32 {
        match self.record(slot) {
            // SAFETY: a u16 of a living unit's record.
            Some(record) => unsafe {
                u32::from(core::ptr::read_unaligned(
                    (record + UNIT_LOADS) as *const u16,
                )) * LOAD
            },
            None => 0,
        }
    }

    fn set_resource_left(&mut self, slot: u16, amount: u32) {
        let Some(record) = self.record(slot) else {
            return;
        };
        let loads = (amount / LOAD).min(u32::from(u16::MAX)) as u16;
        if loads == 0 {
            // The game destroys a mine when a worker takes its last load; a count of 0 left
            // standing would never run out.
            self.kill(slot);
            return;
        }
        // SAFETY: a u16 of a living unit's record, on the main thread inside the step.
        unsafe { core::ptr::write_unaligned((record + UNIT_LOADS) as *mut u16, loads) };
    }

    fn invincible(&self, slot: u16) -> bool {
        let Some(unit) = self.read_unit(slot) else {
            return false;
        };
        INVINCIBLE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&(slot, unit.serial))
    }

    fn set_invincible(&mut self, slot: u16, on: bool) {
        let Some(unit) = self.read_unit(slot) else {
            return;
        };
        let mut list = INVINCIBLE.lock().unwrap_or_else(|e| e.into_inner());
        // A slot is used again after its unit dies: an entry for an earlier unit goes.
        list.retain(|&(s, _)| s != slot);
        if on {
            list.push((slot, unit.serial));
        }
        INVINCIBLE_COUNT.store(list.len(), Ordering::Release);
    }

    fn timer(&mut self, ticks: Option<u32>) {
        show_timer(ticks);
    }

    fn center_view(&mut self, player: u8, x: u8, y: u8) {
        if player != self.local {
            return;
        }
        // SAFETY: the game's camera and view size, written on the main thread inside the step as the
        // control group bar does; the game's own clamp keeps the view on the map. The camera is local
        // to this machine and takes no part in the simulation.
        unsafe {
            let w = i32::from(core::ptr::read_unaligned(self.a.view_w as *const u16));
            let h = i32::from(core::ptr::read_unaligned(self.a.view_h as *const u16));
            core::ptr::write_unaligned(self.a.camera as *mut i32, i32::from(x) * 32 + 16 - w / 2);
            core::ptr::write_unaligned((self.a.camera + 4) as *mut i32, i32::from(y) * 32 + 16 - h / 2);
            core::mem::transmute::<usize, unsafe extern "C" fn()>(self.a.clamp_camera)();
        }
    }

    fn ping(&mut self, player: u8, x: u8, y: u8) {
        if player != self.local {
            return;
        }
        let host = HOST.load(Ordering::Acquire);
        if host.is_null() {
            return;
        }
        // SAFETY: the host table, valid while the plugin is loaded.
        let host = unsafe { &*host };
        if host.struct_size >= W2R_HOST_CUES_SIZE {
            unsafe { (host.minimap_ping)(host.token, u32::from(x), u32::from(y)) };
        }
    }

    fn play_sound(&mut self, player: u8, name: &str) {
        if player != self.local {
            return;
        }
        let host = HOST.load(Ordering::Acquire);
        if host.is_null() {
            return;
        }
        let host = unsafe { &*host };
        if host.struct_size >= W2R_HOST_CUES_SIZE {
            let status = unsafe { (host.sound_play)(host.token, s(name)) };
            if status != W2R_OK {
                log(host, W2R_LOG_WARN, &format!("sound {name:?} not played ({status})"));
            }
        }
    }

    fn objectives(&mut self, player: u8, lines: &[String]) {
        // Local, like a text: only on the machine whose local player they are for.
        if player == self.local {
            show_objectives(lines);
        }
    }

    fn objectives_full(&mut self, player: u8, lines: &[String]) {
        if player == self.local {
            set_objectives_dialog(lines);
        }
    }

    fn set_paused(&mut self, on: bool) {
        let host = HOST.load(Ordering::Acquire);
        if !host.is_null() {
            // SAFETY: the host table, valid while the plugin is loaded.
            log(unsafe { &*host }, W2R_LOG_INFO, if on { "game paused by a trigger" } else { "game resumed by a trigger" });
        }
        // SAFETY: what the game's own pause and resume handlers do to the flag, the post effect (the grey
        // picture) and the buttons, without their message and without spending a player's pause. Every
        // machine runs this at the same step, as every machine runs the game's command at the same turn.
        unsafe {
            let flags = self.a.pause_flags as *mut u8;
            if (core::ptr::read_volatile(flags) & 1 != 0) == on {
                return;
            }
            let now = core::ptr::read_volatile(flags);
            core::ptr::write_volatile(flags, if on { now | 1 } else { now & 0xfe });
            core::ptr::write_volatile(self.a.redraw as *mut u8, 1);
            core::mem::transmute::<usize, unsafe extern "C" fn(i32)>(self.a.set_post_effect)(i32::from(on));
            core::mem::transmute::<usize, unsafe extern "C" fn()>(self.a.refresh_pause)();
        }
    }

    fn start_ai(&mut self, player: u8, script: u8) -> bool {
        if player >= 8 || script >= 128 {
            return false;
        }
        // SAFETY: the game's player tables and its loaded `ai.bin`, read and written on the main thread
        // inside the step. The state block is set up as the game's start-up routine sets it up for each
        // player, after being cleared: the waiting time 0, the instruction pointer at the script's
        // first instruction, the two lists, and the build-list limit 0xff. The per-tick runner takes it
        // from there on the next tick, for a computer player only.
        unsafe {
            if core::ptr::read_volatile((self.a.owner + usize::from(player)) as *const u8) != 1 {
                return false;
            }
            let bin = core::ptr::read_unaligned(self.a.ai_bin as *const usize);
            if bin == 0 {
                return false;
            }
            let record = usize::from(core::ptr::read_unaligned((bin + usize::from(script) * 2) as *const u16));
            if record == 0 || record < 0x100 {
                return false;
            }
            let block = self.a.ai_state + usize::from(player) * 0x30;
            core::ptr::write_bytes(block as *mut u8, 0, 0x30);
            let build = usize::from(core::ptr::read_unaligned((bin + record) as *const u16));
            let second = usize::from(core::ptr::read_unaligned((bin + record + 2) as *const u16));
            core::ptr::write_unaligned((block + 4) as *mut u32, (bin + record + 4) as u32);
            core::ptr::write_unaligned((block + 0x23) as *mut u32, (bin + build) as u32);
            core::ptr::write_unaligned((block + 0x27) as *mut u32, (bin + second) as u32);
            core::ptr::write_volatile((block + 0x22) as *mut u8, 0xff);
            core::ptr::write_volatile((self.a.ai_id + usize::from(player)) as *mut u8, script);
        }
        let host = HOST.load(Ordering::Acquire);
        if !host.is_null() {
            // SAFETY: the host table, valid while the plugin is loaded.
            log(unsafe { &*host }, W2R_LOG_INFO, &format!("AI script {script} started for player {}", player + 1));
        }
        true
    }

    fn clear_terrain(&mut self, what: Terrain, left: u8, top: u8, right: u8, bottom: u8) {
        let side = usize::from(self.map_side());
        let (left, top) = (usize::from(left), usize::from(top));
        let (right, bottom) = (usize::from(right).min(side), usize::from(bottom).min(side));
        if left >= right || top >= bottom {
            return;
        }
        // The game's own routines, a tile at a time: the ones a demolition runs for the tiles
        // around it. They redraw the tiles next to the cleared one and join the pathing regions.
        // SAFETY: the two per-tile maps, `side * side` u16 each, and the game's routines, on the
        // main thread inside the step.
        unsafe {
            let flags = core::ptr::read_unaligned(self.a.tile_flags as *const usize) as *const u16;
            let kinds = core::ptr::read_unaligned(self.a.tile_kind as *const usize) as *const u16;
            if flags.is_null() || kinds.is_null() {
                return;
            }
            if what == Terrain::Walls {
                let wall = core::mem::transmute::<usize, TileAtFn>(self.a.wall_damage);
                for y in top..bottom {
                    for x in left..right {
                        for _ in 0..WALL_STAGES {
                            if core::ptr::read_unaligned(flags.add(y * side + x)) & TILE_WALL == 0 {
                                break;
                            }
                            wall(x as i32, y as i32);
                        }
                    }
                }
                return;
            }
            let (routine, wanted): (usize, &[u16]) = match what {
                Terrain::Trees => (self.a.remove_tree, &[KIND_TREE, KIND_TREE_TAKEN]),
                _ => (self.a.remove_rock, &[KIND_ROCK]),
            };
            let remove = core::mem::transmute::<usize, TileAtFn>(routine);
            let kind_at = |x: usize, y: usize| core::ptr::read_unaligned(kinds.add(y * side + x));
            // The open ground next to a tile, if there is any: its pathing region.
            let region_by = |x: usize, y: usize| {
                for ny in y.saturating_sub(1)..(y + 2).min(side) {
                    for nx in x.saturating_sub(1)..(x + 2).min(side) {
                        let near = kind_at(nx, ny);
                        if near & KIND_REGION != 0 && near < KIND_MARKS {
                            return Some(near);
                        }
                    }
                }
                None
            };
            // A cleared tile takes the region of the open ground next to it, as it takes the
            // region the worker or the sapper stands in. So the tiles are cleared from the open
            // ground inwards: a pass clears the ones that have open ground by them, until a pass
            // finds none. What is left then has no open ground anywhere around it: one tile of it
            // gets the region the game's wall remover falls back to, and the passes go on.
            let width = right - left;
            let mut tried = vec![false; width * (bottom - top)];
            loop {
                let mut cleared = false;
                let mut stranded = None;
                for y in top..bottom {
                    for x in left..right {
                        let mark = (y - top) * width + (x - left);
                        if tried[mark] || !wanted.contains(&kind_at(x, y)) {
                            continue;
                        }
                        let Some(region) = region_by(x, y) else {
                            stranded.get_or_insert((x, y, mark));
                            continue;
                        };
                        tried[mark] = true;
                        cleared = true;
                        core::ptr::write_unaligned(self.a.fill_region as *mut u16, region);
                        remove(x as i32, y as i32);
                    }
                }
                if cleared {
                    continue;
                }
                let Some((x, y, mark)) = stranded else {
                    break;
                };
                tried[mark] = true;
                core::ptr::write_unaligned(self.a.fill_region as *mut u16, KIND_REGION);
                remove(x as i32, y as i32);
            }
        }
    }
}

/// The game's pace in steps a second, measured about once a second from the clock. It is used
/// only to show the countdown, which is not game state.
fn pace(step: u32) -> f32 {
    let mut pace = PACE.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    match *pace {
        Some((then, at, rate)) if step > at => {
            let seconds = now.duration_since(then).as_secs_f32();
            if seconds >= 1.0 {
                // A pause shows as a very slow second: keep the pace from before it.
                let measured = (step - at) as f32 / seconds;
                let rate = if measured >= 5.0 { measured } else { rate };
                *pace = Some((now, step, rate));
                rate
            } else {
                rate
            }
        }
        _ => {
            *pace = Some((now, step, DEFAULT_PACE));
            DEFAULT_PACE
        }
    }
}

/// LDR-07: the countdown as `m:ss` at the top of the screen, or no line for `None`. The time is
/// what is left at the pace the game is running at.
fn show_timer(ticks: Option<u32>) {
    let Some(host) = host() else { return };
    if host.struct_size < W2R_HOST_HUD_TEXT_SIZE {
        return;
    }
    let text = match ticks {
        None => String::new(),
        Some(ticks) => {
            let rate = PACE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map_or(DEFAULT_PACE, |(_, _, rate)| rate);
            let seconds = (ticks as f32 / rate.max(1.0)).ceil() as u32;
            format!("{}:{:02}", seconds / 60, seconds % 60)
        }
    };
    let mut shown = TIMER_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if *shown != text {
        unsafe { (host.hud_text_set)(host.token, s(TIMER_KEY), s(&text), W2R_HUD_TOP_CENTER) };
        *shown = text;
    }
}

/// `act.objectives`: the lines in the top-left corner of the HUD, below the resource bar, in
/// order; none removes them. Each is set again, removed first, so the host keeps them in order.
fn show_objectives(lines: &[String]) {
    let Some(host) = host() else { return };
    if host.struct_size < W2R_HOST_HUD_TEXT_SIZE {
        return;
    }
    for key in OBJECTIVE_KEYS {
        unsafe { (host.hud_text_set)(host.token, s(key), s(""), W2R_HUD_TOP_LEFT) };
    }
    for (key, line) in OBJECTIVE_KEYS.iter().zip(lines) {
        let dashed = crate::doc::hud_line(line);
        unsafe { (host.hud_text_set)(host.token, s(key), s(&dashed), W2R_HUD_TOP_LEFT) };
    }
}

/// The game's Objectives dialog: the whole list, up to 8 lines; none gives the game's own text back. An
/// older host has no call for it and keeps the HUD lines only.
fn set_objectives_dialog(lines: &[String]) {
    let Some(host) = host() else { return };
    if host.struct_size < W2R_HOST_INSPECTOR_SIZE {
        return;
    }
    let status = unsafe { (host.objectives_set)(host.token, s(&lines.join("\n"))) };
    if status != W2R_OK {
        log(host, W2R_LOG_WARN, &format!("objectives not set ({status})"));
    }
}

/// In place of the game's `ApplyDamage(attacker, target, damage)`: damage to an invincible unit
/// is dropped.
unsafe extern "C" fn damage_detour(attacker: *mut c_void, target: *mut c_void, damage: u32) {
    if INVINCIBLE_COUNT.load(Ordering::Acquire) != 0 && !target.is_null() {
        if let Some(a) = addresses() {
            let live = Live {
                a,
                local: u8::MAX,
                results: Vec::new(),
            };
            if let Some(slot) = live.slot_of(target) {
                // SAFETY: a record inside the game's unit array.
                let serial = unsafe {
                    core::ptr::read_unaligned((target as usize + UNIT_SERIAL) as *const u32)
                };
                let list = INVINCIBLE.lock().unwrap_or_else(|e| e.into_inner());
                if list.contains(&(slot, serial)) {
                    return;
                }
            }
        }
    }
    let original = DAMAGE_ORIGINAL.load(Ordering::Acquire);
    if !original.is_null() {
        // SAFETY: the trampoline to the game's function, with the arguments it was called with.
        unsafe {
            core::mem::transmute::<*mut c_void, DamageFn>(original)(attacker, target, damage)
        };
    }
}

/// Hooks the game's damage routine for a document that asks for invincible units.
fn hook_damage(host: &W2rHost) -> bool {
    if DAMAGE_HOOK.load(Ordering::Acquire) != 0 {
        return true;
    }
    let mut original: *mut c_void = core::ptr::null_mut();
    let mut hook: W2rHandle = 0;
    let status = unsafe {
        (host.hook_install)(
            host.token,
            DAMAGE_SYMBOL.load(Ordering::Acquire),
            damage_detour as *mut c_void,
            &mut original,
            &mut hook,
        )
    };
    if status != W2R_OK {
        log(
            host,
            W2R_LOG_ERROR,
            &format!("cannot make units invincible ({status})"),
        );
        return false;
    }
    DAMAGE_ORIGINAL.store(original, Ordering::Release);
    DAMAGE_HOOK.store(hook, Ordering::Release);
    true
}

/// Takes the damage hook out and forgets the invincible units.
fn unhook_damage() {
    INVINCIBLE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    INVINCIBLE_COUNT.store(0, Ordering::Release);
    let hook = DAMAGE_HOOK.swap(0, Ordering::AcqRel);
    if let (Some(host), true) = (host(), hook != 0) {
        unsafe { (host.hook_remove)(host.token, hook) };
    }
}

/// Drops the engine and undoes what it had changed in the game.
fn drop_engine(slot: &mut Option<Engine>) -> Option<Engine> {
    let engine = slot.take();
    if engine.is_some() {
        INSPECTING.store(false, Ordering::Release);
        if let Some(a) = addresses() {
            a.rules_back();
        }
        unhook_damage();
        show_timer(None);
        show_objectives(&[]);
        set_objectives_dialog(&[]);
        if let Some(host) = host() {
            briefing_music(host, None);
        }
        *PACE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    engine
}

fn on_section(host: &W2rHost, section: &W2rEvtMapSection) {
    // `data` is valid only during this call; the parser copies what it keeps.
    let body = unsafe { core::slice::from_raw_parts(section.data, section.len as usize) };
    let placed = placed_units(section);
    let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    drop_engine(&mut slot);
    match doc::parse_section(body) {
        Ok(document) => {
            log(
                host,
                W2R_LOG_INFO,
                &format!(
                    "map accepted: {} triggers, a cycle every {} steps, the game's own victory rules {}",
                    document.triggers.len(),
                    document.cycle_ticks,
                    if document.rules_off { "off" } else { "kept" }
                ),
            );
            // UV-03: a placed unit that the map does not have.
            if let Some(i) = document.unit_vars.iter().position(|v| {
                v.placed
                    .is_some_and(|entry| usize::from(entry) >= placed.len())
            }) {
                MAP_UP.store(false, Ordering::Release);
                let at = format!("/unitVars/{i}/placed");
                log(
                    host,
                    W2R_LOG_WARN,
                    &format!("map refused: bad_value at {at:?}"),
                );
                unsafe { (host.map_load_fail)(host.token, s("bad_value"), s(&at)) };
                return;
            }
            *PLACED.lock().unwrap_or_else(|e| e.into_inner()) = placed;
            if document.features & doc::FEATURE_INVINCIBLE != 0 && !hook_damage(host) {
                MAP_UP.store(false, Ordering::Release);
                unsafe { (host.map_load_fail)(host.token, s("unsupported"), s("/requires")) };
                return;
            }
            let engine = Engine::new(document);
            // BRF-02: the map's own briefing, before the first step.
            if let Some(words) = engine.opening_briefing() {
                // The objectives are the match's too, shown or not (a networked match shows no briefing).
                set_objectives(&words);
                show_briefing(&words);
            }
            *slot = Some(engine);
            MAP_UP.store(true, Ordering::Release);
        }
        Err(fault) => {
            MAP_UP.store(false, Ordering::Release);
            log(
                host,
                W2R_LOG_WARN,
                &format!("map refused: {} at {:?}", fault.code, fault.pointer),
            );
            unsafe { (host.map_load_fail)(host.token, s(fault.code), s(&fault.pointer)) };
        }
    }
}

/// The briefing's objectives become the match's Objectives list (the dialog and the top left of the
/// screen), in place of "Destroy your enemies". A briefing with none leaves the list as it is.
fn set_objectives(words: &BriefingWords) {
    let Some(host) = (unsafe { HOST.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    if host.struct_size >= W2R_HOST_OBJECTIVES_SIZE && !words.objectives.is_empty() {
        let list = words.objectives.join("\n");
        let status = unsafe { (host.objectives_set)(host.token, s(&list)) };
        if status != W2R_OK {
            log(host, W2R_LOG_WARN, &format!("objectives not set ({status})"));
        }
    }
}

/// BRF-02: asks the host to show a briefing and hold the game until the player continues. The host
/// shows nothing in a networked match or over a recording, and an older host has no briefing; the
/// game goes on either way.
fn show_briefing(words: &BriefingWords) {
    let Some(host) = (unsafe { HOST.load(Ordering::Acquire).as_ref() }) else {
        return;
    };
    if host.struct_size >= W2R_HOST_BRIEFING_SIZE && !words.text.is_empty() {
        let list = words.objectives.join("\n");
        unsafe { (host.briefing_objectives_set)(host.token, s(&list)) };
        briefing_music(host, words.music);
        unsafe { (host.briefing_show)(host.token, s(&words.title), s(&words.text), u32::from(words.background)) };
    }
}

/// The song the host's briefing screen plays (its briefing context, both races): `song`, or the
/// game's own war room song again for `None`. Only this machine hears it.
fn briefing_music(host: &W2rHost, song: Option<&str>) {
    if host.struct_size < W2R_HOST_MUSIC_SIZE {
        return;
    }
    match song {
        Some(song) => {
            let songs = [s(song)];
            let status = unsafe {
                (host.music_set_context)(host.token, W2R_MUSIC_CTX_BRIEFING, W2R_MUSIC_SIDE_OWN, songs.as_ptr(), 1)
            };
            if status != W2R_OK {
                log(host, W2R_LOG_WARN, &format!("briefing music {song:?} not set: status {status}"));
            }
            BRIEFING_MUSIC.store(true, Ordering::Release);
        }
        None => {
            if BRIEFING_MUSIC.swap(false, Ordering::AcqRel) {
                unsafe {
                    (host.music_set_context)(host.token, W2R_MUSIC_CTX_BRIEFING, W2R_MUSIC_SIDE_OWN, core::ptr::null(), 0)
                };
            }
        }
    }
}

/// The entries of the map's `UNIT` section, from the map file the host hands over with ours.
/// None from a host that does not hand the file over.
fn placed_units(section: &W2rEvtMapSection) -> Vec<(u16, u16, u8, u8)> {
    let has_map = section.struct_size as usize >= core::mem::size_of::<W2rEvtMapSection>();
    if !has_map || section.map.is_null() {
        return Vec::new();
    }
    // SAFETY: the whole map file, valid during the callback.
    let map = unsafe { core::slice::from_raw_parts(section.map, section.map_len as usize) };
    let mut at = 0;
    while let Some(head) = map.get(at..at + 8) {
        let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let Some(body) = map.get(at + 8..(at + 8).saturating_add(len)) else {
            break;
        };
        if &head[..4] == b"UNIT" {
            return body
                .chunks_exact(8)
                .map(|u| {
                    (
                        u16::from_le_bytes([u[0], u[1]]),
                        u16::from_le_bytes([u[2], u[3]]),
                        u[4],
                        u[5],
                    )
                })
                .collect();
        }
        at += 8 + len;
    }
    Vec::new()
}

/// Steps between two reports to the loader's developer inspector.
const INSPECT_EVERY: u64 = 5;

/// The inspector is open: the locations are outlined on the map.
static INSPECTING: AtomicBool = AtomicBool::new(false);

/// A location's outline and name, as `r | g << 8 | b << 16 | a << 24`.
const OUTLINE: u32 = u32::from_le_bytes([230, 190, 90, 120]);
/// World pixels in a tile.
const TILE: f32 = 32.0;

/// Draws the locations over the map view, every frame, while the inspector is open.
unsafe extern "C" fn draw_locations(overlay: *const W2rOverlay) {
    if !INSPECTING.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: the host's table, valid for this call.
    let Some(o) = (unsafe { overlay.as_ref() }) else { return };
    let Ok(mut slot) = ENGINE.try_lock() else { return };
    let Some(engine) = slot.as_mut() else { return };
    clicked(engine);
    if !OUTLINES.load(Ordering::Acquire) {
        return;
    }
    for (name, [left, top, right, bottom]) in engine.outlines() {
        let r = W2rRect { x: left as f32 * TILE, y: top as f32 * TILE, w: (right - left) as f32 * TILE, h: (bottom - top) as f32 * TILE };
        let view = &o.view;
        if r.x > view.x + view.w || r.x + r.w < view.x || r.y > view.y + view.h || r.y + r.h < view.y {
            continue;
        }
        unsafe { (o.outline)(o.ctx, &r, OUTLINE, 1.0) };
        // The name may be wider than a small location, so its box is not the location's.
        let width = unsafe { (o.measure)(o.ctx, s(name), 0) };
        let at = W2rRect { x: r.x + 4.0, y: r.y + 4.0, w: width + 4.0, h: 20.0 };
        unsafe { (o.label)(o.ctx, &at, s(name), W2R_ALIGN_LEFT, OUTLINE) };
    }
}

/// Tells the loader's developer mode what the triggers are doing, when it asks to hear.
fn inspect(host: &W2rHost, engine: &Engine, game: &Live, step: &W2rEvtSimStep) {
    // A step run while paused is one the map maker asked for: report it at once.
    // SAFETY: the game's pause byte, on its main thread.
    let paused = unsafe { core::ptr::read_volatile(game.a.pause_flags as *const u8) } & 1 != 0;
    if host.struct_size < W2R_HOST_INSPECTOR_SIZE || !(paused || u64::from(step.step) % INSPECT_EVERY == 1) {
        return;
    }
    // An empty report first: nothing is built while nobody is looking.
    let looking = unsafe { (host.inspector_set)(host.token, s("")) } == W2R_OK;
    INSPECTING.store(looking, Ordering::Release);
    if !looking {
        return;
    }
    send(host, engine, game, step.local_player);
}

/// What the clickable lines of the last report do, by line number.
static LINES: Mutex<Vec<(usize, Option<Control>)>> = Mutex::new(Vec::new());
/// The locations are drawn while the inspector is open; its first line turns them off.
static OUTLINES: AtomicBool = AtomicBool::new(true);
/// The player the last report was made for.
static PLAYER: AtomicUsize = AtomicUsize::new(0);

fn send(host: &W2rHost, engine: &Engine, game: &Live, player: u8) {
    PLAYER.store(usize::from(player), Ordering::Release);
    let (lines, controls) = engine.inspect_controls(game, player);
    // The plugin's own line comes first; the engine's are numbered after it.
    let shown = if OUTLINES.load(Ordering::Acquire) { "on" } else { "off" };
    let mut text = format!("> Location outlines: {shown}\n");
    for line in lines {
        if text.len() + line.len() + 1 > W2R_MAX_INSPECTOR_BYTES as usize {
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    let mut clicks = vec![(0, None)];
    clicks.extend(controls.into_iter().map(|(at, c)| (at + 1, Some(c))));
    *LINES.lock().unwrap_or_else(|e| e.into_inner()) = clicks;
    unsafe { (host.inspector_set)(host.token, s(&text)) };
}

/// Applies a click that is waiting, and reports again so it shows while the game is paused.
fn clicked(engine: &mut Engine) {
    let Some(host) = host() else { return };
    let (mut line, mut back) = (0u32, 0u32);
    if host.struct_size < W2R_HOST_INSPECTOR_SIZE || unsafe { (host.inspector_click)(host.token, &mut line, &mut back) } != W2R_OK {
        return;
    }
    let found = LINES.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(at, _)| *at == line as usize).map(|(_, c)| *c);
    let (Some(control), Some(a)) = (found, addresses()) else { return };
    let player = PLAYER.load(Ordering::Acquire) as u8;
    match control {
        Some(control) => engine.control(control, player, back != 0),
        None => {
            OUTLINES.fetch_xor(true, Ordering::AcqRel);
        }
    }
    let game = Live { a, local: player, results: Vec::new() };
    send(host, engine, &game, player);
}

fn on_step(host: &W2rHost, step: &W2rEvtSimStep) {
    let Some(a) = addresses() else { return };
    let results = {
        let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        if step.step == 1 {
            // A started engine at step 1 is the last match's: this map has no triggers.
            if slot.as_ref().is_some_and(Engine::started) {
                drop_engine(&mut slot);
            }
            MAP_UP.store(slot.is_some(), Ordering::Release);
        }
        let Some(engine) = slot.as_mut() else { return };
        if engine.rules_off() {
            a.rules_off();
        }
        let first = !engine.started();
        let fired = engine.fired;
        if engine.features() & doc::FEATURE_TIMER != 0 {
            pace(step.step);
        }
        let mut game = Live {
            a,
            local: step.local_player,
            results: Vec::new(),
        };
        engine.on_step(&mut game, 1);
        inspect(host, engine, &game, step);
        if first {
            log(
                host,
                W2R_LOG_INFO,
                &format!(
                    "triggers started: copies for players 1 to 8: {:?}",
                    engine.copies()
                ),
            );
        }
        // One line the first time anything runs, so a log shows the engine is alive.
        if fired == 0 && engine.fired > 0 {
            log(
                host,
                W2R_LOG_INFO,
                &format!(
                    "first trigger ran at step {} (cycle {})",
                    step.step, engine.cycles
                ),
            );
        }
        game.results
    };
    // The engine's lock is released: the game's routines below may send events back to us.
    for &(player, victory) in &results {
        let word = if victory { "victory" } else { "defeat" };
        log(
            host,
            W2R_LOG_INFO,
            &format!("step {}: {word} for player {}", step.step, player + 1),
        );
    }
    // The result bytes are game state, the same on every machine. Which machine shows the box
    // is local: the one whose player it is.
    if let Some(&(_, victory)) = results
        .iter()
        .find(|(player, _)| *player == step.local_player)
    {
        let routine = if victory {
            a.mission_won
        } else {
            a.mission_lost
        };
        // SAFETY: the game's own `void()` routines that end the local player's match, called on
        // the main thread from inside the game's step.
        unsafe { core::mem::transmute::<usize, VoidFn>(routine)() };
    }
}

/// In place of the game's `GlobalSaveRecordMission(global_save, mission)`: a win on a trigger map
/// is not a campaign mission finished.
unsafe extern "thiscall" fn record_detour(global_save: *mut c_void, mission: u32) {
    if MAP_UP.load(Ordering::Acquire) {
        if let Some(host) = host() {
            log(
                host,
                W2R_LOG_INFO,
                "a win on a trigger map: campaign progress left as it was",
            );
        }
        return;
    }
    let original = RECORD_ORIGINAL.load(Ordering::Acquire);
    if !original.is_null() {
        // SAFETY: the trampoline to the game's function, with the arguments it was called with.
        unsafe { core::mem::transmute::<*mut c_void, RecordFn>(original)(global_save, mission) };
    }
}

unsafe extern "C" fn on_event(event: *const W2rEvent) {
    let (Some(event), Some(host)) = (unsafe { event.as_ref() }, host()) else {
        return;
    };
    match event.id {
        W2R_EVT_MAP_SECTION => {
            if let Some(section) = unsafe { event.payload.cast::<W2rEvtMapSection>().as_ref() } {
                on_section(host, section);
            }
        }
        W2R_EVT_SIM_STEP => {
            if let Some(step) = unsafe { event.payload.cast::<W2rEvtSimStep>().as_ref() } {
                on_step(host, step);
            }
        }
        W2R_EVT_MATCH_START => {
            // The section of a new match arrives before its start, and that engine has not started.
            let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(Engine::started) {
                drop_engine(&mut slot);
            }
        }
        W2R_EVT_MATCH_END => {
            // `MAP_UP` stays: the game may record the win after this event.
            let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(engine) = drop_engine(&mut slot) {
                log(
                    host,
                    W2R_LOG_INFO,
                    &format!(
                        "match over: {} cycles, {} trigger runs",
                        engine.cycles, engine.fired
                    ),
                );
            }
        }
        _ => {}
    }
}

unsafe extern "C" fn on_load(host: *const W2rHost) -> W2rStatus {
    let Some(h) = (unsafe { host.as_ref() }) else {
        return W2R_E_INVALID;
    };
    // The map section and step events and `map_load_fail` came with ABI 1.11.0.
    if h.struct_size < W2R_HOST_MAP_SECTIONS_SIZE {
        return W2R_E_UNSUPPORTED;
    }
    HOST.store(host.cast_mut(), Ordering::Release);
    if h.struct_size >= W2R_HOST_INSPECTOR_SIZE {
        unsafe { (h.overlay_draw_register)(h.token, Some(draw_locations)) };
    }
    let found = Addresses::find(h).and_then(|a| {
        let (record, _) = lookup(h, "GlobalSaveRecordMission")?;
        let (damage, _) = lookup(h, "ApplyDamage")?;
        Ok((a, record, damage))
    });
    let (a, record) = match found {
        Ok((a, record, damage)) => {
            DAMAGE_SYMBOL.store(damage, Ordering::Release);
            (a, record)
        }
        Err(why) => {
            log(
                h,
                W2R_LOG_ERROR,
                &format!("cannot run on this game build: {why}"),
            );
            return W2R_E_UNSUPPORTED;
        }
    };
    *GAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(a);
    let mut original: *mut c_void = core::ptr::null_mut();
    let mut hook: W2rHandle = 0;
    let status = unsafe {
        (h.hook_install)(
            h.token,
            record,
            record_detour as *mut c_void,
            &mut original,
            &mut hook,
        )
    };
    if status != W2R_OK {
        log(
            h,
            W2R_LOG_ERROR,
            &format!("cannot guard campaign progress ({status})"),
        );
        return status;
    }
    RECORD_ORIGINAL.store(original, Ordering::Release);
    RECORD_HOOK.store(hook, Ordering::Release);
    for event in [
        W2R_EVT_MAP_SECTION,
        W2R_EVT_SIM_STEP,
        W2R_EVT_MATCH_START,
        W2R_EVT_MATCH_END,
    ] {
        let status = unsafe { (h.subscribe)(h.token, event) };
        if status != W2R_OK {
            return status;
        }
    }
    W2R_OK
}

unsafe extern "C" fn on_unload() {
    drop_engine(&mut ENGINE.lock().unwrap_or_else(|e| e.into_inner()));
    MAP_UP.store(false, Ordering::Release);
    let hook = RECORD_HOOK.swap(0, Ordering::AcqRel);
    if let (Some(host), true) = (host(), hook != 0) {
        unsafe { (host.hook_remove)(host.token, hook) };
    }
}

static TABLE: W2rPlugin = W2rPlugin {
    struct_size: W2R_PLUGIN_V1_SIZE,
    on_load: Some(on_load),
    on_event: Some(on_event),
    on_ui: None,
    on_unload: Some(on_unload),
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn w2r_plugin_main(_host: *const W2rHost) -> *const W2rPlugin {
    &TABLE
}
