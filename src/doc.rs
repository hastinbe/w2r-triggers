//! The trigger document (spec §3, §4): the `TRIG` section's header and its JSON, parsed and checked.
//!
//! This version reads a subset. A document that uses a part of the spec it does not run yet is
//! refused with the code `unsupported` and a JSON pointer to that part, so a map never half-works.
//! What it runs: the conditions `cond.always`, `cond.never`, `cond.elapsed`, `cond.switch` and
//! `cond.accumulate`, and the actions `act.preserve`, `act.wait`, `act.comment`, `act.switch`,
//! `act.resources`, `act.victory` and `act.defeat`. Not yet: locations, variables, unit variables, briefings,
//! optional features, value references (`{"var": ...}`), the `Allies`/`Foes` groups and every
//! other block.

use w2r_formats::json::{self, Value};

/// The newest section format read.
pub const FORMAT: u16 = 1;
/// The largest document (DOC-01).
pub const MAX_DOCUMENT: usize = 1024 * 1024;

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
    pub fn holds(self, value: u64, n: u64) -> bool {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchDo {
    Set,
    Clear,
    Toggle,
    Random,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    Always,
    Never,
    Elapsed {
        cmp: Cmp,
        n: u32,
    },
    /// `switch` is 1..=256.
    Switch {
        switch: u16,
        set: bool,
    },
    Accumulate {
        player: Players,
        cmp: Cmp,
        n: u32,
        resource: Resource,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Victory,
    Defeat,
    Preserve,
    Wait(u32),
    Comment,
    Switch {
        switch: u16,
        what: SwitchDo,
    },
    Resources {
        player: Players,
        modify: Mod,
        n: u32,
        resource: Resource,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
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
    pub triggers: Vec<Trigger>,
}

/// Blocks the spec defines and this version does not run.
const LATER_CONDITIONS: [&str; 15] = [
    "cond.var",
    "cond.timer",
    "cond.command",
    "cond.commandMost",
    "cond.kills",
    "cond.opponents",
    "cond.mem",
    "cond.unit.alive",
    "cond.unit.in",
    "cond.unit.type",
    "cond.unit.owner",
    "cond.unit.hp",
    "cond.unit.mana",
    "cond.unit.same",
    "cond.allied",
];
const LATER_ACTIONS: [&str; 30] = [
    "act.text",
    "act.briefing",
    "act.nextScenario",
    "act.var",
    "act.var.copy",
    "act.timer",
    "act.timer.pause",
    "act.timer.resume",
    "act.location",
    "act.create",
    "act.kill",
    "act.remove",
    "act.give",
    "act.move",
    "act.order",
    "act.cast",
    "act.hp",
    "act.mana",
    "act.invincible",
    "act.mine",
    "act.mem",
    "act.uvar.set",
    "act.uvar.copy",
    "act.uvar.clear",
    "act.transform",
    "act.alliance",
    "act.vision",
    "act.reveal",
    "act.allow",
    "act.terrain",
];

/// The `TRIG` section's body: the 12-byte header (spec §4.2) and the document after it.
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
    if flags != 0 || length != body.len() - 12 {
        return fault("bad_section", "");
    }
    parse_document(&body[12..])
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
    if root.get("briefing").is_some() {
        return fault("unsupported", "/briefing");
    }
    for key in ["requires", "locations", "switches", "vars", "unitVars"] {
        let Some(v) = root.get(key) else { continue };
        let at = format!("/{key}");
        let Some(items) = v.as_array() else {
            return fault("bad_type", &at);
        };
        match key {
            // Switch names are for editors; the ids are checked and the rest is not kept.
            "switches" => switch_names(items, &at)?,
            _ if items.is_empty() => {}
            _ => return fault("unsupported", &format!("{at}/0")),
        }
    }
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
        triggers.push(trigger(t, &format!("/triggers/{i}"))?);
    }
    Ok(Document {
        cycle_ticks,
        rules_off,
        triggers,
    })
}

fn switch_names(items: &[Value], at: &str) -> Result<(), Fault> {
    let mut seen = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let at = format!("{at}/{i}");
        keys(item, &at, &["id", "name"], &["id", "name"])?;
        let id = int(
            item.get("id").expect("checked"),
            &format!("{at}/id"),
            1,
            256,
        )?;
        if seen.contains(&id) {
            return fault("bad_value", &format!("{at}/id"));
        }
        seen.push(id);
        let name = text(item.get("name").expect("checked"), &format!("{at}/name"))?;
        if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
            return fault("bad_value", &format!("{at}/name"));
        }
    }
    Ok(())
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

