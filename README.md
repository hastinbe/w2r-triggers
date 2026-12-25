# w2r-triggers

Map triggers for Warcraft II: Remastered. A map carries its triggers in a `TRIG` section, and this
[W2R Mod Loader](https://github.com/hastinbe/w2r-sdk) plugin runs them: conditions checked in cycles,
actions run for each player that owns the trigger, as StarCraft does it.

The format and the rules are the map triggers spec in the SDK
([w2r-sdk pull request 1](https://github.com/hastinbe/w2r-sdk/pull/1), `docs/map-triggers.md`). The rule
names in the code comments (`RUN-02`, `VAR-04` and so on) are that document's.

## Status

An early version. It runs in single player and in multiplayer Arcade games, and has been tried in the game
(three copies in one match); saved games and replays are not done yet.

What a document may use today:

| | |
|---|---|
| Conditions | `cond.always`, `cond.never`, `cond.elapsed`, `cond.timer`, `cond.switch`, `cond.var`, `cond.accumulate`, `cond.mem`, `cond.command`, `cond.commandMost`, `cond.commandLeast`, `cond.kills`, `cond.score`, `cond.rank`, `cond.opponents`, `cond.allied`, `cond.unit.alive`, `cond.unit.in`, `cond.unit.type`, `cond.unit.owner`, `cond.unit.hp`, `cond.unit.mana`, `cond.unit.same` |
| Actions | `act.victory`, `act.defeat`, `act.preserve`, `act.wait`, `act.comment`, `act.text`, `act.switch`, `act.var`, `act.var.copy`, `act.resources`, `act.mem`, `act.timer`, `act.timer.pause`, `act.timer.resume`, `act.location`, `act.create`, `act.kill`, `act.remove`, `act.give`, `act.move`, `act.order`, `act.cast`, `act.hp`, `act.mana`, `act.invincible`, `act.mine`, `act.transform`, `act.uvar.set`, `act.uvar.copy`, `act.uvar.clear`, `act.alliance`, `act.vision`, `act.reveal`, `act.allow`, `act.terrain`, `act.ai`, `act.center`, `act.ping`, `act.sound`, `act.pause`, `act.score`, `act.objectives` |
| Players | `P1` to `P8`, `Current`, `All`, `Humans`, `Computers`, `Allies`, `Foes`; `Neutral` where units are counted, selected or given |
| Numbers | a number, `{"var": ...}` for a variable's value when the block runs, or in `act.var.copy` a memory value, a count, a unit's field or a random number |
| Units | a type id, `any`, `men`, `buildings`, `workers`; selections by player, type, location, `where` filters and count, or the unit a unit variable holds |
| Top level | `cycleTicks`, `gameRules`, `requires` (`timer`, `invincible`, `commandMost`, `terrain`, `aiScripts`, `cues`, `pause`, `score`, `objectives`, `music`), `locations`, `switches`, `vars`, `unitVars` (with `placed`) |

A section may be stored deflated (header flag bit 0, a zlib stream of the JSON). The size limit applies to the inflated JSON, so a small stored section cannot expand past it.

One block of the spec is refused when the map loads, with the code `unsupported` and a JSON
pointer to it, so a map never half-works: `act.ai`.

Briefings and the next scenario (core 2.320.0 and newer) are the loader's own screen, not the
game's campaign one: the document's `briefing` shows before the first step of a single-player
match, `act.briefing` shows one during it, and the match waits for Continue. The four backgrounds
only tint the panel. Nothing shows in a networked match or over a recording, and the game goes on
the same either way. `act.nextScenario` names a `.pud` in the folder of the current map; after a
win the next match starts with the setup the player chose, without touching campaign progress.

Variables and text, as this version does them:

- A number taken from a variable is brought into the range of what it is used for: 0 to 255 for a
  count, 0 and up for a game value, the variable's own range for `act.var` and `act.var.copy`.
- `act.text` shows on the game's message line of the player the trigger runs for. Lines stack as
  the game's own messages do; a newer text does not replace an older one.

Units, as this version does them:

- `cond.command` counts finished units only. At a location a unit counts when any tile of its
  footprint is inside and its layer is one of the location's; a unit inside a transport or a
  building is in no location. With no location (anywhere) such a unit counts too.
- An action's selection takes the first `count` selected units in unit-array order, finished or
  not. It leaves out a unit that is inside a transport or a building.
- `act.create` places men with the game's own routine for a trained unit: the free tile nearest the
  location's centre, within 12 tiles. A building is made finished on the nearest place where its
  whole footprint fits. Fewer are made when there is no room. An oil platform takes the place of the
  nearest oil patch (within 12 tiles of the location's centre) and keeps what was left in it; with no
  patch near, none is made.
- `act.remove` hides the unit and then uses the game's own kill: no body, no rubble, no sound.
- `act.move` puts a man on the free tile nearest the location's centre where its kind can stand,
  within 12 tiles, and it stops there. A building stays where it is.
- `act.order` gives the order as a player's order is given, after the same checks: nothing happens
  for a building, for an attack order to a unit that cannot attack, or for a unit inside something.
- `act.order` also takes `board` and `unload`, which the spec does not have. `board` takes a
  `target`, a unit variable holding a transport: land units of the transport's owner walk to it and
  get in, and the transport comes to meet them. It holds six. `unload` is the transport's Unload
  button: it puts everyone out where it is, so move it to the shore first.
- `act.give` uses the game's own routine for a unit that changes sides. Nothing is given to a
  player whose slot is empty.
- `act.hp` and `act.mana` write the value. A unit has mana when its type is a caster.
- `act.location` can move a location off the map; its centre is then taken as the nearest tile of
  the map.

The rest, as this version does it:

- A unit variable's `placed` unit is found at the first step: the unit on the tile the map's `UNIT`
  entry names, of that owner and that type, or the other race's unit of the pair. The variable is
  empty when the game made no unit for the entry. An index past the map's units refuses the map.
- `where` filters run in the order written, before `count`. `carrying` is for workers and tankers.
- `Allies` and `Foes` are the players in the game that the current player's own side of the
  alliance table calls an ally, or not. `cond.opponents` counts with the named player's own side
  too. `cond.allied` and `cond.commandMost` are true when there is nobody to compare with.
- Memory values are the game's own counters. `unitsAlive` and `buildingsStanding` count unfinished
  ones too. `rescued` is the game's own count of units freed; `act.give` does not add to it (the game's routine
  would, and the plugin puts the counter back).
- The countdown is shown at the top of the screen as minutes and seconds at the speed the game is
  running at. It counts game steps, so it is the same on every machine; only the text is local.
- `act.cast` gives the caster the spell as a player's click does, and the game takes the mana when
  the spell goes off. Without `free` the caster's player must have researched the spell; with it
  the caster is first given the spell's cost in mana (up to the 255 a unit can hold). `fireball` is
  accepted as a spell name though the spec's table leaves it out.
- `act.invincible`: damage to the unit is dropped in the game's damage routine. The mark is on the
  unit, so it stays through `act.give`, and it ends with the unit.
- `act.mine` counts in loads of 100, as the game does. A mine set below one load is destroyed, as
  when a worker takes its last load.
- `act.transform` uses the routine research uses to turn every archer into a ranger. It changes a
  man into another man that moves the same way (land to land, air to air) and keeps the share of
  hit points. A finished building becomes another building of the same size (a town hall to a keep,
  a keep to a castle) in the same way. Any other pair is left as it is.
- `act.alliance` writes the game's alliance table and brings the colours on the minimap up to date.
  `act.vision` writes the game's shared-vision bits. `act.reveal` lifts the fog once: the place is
  explored, and the game darkens it again when no unit sees it.
- `act.allow` takes as `id` what the rest of the format uses: a unit type for `what: "unit"`, an
  upgrade id (0 to 33) for `"upgrade"` and a spell name, as in `act.cast`, for `"spell"`. The game
  keeps one bit for a pair: switching the footman off switches the grunt off, and a research is
  shared by the two races. A unit type or upgrade the game keeps no bit for (a hero, a critter, a
  guard tower, upgrade ids 34 and up, which are the spells) is refused as `bad_value`. The wall
  (types 103 and 104) can be switched off; the game offers it only in a multiplayer match. In the
  game's own upgrade table Arrow 2 (id 5) has the same bit as Arrow 1. Allowing a spell also marks
  it researched. Before 0.16.0 `id` was the bit number in the game's table.
- `act.terrain` runs the game's own routines a tile at a time, the ones a demolition runs: trees
  become stumps, rocks and walls go, the tiles next to them are redrawn and the pathing regions
  join. Tiles are cleared from the open ground inwards so each one joins the ground next to it.

How a match ends:

- A victory or defeat is written to the player's match result, and on that player's machine the game's
  own routine shows the box and the score screen.
- With `gameRules` `"off"` (the default) the game's own victory and defeat rules do not run: a player
  with nothing left plays on until a trigger says otherwise.
- A win on a trigger map does not mark a campaign mission as finished, which the game would otherwise
  do.

One tick is one game step for now (about 77 a second at the default speed); the spec's tick length
is still open.

## Layout

- `src/doc.rs`: the `TRIG` section and its JSON document, parsed and checked.
- `src/engine.rs`: the runtime. It reaches the game only through the `Game` trait, so it is tested
  without the game.
- `src/plugin.rs`: the loader plugin (32-bit Windows, like the game). It gets the section through
  `W2R_EVT_MAP_SECTION` and each game step through `W2R_EVT_SIM_STEP`, and finds game values and
  routines by symbol name; the repository holds no addresses.

## Building

```sh
cargo test
cargo build --release --target i686-pc-windows-msvc
```

The plugin is `target/i686-pc-windows-msvc/release/w2r_triggers.dll` with `plugin.json` beside it.

It builds against the SDK's `map-sections` branch (ABI 1.11.0: map sections and the step event), which
is a draft and not in a released loader yet, so it cannot be installed from the plugin index today.

## Licence

MIT. See [LICENSE](LICENSE).

## Our own extra: `act.ai` (Run AI Script)

Not in the spec; modelled on StarCraft's *Run AI Script*. Needs `"requires": ["aiScripts"]`.
`{"type":"act.ai","player":"P2","script":"passive"}` restarts a computer player on one of the game's
AI scripts: a number 0 to 127 (the shipped ones are 0 to 0x52), or `landAttack` (0), `passive` (1),
`sea` (0x19), `air` (0x1a). The player's script state is reset and the script starts from its first
instruction. It does nothing for a human player or an empty slot. There is no "at location" form:
the game's scripts take no location.

## Our own extras: Center View, Minimap Ping, Play Sound, Pause Game

Not in the spec; modelled on StarCraft. `act.center`, `act.ping` and `act.sound` need
`"requires": ["cues"]`; `act.pause` needs `"requires": ["pause"]`. Needs core 2.324.0.

- `{"type":"act.center","player":"Humans","location":1}` moves the view of those players onto the middle
  of the location. `act.ping` marks the same spot on their minimap and map, with the ping's tone, and
  does nothing for an observer or with pings switched off. Both act on each player's own machine only.
- `{"type":"act.sound","player":"All","sound":"alert"}` plays `alert`, `chime` or `blip` (the mod's tones)
  or a `.wav` under the game's `Data` folder, such as `"Sound/horn.wav"` (relative, 64 bytes at most, no
  `..`). A map cannot carry its own sound file.
- `{"type":"act.pause"}` pauses the game for everyone, as the Pause button does but without spending
  anyone's pause. The game does not step while paused, so triggers cannot run again until a player
  presses Resume; there is no `act.unpause`.

## Our own extras: scores and ranks

Modelled on StarCraft's score conditions; needs `"requires": ["score"]` (`cond.commandLeast` needs
`"commandMost"`, like Command the Most). War II keeps no "cost produced" counters, so there are no Units,
Buildings or Total scores: the scores here are the ones the game counts.

- `cond.kills` (already there) is StarCraft's Kills and Razings score: `of` is `units`, `buildings` or `both`.
- `{"type":"act.score","player":"P1","mod":"add","n":10}` changes a **custom score** each player has
  (starts at 0, never below 0; `mod` is `set`, `add` or `subtract`). `{"type":"cond.score","player":"P1","cmp":"atLeast","n":50}`
  compares it. It is the trigger's own number: nothing else in the game moves it.
- `{"type":"cond.rank","of":"kills","rank":"most"}` holds when the current player is strictly first
  (`most`) or strictly last (`least`) among the players in the game on `of`: `kills`, `razings`, `both`,
  `custom`, `gold`, `lumber` or `oil` (what each player holds now). A tie is false. This is StarCraft's
  Highest/Lowest Score, Most/Least Kills and Most/Least Resources.
- `{"type":"cond.commandLeast","unit":"men","location":1}`: the current player has fewer finished
  matching units there than each other player in the game; a tie is false.

Custom scores are not saved with a saved game (like the rest of the engine's state).

## Our own extra: the map's objectives

Not in the spec; like the objectives a campaign mission keeps in sight. Needs `"requires": ["objectives"]`.

Each player has one objectives list, and the briefing and the HUD show the same list:

- `{"type":"act.objectives","objectives":["Destroy the orc base","Keep {heroes} heroes alive"]}` makes these
  the objectives of the player the trigger runs for, in place of the ones before; `"objectives":[]` clears
  them. The limits are a briefing's: at most 8 lines, each one line of at most 120 bytes once printed; an
  empty line is refused.
- A briefing that lists `objectives` sets the list too: the document's `briefing` for every player from the
  start, an `act.briefing` for the player it runs for. A briefing that lists none shows the player's list.
- The HUD shows the first 3 lines in the top-left corner of the game screen, below the resource bar, each cut
  at 64 bytes (the host gives a plugin 4 HUD lines of 64 bytes, and the countdown keeps one), on that
  player's machine only. Variables in them are printed again at every step.

The game's own Objectives screen in the in-game menu is not changed yet: the loader has no call or symbol
for its text.

## Our own extra: briefing music

Needs `"requires": ["music"]`. A briefing (the document's `briefing` or `act.briefing`) may name the song its
screen plays: `"music":"orc3"`. One of the game's songs, `human1` to `human6`, `orc1` to `orc6`,
`human_war_room`, `orc_war_room`, `human_victory`, `orc_victory`, `human_defeat`, `orc_defeat`, `disco`, or
`silence`. Without it the screen plays the war room song for its background, as before. Only the machine
showing the briefing hears it; the host's networked panel leaves the music alone.
