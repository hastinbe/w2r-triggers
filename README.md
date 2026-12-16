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
| Conditions | `cond.always`, `cond.never`, `cond.elapsed`, `cond.switch`, `cond.accumulate` |
| Actions | `act.preserve`, `act.wait`, `act.comment`, `act.switch`, `act.resources` |
| Players | `P1` to `P8`, `Current`, `All`, `Humans`, `Computers` |
| Top level | `cycleTicks`, `gameRules: "keep"`, `switches` |

Everything else in the spec is refused when the map loads, with the code `unsupported` and a JSON
pointer to the part, so a map never half-works. That includes the default `gameRules` (`"off"`: the
game's own victory and defeat rules switched off), locations, variables, unit variables, briefings and
every block about units.

One tick is one game step for now (about 77 a second at the default speed); the spec's tick length
is still open.

## Layout

- `src/doc.rs`: the `TRIG` section and its JSON document, parsed and checked.
- `src/engine.rs`: the runtime. It reaches the game only through the `Game` trait, so it is tested
  without the game.
- `src/plugin.rs`: the loader plugin (32-bit Windows, like the game). It gets the section through
  `W2R_EVT_MAP_SECTION` and each game step through `W2R_EVT_SIM_STEP`, and finds game values by symbol
  name; the repository holds no addresses.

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
