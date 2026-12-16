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
            n: Num::N(100)
        }
    );
    assert_eq!(
        d.triggers[0].actions[1],
        Action::Resources {
            player: Players::Humans,
            modify: Mod::Add,
            n: Num::N(100),
            resource: Resource::Gold
        }
    );
    assert_eq!(d.triggers[0].actions[3], Action::Wait(Num::N(30)));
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
        refused(&with(r#""unitVars":[{"name":"Hero","placed":3}]"#)),
        ("unsupported", "/unitVars/0/placed".into())
    );
    assert_eq!(
        refused(&with(r#""requires":["timer"]"#)),
        ("unsupported", "/requires/0".into())
    );
    assert_eq!(refused(&with(r#""vars":{}"#)), ("bad_type", "/vars".into()));
    assert_eq!(
        refused(&one("", r#"{"type":"act.timer","mod":"set","n":5}"#)),
        ("unsupported", "/triggers/0/actions/0/type".into())
    );
    assert_eq!(
        refused(&one(
            r#"{"type":"cond.kills","player":"P1","cmp":"atLeast","n":1,"of":"units"}"#,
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
    // A variable nobody declared, and the alliance groups.
    assert_eq!(
        refused(&one("", r#"{"type":"act.wait","n":{"var":"score"}}"#)),
        ("unknown_name", "/triggers/0/actions/0/n/var".into())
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
fn with_locations(conditions: &str, actions: &str) -> String {
    format!(
        r#"{{"format":"war2-triggers","locations":[{{"id":1,"name":"Gate","rect":[10,20,14,24],"layers":["land"]}},{{"id":200,"name":"Sky","rect":[0,0,128,128],"layers":["air","sea"]}}],"triggers":[{{"players":["P1"],"conditions":[{conditions}],"actions":[{actions}]}}]}}"#
    )
}

#[test]
fn locations_and_the_unit_blocks_are_read() {
    let json = with_locations(
        r#"{"type":"cond.command","player":"Neutral","cmp":"atLeast","n":2,"unit":"buildings","location":1},
               {"type":"cond.command","player":"Current","cmp":"exactly","n":0,"unit":7}"#,
        r#"{"type":"act.create","count":3,"unit":0,"location":200,"player":"P2"},
               {"type":"act.kill","units":{"unit":"men","player":"All"}},
               {"type":"act.kill","units":{"count":2,"unit":"workers","player":"Neutral","location":1}}"#,
    );
    let d = parse_document(json.as_bytes()).unwrap();
    assert_eq!(
        d.locations[0],
        Location {
            id: 1,
            left: 10,
            top: 20,
            right: 14,
            bottom: 24,
            layers: LAND
        }
    );
    assert_eq!(d.locations[1].layers, AIR | SEA);
    let t = &d.triggers[0];
    assert_eq!(
        t.conditions[0],
        Condition::Command {
            player: Players::Neutral,
            cmp: Cmp::AtLeast,
            n: Num::N(2),
            unit: UnitFilter::Buildings,
            location: 1
        }
    );
    assert_eq!(
        t.conditions[1],
        Condition::Command {
            player: Players::Current,
            cmp: Cmp::Exactly,
            n: Num::N(0),
            unit: UnitFilter::Type(7),
            location: 0
        }
    );
    assert_eq!(
        t.actions[0],
        Action::Create {
            count: Num::N(3),
            unit: 0,
            location: 200,
            player: Who::P(1),
            keep: None
        }
    );
    assert_eq!(
        t.actions[1],
        Action::Kill(Units::Pick {
            count: Num::N(0),
            unit: UnitFilter::Men,
            player: Players::All,
            location: 0
        })
    );
    assert_eq!(
        t.actions[2],
        Action::Kill(Units::Pick {
            count: Num::N(2),
            unit: UnitFilter::Workers,
            player: Players::Neutral,
            location: 1
        })
    );
}

#[test]
fn locations_are_checked() {
    let with = |location: &str| {
        refused(&format!(
            r#"{{"format":"war2-triggers","locations":[{{"id":1,"name":"a","rect":[0,0,1,1]}},{location}],"triggers":[]}}"#
        ))
    };
    assert_eq!(
        with(r#"{"id":1,"name":"b","rect":[0,0,1,1]}"#),
        ("bad_value", "/locations/1/id".into())
    );
    assert_eq!(
        with(r#"{"id":0,"name":"b","rect":[0,0,1,1]}"#),
        ("bad_value", "/locations/1/id".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"","rect":[0,0,1,1]}"#),
        ("bad_value", "/locations/1/name".into())
    );
    assert_eq!(
        with(r#"{"id":2,"rect":[0,0,1,1]}"#),
        ("missing_field", "/locations/1/name".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[0,0,1]}"#),
        ("bad_value", "/locations/1/rect".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[5,0,5,1]}"#),
        ("bad_value", "/locations/1/rect".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[0,0,129,1]}"#),
        ("bad_value", "/locations/1/rect/2".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[0,0,1,1],"layers":[]}"#),
        ("bad_value", "/locations/1/layers".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[0,0,1,1],"layers":["lava"]}"#),
        ("bad_value", "/locations/1/layers/0".into())
    );
    assert_eq!(
        with(r#"{"id":2,"name":"b","rect":[0,0,1,1],"z":1}"#),
        ("unknown_field", "/locations/1/z".into())
    );
}

#[test]
fn unit_blocks_are_checked() {
    let a = "/triggers/0/actions/0";
    let c = "/triggers/0/conditions/0";
    let cond = |rest: &str| {
        refused(&with_locations(
            &format!(r#"{{"type":"cond.command",{rest}}}"#),
            "",
        ))
    };
    let act = |block: &str| refused(&with_locations("", block));
    assert_eq!(
        cond(r#""player":"P1","cmp":"atLeast","n":1,"unit":"men","location":2"#),
        ("unknown_name", format!("{c}/location"))
    );
    assert_eq!(
        cond(r#""player":"P1","cmp":"atLeast","n":1,"unit":110"#),
        ("bad_value", format!("{c}/unit"))
    );
    assert_eq!(
        cond(r#""player":"P1","cmp":"atLeast","n":1,"unit":"heroes""#),
        ("bad_value", format!("{c}/unit"))
    );
    assert_eq!(
        cond(r#""player":"P1","cmp":"atLeast","n":1"#),
        ("missing_field", format!("{c}/unit"))
    );
    assert_eq!(
        cond(r#""player":"Foes","cmp":"atLeast","n":1,"unit":"any""#),
        ("unsupported", format!("{c}/player"))
    );
    assert_eq!(
        act(r#"{"type":"act.create","count":0,"unit":0,"location":1,"player":"P1"}"#),
        ("bad_value", format!("{a}/count"))
    );
    assert_eq!(
        act(r#"{"type":"act.create","count":1,"unit":"men","location":1,"player":"P1"}"#),
        ("bad_type", format!("{a}/unit"))
    );
    for group in ["All", "Neutral", "Humans"] {
        assert_eq!(
            act(&format!(
                r#"{{"type":"act.create","count":1,"unit":0,"location":1,"player":"{group}"}}"#
            )),
            ("bad_value", format!("{a}/player")),
            "{group}"
        );
    }
    assert_eq!(
        act(r#"{"type":"act.create","count":1,"unit":0,"location":1,"player":"P1","keep":"Hero"}"#),
        ("unknown_name", format!("{a}/keep"))
    );
    assert_eq!(
        act(r#"{"type":"act.create","count":1,"unit":0,"player":"P1"}"#),
        ("missing_field", format!("{a}/location"))
    );
    assert_eq!(
        act(r#"{"type":"act.kill","units":{"var":"Hero"}}"#),
        ("unknown_name", format!("{a}/units/var"))
    );
    assert_eq!(
        act(r#"{"type":"act.kill","units":{"unit":"any","player":"P1","where":[]}}"#),
        ("unsupported", format!("{a}/units/where"))
    );
    assert_eq!(
        act(r#"{"type":"act.kill","units":{"unit":"any"}}"#),
        ("missing_field", format!("{a}/units/player"))
    );
    assert_eq!(
        act(r#"{"type":"act.kill","units":{"unit":"any","player":"P1","count":256}}"#),
        ("bad_value", format!("{a}/units/count"))
    );
    assert_eq!(
        act(r#"{"type":"act.kill","units":7}"#),
        ("bad_type", format!("{a}/units"))
    );
    assert_eq!(
        act(r#"{"type":"act.cast","units":{"unit":"any","player":"P1"},"spell":"slow"}"#),
        ("unsupported", format!("{a}/type"))
    );
}

/// A document with two variables of each kind and one trigger of player 1.
fn with_vars(conditions: &str, actions: &str) -> String {
    format!(
        r#"{{"format":"war2-triggers",
            "locations":[{{"id":1,"name":"Gate","rect":[10,10,14,14]}}],
            "vars":[{{"name":"wave","initial":3}},{{"name":"score","scope":"player"}},
                    {{"name":"debt","signed":true,"initial":-5}}],
            "unitVars":[{{"name":"Hero"}},{{"name":"Scout","scope":"player"}}],
            "triggers":[{{"players":["P1"],"conditions":[{conditions}],"actions":[{actions}]}}]}}"#
    )
}

const C0: &str = "/triggers/0/conditions/0";
const A0: &str = "/triggers/0/actions/0";

#[test]
fn variables_are_declared_and_read() {
    let d = parse_document(
        with_vars(
            r#"{"type":"cond.var","var":"score","player":"P2","cmp":"atLeast","n":{"var":"wave"}},
               {"type":"cond.var","var":"debt","cmp":"atMost","n":-1}"#,
            r#"{"type":"act.var","var":"score","player":"Humans","mod":"multiply","n":2},
               {"type":"act.var","var":"wave","mod":"add","n":{"var":"score"}},
               {"type":"act.wait","n":{"var":"score","player":"P3"}},
               {"type":"act.var.copy","var":"wave","from":{"random":[1,6]}},
               {"type":"act.var.copy","var":"score","from":{"count":{"unit":"men","player":"Current","location":1}}},
               {"type":"act.var.copy","var":"debt","from":{"unit":"Hero","field":"hp"}},
               {"type":"act.var.copy","var":"debt","from":{"var":"score","player":"P1"}}"#,
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        d.vars,
        [
            Var {
                name: "wave".into(),
                per_player: false,
                signed: false,
                initial: 3
            },
            Var {
                name: "score".into(),
                per_player: true,
                signed: false,
                initial: 0
            },
            Var {
                name: "debt".into(),
                per_player: false,
                signed: true,
                initial: -5i32 as u32
            },
        ]
    );
    let wave = VarRef {
        var: 0,
        player: None,
    };
    let t = &d.triggers[0];
    assert_eq!(
        t.conditions[0],
        Condition::Var {
            var: VarRef {
                var: 1,
                player: Some(Who::P(1))
            },
            cmp: Cmp::AtLeast,
            n: Num::Var(wave)
        }
    );
    assert_eq!(
        t.conditions[1],
        Condition::Var {
            var: VarRef {
                var: 2,
                player: None
            },
            cmp: Cmp::AtMost,
            n: Num::N(-1)
        }
    );
    assert_eq!(
        t.actions[0],
        Action::Var {
            var: VarTarget {
                var: 1,
                players: Some(Players::Humans)
            },
            modify: Mod::Multiply,
            n: Num::N(2)
        }
    );
    // A per-player variable with no player is the current player's.
    assert_eq!(
        t.actions[1],
        Action::Var {
            var: VarTarget {
                var: 0,
                players: None
            },
            modify: Mod::Add,
            n: Num::Var(VarRef {
                var: 1,
                player: Some(Who::Current)
            })
        }
    );
    assert_eq!(
        t.actions[2],
        Action::Wait(Num::Var(VarRef {
            var: 1,
            player: Some(Who::P(2))
        }))
    );
    assert_eq!(
        t.actions[3],
        Action::VarCopy {
            var: VarTarget {
                var: 0,
                players: None
            },
            from: From::Random(1, 6)
        }
    );
    assert!(matches!(
        t.actions[4],
        Action::VarCopy {
            from: From::Count(Units::Pick { location: 1, .. }),
            ..
        }
    ));
    assert!(matches!(
        t.actions[5],
        Action::VarCopy {
            from: From::Unit(
                UnitRef {
                    var: 0,
                    player: None
                },
                Field::Hp
            ),
            ..
        }
    ));
}

#[test]
fn variable_mistakes_are_refused() {
    let bad = |vars: &str| {
        refused(&format!(
            r#"{{"format":"war2-triggers","vars":[{vars}],"triggers":[]}}"#
        ))
    };
    assert_eq!(
        bad(r#"{"name":"9lives"}"#),
        ("bad_value", "/vars/0/name".into())
    );
    assert_eq!(
        bad(r#"{"name":"a"},{"name":"a"}"#),
        ("bad_value", "/vars/1/name".into())
    );
    assert_eq!(
        bad(r#"{"name":"a","initial":-1}"#),
        ("bad_value", "/vars/0/initial".into())
    );
    assert_eq!(
        bad(r#"{"name":"a","signed":true,"initial":2147483648}"#),
        ("bad_value", "/vars/0/initial".into())
    );
    assert_eq!(
        bad(r#"{"name":"a","scope":"team"}"#),
        ("bad_value", "/vars/0/scope".into())
    );
    assert_eq!(
        refused(
            r#"{"format":"war2-triggers","vars":[{"name":"a"}],"unitVars":[{"name":"a"}],"triggers":[]}"#
        ),
        ("bad_value", "/unitVars/0/name".into())
    );
    let cond = |c: &str| refused(&with_vars(c, ""));
    let act = |a: &str| refused(&with_vars("", a));
    // VAR-03: a global variable takes no player; a per-player one takes one player in a condition.
    assert_eq!(
        cond(r#"{"type":"cond.var","var":"wave","player":"P1","cmp":"exactly","n":0}"#),
        ("unknown_field", format!("{C0}/player"))
    );
    assert_eq!(
        cond(r#"{"type":"cond.var","var":"score","player":"All","cmp":"exactly","n":0}"#),
        ("bad_value", format!("{C0}/player"))
    );
    assert_eq!(
        cond(r#"{"type":"cond.var","var":"nope","cmp":"exactly","n":0}"#),
        ("unknown_name", format!("{C0}/var"))
    );
    // PLY-02.
    assert_eq!(
        act(r#"{"type":"act.var","var":"score","player":"Neutral","mod":"set","n":0}"#),
        ("bad_value", format!("{A0}/player"))
    );
    // The range is the variable's own.
    assert_eq!(
        act(r#"{"type":"act.var","var":"wave","mod":"set","n":-1}"#),
        ("bad_value", format!("{A0}/n"))
    );
    // VAR-02: multiply, divide and mod are for variables only.
    assert_eq!(
        act(r#"{"type":"act.resources","player":"P1","mod":"multiply","n":2,"resource":"gold"}"#),
        ("bad_value", format!("{A0}/mod"))
    );
    assert_eq!(
        act(r#"{"type":"act.var.copy","var":"wave","from":{"random":[6,1]}}"#),
        ("bad_value", format!("{A0}/from/random"))
    );
    assert_eq!(
        act(r#"{"type":"act.var.copy","var":"wave","from":{"mem":"gold"}}"#),
        ("unsupported", format!("{A0}/from/mem"))
    );
    assert_eq!(
        act(r#"{"type":"act.var.copy","var":"wave","from":{"unit":"Hero","field":"speed"}}"#),
        ("bad_value", format!("{A0}/from/field"))
    );
}

#[test]
fn a_text_is_split_at_its_placeholders() {
    let d = parse_document(
        with_vars(
            "",
            r#"{"type":"act.text","text":"Wave {wave}: {score} of {score:P3} {{ok}}","colour":"yellow","seconds":3},
               {"type":"act.text","text":"plain"}"#,
        )
        .as_bytes(),
    )
    .unwrap();
    let score = |player| {
        TextPart::Var(VarRef {
            var: 1,
            player: Some(player),
        })
    };
    assert_eq!(
        d.triggers[0].actions[0],
        Action::Text {
            text: vec![
                TextPart::Lit("Wave ".into()),
                TextPart::Var(VarRef {
                    var: 0,
                    player: None
                }),
                TextPart::Lit(": ".into()),
                score(Who::Current),
                TextPart::Lit(" of ".into()),
                score(Who::P(2)),
                TextPart::Lit(" {ok}".into()),
            ],
            yellow: true,
            seconds: 3
        }
    );
    assert_eq!(
        d.triggers[0].actions[1],
        Action::Text {
            text: vec![TextPart::Lit("plain".into())],
            yellow: false,
            seconds: 8
        }
    );
    let act = |text: &str| {
        refused(&with_vars(
            "",
            &format!(r#"{{"type":"act.text","text":"{text}"}}"#),
        ))
    };
    assert_eq!(act("{nope}"), ("unknown_name", format!("{A0}/text")));
    assert_eq!(act("{wave:P1}"), ("bad_value", format!("{A0}/text")));
    assert_eq!(act("{score:P9}"), ("bad_value", format!("{A0}/text")));
    assert_eq!(act("open {wave"), ("bad_value", format!("{A0}/text")));
    assert_eq!(act("close } alone"), ("bad_value", format!("{A0}/text")));
    assert_eq!(act(&"x".repeat(200)), ("bad_value", format!("{A0}/text")));
    assert_eq!(
        refused(&with_vars(
            "",
            r#"{"type":"act.text","text":"hi","seconds":61}"#
        )),
        ("bad_value", format!("{A0}/seconds"))
    );
}

#[test]
fn unit_variables_and_the_blocks_that_use_them_are_read() {
    let hero = UnitRef {
        var: 0,
        player: None,
    };
    let scout = |player| UnitRef {
        var: 1,
        player: Some(player),
    };
    let d = parse_document(
        with_vars(
            r#"{"type":"cond.unit.alive","unit":"Hero","alive":false},
               {"type":"cond.unit.in","unit":{"var":"Scout","player":"P2"},"location":1},
               {"type":"cond.unit.type","unit":"Scout","is":"workers"},
               {"type":"cond.unit.owner","unit":"Hero","player":"Neutral"},
               {"type":"cond.unit.hp","unit":"Hero","cmp":"atMost","n":50,"percent":true},
               {"type":"cond.unit.mana","unit":"Hero","cmp":"atLeast","n":{"var":"wave"}},
               {"type":"cond.unit.same","unit":"Hero","other":"Scout"}"#,
            r#"{"type":"act.uvar.set","var":"Hero","pick":"nearest","units":{"unit":0,"player":"P1","location":1}},
               {"type":"act.uvar.copy","var":"Scout","from":"Hero"},
               {"type":"act.uvar.clear","var":{"var":"Scout","player":"P4"}},
               {"type":"act.create","count":{"var":"wave"},"unit":0,"location":1,"player":"Current","keep":"Hero"},
               {"type":"act.kill","units":{"var":"Scout","player":"P2"}},
               {"type":"act.give","units":{"var":"Hero"},"to":"Neutral"},
               {"type":"act.location","location":1,"to":{"var":"Hero"}},
               {"type":"act.hp","units":{"var":"Hero"},"mod":"set","n":50,"percent":true},
               {"type":"act.mana","units":{"unit":"any","player":"All"},"mod":"add","n":255},
               {"type":"act.order","units":{"var":"Hero"},"order":"stop"},
               {"type":"act.order","units":{"var":"Hero"},"order":"move","location":1},
               {"type":"act.order","units":{"var":"Hero"},"order":"attack","location":0},
               {"type":"act.order","units":{"var":"Hero"},"order":"attack","target":"Scout"},
               {"type":"act.order","units":{"var":"Hero"},"order":"follow","target":{"var":"Scout","player":"P2"}}"#,
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        d.unit_vars,
        [
            UnitVar {
                name: "Hero".into(),
                per_player: false
            },
            UnitVar {
                name: "Scout".into(),
                per_player: true
            }
        ]
    );
    let t = &d.triggers[0];
    assert_eq!(
        t.conditions[0],
        Condition::UnitAlive {
            unit: hero,
            alive: false
        }
    );
    assert_eq!(
        t.conditions[1],
        Condition::UnitIn {
            unit: scout(Who::P(1)),
            location: 1
        }
    );
    assert_eq!(
        t.conditions[2],
        Condition::UnitType {
            unit: scout(Who::Current),
            is: UnitFilter::Workers
        }
    );
    assert_eq!(
        t.conditions[6],
        Condition::UnitSame {
            unit: hero,
            other: scout(Who::Current)
        }
    );
    assert!(matches!(
        t.actions[0],
        Action::UvarSet {
            pick: Pick::Nearest,
            ..
        }
    ));
    assert_eq!(
        t.actions[3],
        Action::Create {
            count: Num::Var(VarRef {
                var: 0,
                player: None
            }),
            unit: 0,
            location: 1,
            player: Who::Current,
            keep: Some(hero)
        }
    );
    assert_eq!(t.actions[4], Action::Kill(Units::Var(scout(Who::P(1)))));
    assert_eq!(
        t.actions[5],
        Action::Give {
            units: Units::Var(hero),
            to: Who::Neutral
        }
    );
    let orders: Vec<Order> = t.actions[9..]
        .iter()
        .map(|a| match a {
            Action::Order { order, .. } => *order,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        orders,
        [
            Order::Stop,
            Order::Move(1),
            Order::AttackAt(0),
            Order::AttackUnit(scout(Who::Current)),
            Order::Follow(scout(Who::P(1)))
        ]
    );
    assert_eq!(
        orders.iter().map(|o| o.id()).collect::<Vec<u8>>(),
        [2, 3, 8, 8, 6]
    );
}

#[test]
fn unit_block_mistakes_are_refused() {
    let act = |a: &str| refused(&with_vars("", a));
    let order = |rest: &str| {
        act(&format!(
            r#"{{"type":"act.order","units":{{"var":"Hero"}}{rest}}}"#
        ))
    };
    assert_eq!(
        order(r#","order":"dance""#),
        ("bad_value", format!("{A0}/order"))
    );
    assert_eq!(
        order(r#","order":"move""#),
        ("missing_field", format!("{A0}/location"))
    );
    assert_eq!(
        order(r#","order":"stop","location":1"#),
        ("unknown_field", format!("{A0}/location"))
    );
    assert_eq!(
        order(r#","order":"attack","location":1,"target":"Hero""#),
        ("bad_value", format!("{A0}/target"))
    );
    assert_eq!(
        order(r#","order":"attack""#),
        ("missing_field", format!("{A0}/location"))
    );
    assert_eq!(
        order(r#","order":"follow","location":1"#),
        ("unknown_field", format!("{A0}/location"))
    );
    assert_eq!(
        act(r#"{"type":"act.give","units":{"var":"Hero"},"to":"All"}"#),
        ("bad_value", format!("{A0}/to"))
    );
    assert_eq!(
        act(r#"{"type":"act.location","location":0,"to":{"var":"Hero"}}"#),
        ("bad_value", format!("{A0}/location"))
    );
    assert_eq!(
        act(r#"{"type":"act.hp","units":{"var":"Hero"},"mod":"divide","n":2}"#),
        ("bad_value", format!("{A0}/mod"))
    );
    assert_eq!(
        act(r#"{"type":"act.uvar.set","var":"Hero","pick":"best","units":{"var":"Hero"}}"#),
        ("bad_value", format!("{A0}/pick"))
    );
    // A global unit variable takes no player (UV-02).
    assert_eq!(
        act(r#"{"type":"act.uvar.clear","var":{"var":"Hero","player":"P1"}}"#),
        ("unknown_field", format!("{A0}/var/player"))
    );
    assert_eq!(
        act(r#"{"type":"act.uvar.clear","var":"wave"}"#),
        ("unknown_name", format!("{A0}/var"))
    );
    assert_eq!(
        act(r#"{"type":"act.move","units":{"var":"Hero"}}"#),
        ("missing_field", format!("{A0}/location"))
    );
    assert_eq!(
        act(r#"{"type":"act.remove","units":{"var":"Hero"},"location":1}"#),
        ("unknown_field", format!("{A0}/location"))
    );
    assert_eq!(
        act(r#"{"type":"act.invincible","units":{"var":"Hero"},"on":true}"#),
        ("unsupported", format!("{A0}/type"))
    );
}
