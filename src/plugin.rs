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
//! Game values are found by symbol name (LDR-04); this file holds no addresses. All of it runs on
//! the game's main thread.

use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

use w2r_abi::*;

use crate::doc;
use crate::engine::{Engine, Game, Unit, UnitKind};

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

/// `PlayerMatchResult` values.
const RESULT_DEFEAT: u8 = 2;
const RESULT_VICTORY: u8 = 3;

type VoidFn = unsafe extern "C" fn();
type KillFn = unsafe extern "C" fn(*mut c_void);
type CreateFn = unsafe extern "C" fn(u32, u32, u32, u32) -> *mut c_void;
type PlaceFn = unsafe extern "C" fn(u32, u32, u32, u32, *const c_void) -> *mut c_void;

/// The game's unit record: its size and the fields read here.
const UNIT_SIZE: usize = 0x98;
const UNIT_TILE_X: usize = 0x18;
const UNIT_TILE_Y: usize = 0x1a;
const UNIT_STATE: usize = 0x1e;
const UNIT_KIND: usize = 0x27;
const UNIT_MOVE_CLASS: usize = 0x2a;
const UNIT_OWNER: usize = 0x2c;
/// State bits: any of the low three means free, dying or dead.
const STATE_GONE: u16 = 7;
const STATE_INSIDE: u16 = 8;
const STATE_FINISHED: u16 = 0x80;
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
const KIND_ON_RESOURCE: u32 = 0x800;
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

/// The game for one step of the engine: the addresses, and the results the engine gave.
struct Live {
    a: Addresses,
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
    fn create_building(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> bool {
        let side = i32::from(self.map_side());
        let create: CreateFn = unsafe { core::mem::transmute(self.a.create) };
        // SAFETY: a u16 of the game, read and written on the main thread inside the step.
        let before = unsafe { core::ptr::read_unaligned(self.a.setup as *const u16) };
        unsafe { core::ptr::write_unaligned(self.a.setup as *mut u16, 1) };
        let mut made = false;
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
                        made = true;
                        break 'search;
                    }
                }
            }
        }
        unsafe { core::ptr::write_unaligned(self.a.setup as *mut u16, before) };
        made
    }
}

impl Game for Live {
    fn units(&self, each: &mut dyn FnMut(&Unit)) {
        let (base, count) = self.unit_array();
        for slot in 0..count {
            let record = base + slot * UNIT_SIZE;
            // SAFETY: a record inside the game's unit array.
            let (state, kind, class, owner, x, y) = unsafe {
                (
                    core::ptr::read_unaligned((record + UNIT_STATE) as *const u16),
                    core::ptr::read_volatile((record + UNIT_KIND) as *const u8),
                    core::ptr::read_volatile((record + UNIT_MOVE_CLASS) as *const u8),
                    core::ptr::read_volatile((record + UNIT_OWNER) as *const u8),
                    core::ptr::read_unaligned((record + UNIT_TILE_X) as *const i16),
                    core::ptr::read_unaligned((record + UNIT_TILE_Y) as *const i16),
                )
            };
            if state & STATE_GONE != 0 {
                continue;
            }
            let layer = if self.kind_flags(kind) & KIND_BUILDING != 0 {
                doc::LAND
            } else {
                match class {
                    CLASS_AIR => doc::AIR,
                    CLASS_WATER | CLASS_SHORE => doc::SEA,
                    _ => doc::LAND,
                }
            };
            each(&Unit {
                slot: slot as u16,
                kind,
                owner,
                x: x.clamp(0, 255) as u8,
                y: y.clamp(0, 255) as u8,
                layer,
                finished: state & STATE_FINISHED != 0,
                inside: state & STATE_INSIDE != 0,
            });
        }
    }

    fn unit_kind(&self, kind: u8) -> UnitKind {
        if kind >= UNIT_KINDS {
            return UnitKind {
                width: 1,
                height: 1,
                building: false,
                worker: false,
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
        }
    }

    fn kill(&mut self, slot: u16) {
        let (base, count) = self.unit_array();
        if usize::from(slot) >= count {
            return;
        }
        let record = base + usize::from(slot) * UNIT_SIZE;
        // SAFETY: the game's own kill routine on a living unit's record, on the main thread
        // inside the step.
        unsafe { core::mem::transmute::<usize, KillFn>(self.a.kill)(record as *mut c_void) };
    }

    fn create(&mut self, x: u8, y: u8, kind: u8, owner: u8) -> bool {
        if kind >= UNIT_KINDS {
            return false;
        }
        let flags = self.kind_flags(kind);
        if flags & KIND_BUILDING != 0 {
            // A building that stands on a resource (an oil platform) is not made yet.
            return flags & KIND_ON_RESOURCE == 0 && self.create_building(x, y, kind, owner);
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
        !unit.is_null()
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
}

/// Drops the engine and undoes what it had changed in the game.
fn drop_engine(slot: &mut Option<Engine>) -> Option<Engine> {
    let engine = slot.take();
    if engine.is_some() {
        if let Some(a) = addresses() {
            a.rules_back();
        }
    }
    engine
}

fn on_section(host: &W2rHost, section: &W2rEvtMapSection) {
    // `data` is valid only during this call; the parser copies what it keeps.
    let body = unsafe { core::slice::from_raw_parts(section.data, section.len as usize) };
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
            *slot = Some(Engine::new(document));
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
        let mut game = Live {
            a,
            results: Vec::new(),
        };
        engine.on_step(&mut game, 1);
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
    let found = Addresses::find(h)
        .and_then(|a| lookup(h, "GlobalSaveRecordMission").map(|(record, _)| (a, record)));
    let (a, record) = match found {
        Ok(found) => found,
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