fn text<'a>(v: &'a Value, at: &str) -> Result<&'a str, Fault> {
    match v.as_str() {
        Some(s) => Ok(s),
        None => fault("bad_type", at),
    }
}

/// A whole number in `min..=max`. A value reference (`{"var": ...}`, NUM-01) is not read yet.
fn int(v: &Value, at: &str, min: u64, max: u64) -> Result<u32, Fault> {
    if v.as_object().is_some() {
        return fault("unsupported", at);
    }
    let Some(number) = v.as_number() else {
        return fault("bad_type", at);
    };
    match number.as_u64() {
        Some(n) if (min..=max).contains(&n) => Ok(n as u32),
        _ => fault("bad_value", at),
    }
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

fn players(v: &Value, at: &str) -> Result<Players, Fault> {
    let s = text(v, at)?;
    if let Some(p) = player_number(s) {
        return Ok(Players::P(p));
    }
    match s {
        "Current" => Ok(Players::Current),
        "All" => Ok(Players::All),
        "Humans" => Ok(Players::Humans),
        "Computers" => Ok(Players::Computers),
        // In the spec, not run yet: they need the game's alliance table. Neutral has no stores.
        "Allies" | "Foes" => fault("unsupported", at),
        _ => fault("bad_value", at),
    }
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
const TICKS_MAX: u64 = (1 << 31) - 1;
const INT_MAX: u64 = u32::MAX as u64;

fn trigger(v: &Value, at: &str) -> Result<Trigger, Fault> {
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
    let Some(list) = v.get("players").expect("checked").as_array() else {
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
    let conditions = blocks(v, at, "conditions", 16, condition)?;
    let actions = blocks(v, at, "actions", 64, action)?;
    Ok(Trigger {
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
    read: fn(&Value, &str, &str) -> Result<T, Fault>,
) -> Result<Vec<T>, Fault> {
    let list_at = format!("{at}/{key}");
    let Some(list) = v.get(key).expect("checked").as_array() else {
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
        out.push(read(block, &block_at, kind)?);
    }
    Ok(out)
}

/// `block`'s argument `key`, after `args` checked it is there.
fn arg<'a>(block: &'a Value, key: &str) -> &'a Value {
    block.get(key).expect("checked by args")
}

/// A block's keys: `type` and exactly these arguments, all required.
fn args(block: &Value, at: &str, names: &[&str]) -> Result<(), Fault> {
    let mut allowed = vec!["type"];
    allowed.extend_from_slice(names);
    keys(block, at, &allowed, names)
}

fn condition(b: &Value, at: &str, kind: &str) -> Result<Condition, Fault> {
    let p = |key: &str| format!("{at}/{key}");
    Ok(match kind {
        "cond.always" => {
            args(b, at, &[])?;
            Condition::Always
        }
        "cond.never" => {
            args(b, at, &[])?;
            Condition::Never
        }
        "cond.elapsed" => {
            args(b, at, &["cmp", "n"])?;
            Condition::Elapsed {
                cmp: choice(arg(b, "cmp"), &p("cmp"), &CMP)?,
                n: int(arg(b, "n"), &p("n"), 0, TICKS_MAX)?,
            }
        }
        "cond.switch" => {
            args(b, at, &["switch", "set"])?;
            Condition::Switch {
                switch: int(arg(b, "switch"), &p("switch"), 1, 256)? as u16,
                set: boolean(arg(b, "set"), &p("set"))?,
            }
        }
        "cond.accumulate" => {
            args(b, at, &["player", "cmp", "n", "resource"])?;
            Condition::Accumulate {
                player: players(arg(b, "player"), &p("player"))?,
                cmp: choice(arg(b, "cmp"), &p("cmp"), &CMP)?,
                n: int(arg(b, "n"), &p("n"), 0, INT_MAX)?,
                resource: choice(arg(b, "resource"), &p("resource"), &RESOURCE)?,
            }
        }
        k if LATER_CONDITIONS.contains(&k) => return fault("unsupported", &p("type")),
        _ => return fault("unknown_block", &p("type")),
    })
}

fn action(b: &Value, at: &str, kind: &str) -> Result<Action, Fault> {
    let p = |key: &str| format!("{at}/{key}");
    Ok(match kind {
        "act.victory" => {
            args(b, at, &[])?;
            Action::Victory
        }
        "act.defeat" => {
            args(b, at, &[])?;
            Action::Defeat
        }
        "act.preserve" => {
            args(b, at, &[])?;
            Action::Preserve
        }
        "act.wait" => {
            args(b, at, &["n"])?;
            Action::Wait(int(arg(b, "n"), &p("n"), 0, TICKS_MAX)?)
        }
        "act.comment" => {
            args(b, at, &["text"])?;
            text(arg(b, "text"), &p("text"))?;
            Action::Comment
        }
        "act.switch" => {
            args(b, at, &["switch", "do"])?;
            const DO: [(&str, SwitchDo); 4] = [
                ("set", SwitchDo::Set),
                ("clear", SwitchDo::Clear),
                ("toggle", SwitchDo::Toggle),
                ("random", SwitchDo::Random),
            ];
            Action::Switch {
                switch: int(arg(b, "switch"), &p("switch"), 1, 256)? as u16,
                what: choice(arg(b, "do"), &p("do"), &DO)?,
            }
        }
        "act.resources" => {
            args(b, at, &["player", "mod", "n", "resource"])?;
            // `multiply`, `divide` and `mod` are for variables only (VAR-02): a bad value here.
            const MOD: [(&str, Mod); 3] = [
                ("set", Mod::Set),
                ("add", Mod::Add),
                ("subtract", Mod::Subtract),
            ];
            Action::Resources {
                player: players(arg(b, "player"), &p("player"))?,
                modify: choice(arg(b, "mod"), &p("mod"), &MOD)?,
                n: int(arg(b, "n"), &p("n"), 0, INT_MAX)?,
                resource: choice(arg(b, "resource"), &p("resource"), &RESOURCE)?,
            }
        }
        k if LATER_ACTIONS.contains(&k) => return fault("unsupported", &p("type")),
        _ => return fault("unknown_block", &p("type")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(triggers: &str) -> String {
        format!(r#"{{"format":"war2-triggers","gameRules":"keep","triggers":[{triggers}]}}"#)
    }

    fn one(conditions: &str, actions: &str) -> String {
        doc(&format!(
            r#"{{"players":["P1"],"conditions":[{conditions}],"actions":[{actions}]}}"#
        ))
    }

    fn refused(json: &str) -> (&'static str, String) {
        let f = parse_document(json.as_bytes()).unwrap_err();
        (f.code, f.pointer)
    }

    #[test]
    fn a_document_with_every_block_this_version_runs() {
        let json = doc(
            r#"{"name":"Tax","comment":"every so often","players":["P1","P3"],
                "conditions":[{"type":"cond.always"},{"type":"cond.elapsed","cmp":"atLeast","n":100},
                              {"type":"cond.switch","switch":256,"set":false},
                              {"type":"cond.accumulate","player":"Current","cmp":"atMost","n":5000,"resource":"all"}],
                "actions":[{"type":"act.comment","text":"pay"},
                           {"type":"act.resources","player":"Humans","mod":"add","n":100,"resource":"gold"},
                           {"type":"act.switch","switch":1,"do":"toggle"},{"type":"act.wait","n":30},{"type":"act.preserve"}]},
               {"players":["All"],"conditions":[{"type":"cond.never"}],"actions":[]}"#,
        );
        let d = parse_document(json.as_bytes()).unwrap();
        assert_eq!(d.cycle_ticks, 1);
        assert_eq!(d.triggers.len(), 2);
        assert_eq!(d.triggers[0].owners, 0b101);
        assert_eq!(d.triggers[1].owners, 0xff);
        assert_eq!(
            d.triggers[0].conditions[1],
            Condition::Elapsed {
                cmp: Cmp::AtLeast,
                n: 100
            }
        );
        assert_eq!(
            d.triggers[0].actions[1],
            Action::Resources {
                player: Players::Humans,
                modify: Mod::Add,
                n: 100,
                resource: Resource::Gold
            }
        );
        assert_eq!(d.triggers[0].actions[3], Action::Wait(30));
    }

    #[test]
    fn the_top_level_is_checked_in_order() {
        assert_eq!(refused("[]"), ("bad_type", String::new()));
        assert_eq!(refused("{"), ("not_json", String::new()));
        assert_eq!(
            refused(r#"{"format":"war2-triggers","format":"x"}"#).0,
            "not_json"
        );
        assert_eq!(
            refused(r#"{"extra":1}"#),
            ("unknown_field", "/extra".into())
        );
        assert_eq!(
            refused(r#"{"triggers":[]}"#),
            ("missing_field", "/format".into())
        );
        assert_eq!(
            refused(r#"{"format":"other"}"#),
            ("bad_value", "/format".into())
        );
        assert_eq!(
            refused(r#"{"format":"war2-triggers","cycleTicks":0,"gameRules":"keep"}"#),
            ("bad_value", "/cycleTicks".into())
        );
        assert_eq!(
            refused(r#"{"format":"war2-triggers","cycleTicks":256,"gameRules":"keep"}"#).0,
            "bad_value"
        );
        assert_eq!(
            refused(r#"{"format":"war2-triggers","gameRules":"keep"}"#),
            ("missing_field", "/triggers".into())
        );
        assert_eq!(
            refused(r#"{"format":"war2-triggers","gameRules":"keep","triggers":[]}"#),
            ("too_many", "/triggers".into())
        );
        let d = parse_document(
            br#"{"format":"war2-triggers","cycleTicks":255,"gameRules":"keep","requires":[],"switches":[{"id":1,"name":"Gate"}],
                 "triggers":[{"players":["P8"],"conditions":[],"actions":[]}]}"#,
        )
        .unwrap();
        assert_eq!((d.cycle_ticks, d.triggers[0].owners), (255, 0x80));
        assert!(!d.rules_off);
    }

    #[test]
    fn the_games_own_rules_are_off_unless_the_document_keeps_them() {
        let with = |rules: &str| {
            format!(
                r#"{{"format":"war2-triggers"{rules},"triggers":[{{"players":["P1"],"conditions":[],"actions":[{{"type":"act.victory"}},{{"type":"act.defeat"}}]}}]}}"#
            )
        };
        let d = parse_document(with("").as_bytes()).unwrap();
        assert!(d.rules_off);
        assert_eq!(d.triggers[0].actions, [Action::Victory, Action::Defeat]);
        assert!(
            parse_document(with(r#","gameRules":"off""#).as_bytes())
                .unwrap()
                .rules_off
        );
        assert!(
            !parse_document(with(r#","gameRules":"keep""#).as_bytes())
                .unwrap()
                .rules_off
        );
        assert_eq!(
            refused(&with(r#","gameRules":"both""#)),
            ("bad_value", "/gameRules".into())
        );
        assert_eq!(
            refused(&with(r#","gameRules":1"#)),
            ("bad_type", "/gameRules".into())
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.victory","n":1}"#)),
            ("unknown_field", "/triggers/0/actions/0/n".into())
        );
    }

    #[test]
    fn what_this_version_does_not_run_is_refused_as_unsupported_with_its_place() {
        let with = |extra: &str| {
            format!(r#"{{"format":"war2-triggers","gameRules":"keep",{extra},"triggers":[]}}"#)
        };
        assert_eq!(
            refused(&with(r#""briefing":{"text":"x","background":"human"}"#)),
            ("unsupported", "/briefing".into())
        );
        assert_eq!(
            refused(&with(r#""vars":[{"name":"score"}]"#)),
            ("unsupported", "/vars/0".into())
        );
        assert_eq!(
            refused(&with(
                r#""locations":[{"id":1,"name":"a","rect":[0,0,1,1]}]"#
            )),
            ("unsupported", "/locations/0".into())
        );
        assert_eq!(
            refused(&with(r#""requires":["timer"]"#)),
            ("unsupported", "/requires/0".into())
        );
        assert_eq!(refused(&with(r#""vars":{}"#)), ("bad_type", "/vars".into()));
        assert_eq!(
            refused(&one("", r#"{"type":"act.text","text":"hi"}"#)),
            ("unsupported", "/triggers/0/actions/0/type".into())
        );
        assert_eq!(
            refused(&one(
                r#"{"type":"cond.command","player":"P1","cmp":"atLeast","n":1,"unit":"men"}"#,
                ""
            ))
            .0,
            "unsupported"
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.dance"}"#)),
            ("unknown_block", "/triggers/0/actions/0/type".into())
        );
        assert_eq!(
            refused(&one(r#"{"type":"cond.dance"}"#, "")).0,
            "unknown_block"
        );
        // A value reference and the alliance groups.
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait","n":{"var":"score"}}"#)),
            ("unsupported", "/triggers/0/actions/0/n".into())
        );
        assert_eq!(
            refused(&one(
                "",
                r#"{"type":"act.resources","player":"Foes","mod":"set","n":0,"resource":"gold"}"#
            )),
            ("unsupported", "/triggers/0/actions/0/player".into())
        );
    }

    #[test]
    fn blocks_are_checked_key_by_key() {
        let a = "/triggers/0/actions/0";
        let c = "/triggers/0/conditions/0";
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait"}"#)),
            ("missing_field", format!("{a}/n"))
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait","n":1,"x":2}"#)),
            ("unknown_field", format!("{a}/x"))
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait","n":"1"}"#)),
            ("bad_type", format!("{a}/n"))
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait","n":1.5}"#)),
            ("bad_value", format!("{a}/n"))
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.wait","n":2147483648}"#)),
            ("bad_value", format!("{a}/n"))
        );
        assert_eq!(
            refused(&one("", r#"{"n":1}"#)),
            ("missing_field", format!("{a}/type"))
        );
        assert_eq!(refused(&one("", r#"7"#)), ("bad_type", a.to_owned()));
        assert_eq!(
            refused(&one("", r#"{"type":"act.switch","switch":257,"do":"set"}"#)),
            ("bad_value", format!("{a}/switch"))
        );
        assert_eq!(
            refused(&one("", r#"{"type":"act.switch","switch":1,"do":"flip"}"#)),
            ("bad_value", format!("{a}/do"))
        );
        assert_eq!(
            refused(&one(
                "",
                r#"{"type":"act.resources","player":"P1","mod":"multiply","n":2,"resource":"gold"}"#
            )),
            ("bad_value", format!("{a}/mod"))
        );
        assert_eq!(
            refused(&one(
                "",
                r#"{"type":"act.resources","player":"Neutral","mod":"set","n":2,"resource":"gold"}"#
            )),
            ("bad_value", format!("{a}/player"))
        );
        assert_eq!(
            refused(&one(r#"{"type":"cond.switch","switch":0,"set":true}"#, "")),
            ("bad_value", format!("{c}/switch"))
        );
        assert_eq!(
            refused(&one(r#"{"type":"cond.switch","switch":1,"set":1}"#, "")),
            ("bad_type", format!("{c}/set"))
        );
        assert_eq!(
            refused(&one(r#"{"type":"cond.elapsed","cmp":"over","n":1}"#, "")),
            ("bad_value", format!("{c}/cmp"))
        );
        assert_eq!(
            refused(&one(r#"{"type":"cond.always","n":1}"#, "")),
            ("unknown_field", format!("{c}/n"))
        );
    }

    #[test]
    fn a_trigger_names_its_players() {
        let t = |players: &str| {
            doc(&format!(
                r#"{{"players":{players},"conditions":[],"actions":[]}}"#
            ))
        };
        assert_eq!(
            refused(&t("[]")),
            ("too_many", "/triggers/0/players".into())
        );
        assert_eq!(
            refused(&t(r#"["P9"]"#)),
            ("bad_value", "/triggers/0/players/0".into())
        );
        assert_eq!(
            refused(&t(r#"["P1","P1"]"#)),
            ("bad_value", "/triggers/0/players/1".into())
        );
        assert_eq!(refused(&t(r#"["Current"]"#)).0, "bad_value");
        assert_eq!(
            refused(&t(r#""P1""#)),
            ("bad_type", "/triggers/0/players".into())
        );
        assert_eq!(
            refused(&doc(r#"{"players":["P1"],"conditions":[]}"#)),
            ("missing_field", "/triggers/0/actions".into())
        );
        assert_eq!(
            refused(&doc(
                r#"{"players":["P1"],"conditions":[],"actions":[],"x":1}"#
            ))
            .0,
            "unknown_field"
        );
        let many = vec![r#"{"type":"cond.always"}"#; 17].join(",");
        assert_eq!(
            refused(&one(&many, "")),
            ("too_many", "/triggers/0/conditions".into())
        );
    }

    #[test]
    fn the_section_header_comes_first() {
        let json = one("", "");
        let section = |format: u16, flags: u16, length: u32| {
            let mut out = b"W2TR".to_vec();
            out.extend_from_slice(&format.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&length.to_le_bytes());
            out.extend_from_slice(json.as_bytes());
            out
        };
        let len = json.len() as u32;
        assert!(parse_section(&section(1, 0, len)).is_ok());
        assert_eq!(
            parse_section(&section(2, 0, len)).unwrap_err().code,
            "bad_version"
        );
        assert_eq!(
            parse_section(&section(0, 0, len)).unwrap_err().code,
            "bad_version"
        );
        assert_eq!(
            parse_section(&section(1, 1, len)).unwrap_err().code,
            "bad_section"
        );
        assert_eq!(
            parse_section(&section(1, 0, len + 1)).unwrap_err().code,
            "bad_section"
        );
        assert_eq!(parse_section(b"W2TR").unwrap_err().code, "bad_section");
        assert_eq!(parse_section(&[b'x'; 40]).unwrap_err().code, "bad_section");
    }
}
