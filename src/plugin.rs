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
//! Game values are found by symbol name (LDR-04); this file holds no addresses. All of it runs on
//! the game's main thread.

use core::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Mutex;

use w2r_abi::*;

use crate::doc;
use crate::engine::{Engine, Game};

static HOST: AtomicPtr<W2rHost> = AtomicPtr::new(core::ptr::null_mut());
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static GAME: Mutex<Option<Addresses>> = Mutex::new(None);

fn s(text: &str) -> W2rStr {
    W2rStr {
        ptr: text.as_ptr().cast(),
        len: text.len() as u32,
    }
}

fn log(host: &W2rHost, level: u32, text: &str) {
    unsafe { (host.log)(host.token, level, s(text)) };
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
}

impl Addresses {
    fn find(host: &W2rHost) -> Result<Self, String> {
        let get = |name: &str| -> Result<usize, String> {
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
            Ok(address)
        };
        Ok(Addresses {
            stores: [get("PlayerGold")?, get("PlayerLumber")?, get("PlayerOil")?],
            owner: get("PlayerOwner")?,
            result: get("PlayerMatchResult")?,
            seed: get("GameSeed")?,
        })
    }

    fn byte(&self, base: usize, player: u8) -> u8 {
        // SAFETY: the game's per-player byte arrays hold at least 8 players; `player` is 0 to 7.
        unsafe { core::ptr::read_volatile((base + usize::from(player)) as *const u8) }
    }
}

impl Game for Addresses {
    fn in_game(&self, player: u8) -> bool {
        self.byte(self.owner, player) <= 1 && self.byte(self.result, player) == 0
    }

    fn is_human(&self, player: u8) -> bool {
        self.byte(self.owner, player) == 0
    }

    fn resource(&self, player: u8, which: usize) -> u32 {
        // SAFETY: the game's per-player u32 arrays; `player` is 0 to 7 and `which` 0 to 2.
        unsafe {
            core::ptr::read_unaligned((self.stores[which] + usize::from(player) * 4) as *const u32)
        }
    }

    fn set_resource(&mut self, player: u8, which: usize, value: u32) {
        // SAFETY: as above; written on the main thread inside the game's step.
        unsafe {
            core::ptr::write_unaligned(
                (self.stores[which] + usize::from(player) * 4) as *mut u32,
                value,
            )
        }
    }

    fn seed(&self) -> u32 {
        // SAFETY: a u32 global of the game.
        unsafe { core::ptr::read_unaligned(self.seed as *const u32) }
    }
}

fn on_section(host: &W2rHost, section: &W2rEvtMapSection) {
    // `data` is valid only during this call; the parser copies what it keeps.
    let body = unsafe { core::slice::from_raw_parts(section.data, section.len as usize) };
    let mut engine = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    match doc::parse_section(body) {
        Ok(document) => {
            log(
                host,
                W2R_LOG_INFO,
                &format!(
                    "map accepted: {} triggers, a cycle every {} steps",
                    document.triggers.len(),
                    document.cycle_ticks
                ),
            );
            *engine = Some(Engine::new(document));
        }
        Err(fault) => {
            *engine = None;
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
    let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(engine) = slot.as_mut() else { return };
    // Step 1 again with a running engine: a new match began on a map without triggers.
    if step.step == 1 && engine.started() {
        *slot = None;
        return;
    }
    let Some(mut game) = *GAME.lock().unwrap_or_else(|e| e.into_inner()) else {
        return;
    };
    let first = !engine.started();
    let fired = engine.fired;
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
}

unsafe extern "C" fn on_event(event: *const W2rEvent) {
    let (Some(event), Some(host)) = (unsafe { event.as_ref() }, unsafe {
        HOST.load(Ordering::Acquire).as_ref()
    }) else {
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
                *slot = None;
            }
        }
        W2R_EVT_MATCH_END => {
            let mut slot = ENGINE.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(engine) = slot.take() {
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
    match Addresses::find(h) {
        Ok(found) => *GAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(found),
        Err(why) => {
            log(
                h,
                W2R_LOG_ERROR,
                &format!("cannot run on this game build: {why}"),
            );
            return W2R_E_UNSUPPORTED;
        }
    }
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

static TABLE: W2rPlugin = W2rPlugin {
    struct_size: W2R_PLUGIN_V1_SIZE,
    on_load: Some(on_load),
    on_event: Some(on_event),
    on_ui: None,
    on_unload: None,
};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn w2r_plugin_main(_host: *const W2rHost) -> *const W2rPlugin {
    &TABLE
}
