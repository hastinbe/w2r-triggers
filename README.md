# w2r-triggers

Map triggers for Warcraft II: Remastered. A map carries its triggers in a `TRIG` section, and this
[W2R Mod Loader](https://github.com/hastinbe/w2r-sdk) plugin runs them: conditions checked in cycles,
actions run for each player that owns the trigger, as StarCraft does it.

The format and the rules are the map triggers spec in the SDK
([w2r-sdk pull request 1](https://github.com/hastinbe/w2r-sdk/pull/1), `docs/map-triggers.md`). The rule
names in the code comments (`RUN-02`, `VAR-04` and so on) are that document's.

## Status

An early version. It runs in single player and has been tried in the game; nothing about multiplayer,
saved games or replays is done yet.

What a document may use today:

| | |
|---|---|
| Conditions | `cond.always`, `cond.never`, `cond.elapsed`, `cond.switch`, `cond.accumulate`, `cond.command` |
| Actions | `act.victory`, `act.defeat`, `act.preserve`, `act.wait`, `act.comment`, `act.switch`, `act.resources`, `act.create`, `act.kill` |
| Players | `P1` to `P8`, `Current`, `All`, `Humans`, `Computers`; `Neutral` where units are counted or selected |
| Units | a type id, `any`, `men`, `buildings`, `workers`; selections by player, type, location and count |
| Top level | `cycleTicks`, `gameRules`, `locations`, `switches` |

Everything else in the spec is refused when the map loads, with the code `unsupported` and a JSON
pointer to the part, so a map never half-works. That includes variables, unit variables, briefings,
`where` filters, `keep` on `act.create`, and the other unit blocks (remove, give, move, order, cast
and the rest).

Units, as this version does them:

- `cond.command` counts finished units only. At a location a unit counts when any tile of its
  footprint is inside and its layer is one of the location's; a unit inside a transport or a
  building is in no location. With no location (anywhere) such a unit counts too.
- `act.kill` takes the first `count` selected units in unit-array order, finished or not. It leaves
  out a unit that is inside a transport or a building.
- `act.create` places men with the game's own routine for a trained unit: the free tile nearest the
  location's centre, within 12 tiles. A building is made finished on the nearest place where its
  whole footprint fits. Fewer are made when there is no room. A building that stands on a resource
  (an oil platform) is not made yet.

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
