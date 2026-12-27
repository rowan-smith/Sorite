//! What a service's extension declares to run, and what of a call the
//! host accepts (DS-005, ADR 0069).

use std::collections::BTreeMap;

use ide_contracts::{
    ContractError, MAX_COMMAND_ARGS, MAX_COMMAND_BYTES, MAX_RUN_VALUE, ProgramCall, RunFieldKind,
    ServiceClass, ServiceCommand, ServiceFacetValue, ServiceProgram, ServiceRunField,
    ServiceRunType, ServiceTool, check_fields,
};

fn program() -> ServiceProgram {
    ServiceProgram {
        tool: "farm".into(),
        endpoint_args: vec!["--at".into(), "{endpoint}".into()],
        settings_args: Vec::new(),
        tools: Vec::new(),
        refuse_env: vec!["FARM_*".into(), "AT".into()],
        commands: vec![
            ServiceCommand {
                id: "list".into(),
                words: vec!["worker".into(), "list".into()],
                classes: vec![ServiceClass::Inspect],
                refuse: vec!["--at".into(), "-A".into()],
                local: false,
                tool: None,
                then: Vec::new(),
                signs_in: false,
                own_settings: false,
                ends_options: false,
            },
            ServiceCommand {
                id: "replace".into(),
                words: vec!["replace".into()],
                classes: vec![ServiceClass::Operate, ServiceClass::Destroy],
                refuse: Vec::new(),
                local: false,
                tool: None,
                then: Vec::new(),
                signs_in: false,
                own_settings: false,
                ends_options: false,
            },
        ],
    }
}

#[test]
fn the_allowed_place_comes_first_whatever_it_looks_like() {
    let call = ProgramCall::new("list", ["--all", "a b;c $(d)"]);
    for place in ["farm.example", "--at=evil; rm", "{endpoint}"] {
        assert_eq!(
            program().arguments(place, None, &call, &[]).unwrap(),
            ["--at", place, "worker", "list", "--all", "a b;c $(d)"],
            "one argument stays one argument"
        );
    }
    for nowhere in ["", "  "] {
        assert!(matches!(
            program().arguments(nowhere, None, &call, &ServiceClass::ALL),
            Err(ContractError::Denied { .. })
        ));
    }
}

#[test]
fn a_program_reads_sorites_settings_folder_or_does_not_run() {
    let mut p = program();
    p.settings_args = vec!["--settings".into(), "{settings}".into()];
    let call = ProgramCall::new("list", ["x"]);
    assert_eq!(
        p.arguments("here", Some("/own"), &call, &[]).unwrap(),
        ["--settings", "/own", "--at", "here", "worker", "list", "x"]
    );
    assert!(matches!(
        p.arguments("here", None, &call, &[]),
        Err(ContractError::Unavailable { .. })
    ));
}

#[test]
fn a_local_command_gets_no_place_and_still_cannot_name_one() {
    let mut p = program();
    p.settings_args = vec!["--settings={settings}".into()];
    p.commands[0].local = true;
    let call = ProgramCall::new("list", ["x"]);
    for (place, folder) in [("", None), ("here", Some("/own"))] {
        assert_eq!(
            p.arguments(place, folder, &call, &[]).unwrap(),
            ["worker", "list", "x"]
        );
    }
    let elsewhere = ProgramCall::new("list", ["--at=x"]);
    assert!(p.arguments("", None, &elsewhere, &[]).is_err());
}

#[test]
fn a_command_needs_every_class_it_declares() {
    let call = ProgramCall::new("replace", ["x"]);
    for (allowed, ok) in [
        (vec![], false),
        (vec![ServiceClass::Operate], false),
        (vec![ServiceClass::Execute, ServiceClass::Destroy], false),
        (vec![ServiceClass::Operate, ServiceClass::Destroy], true),
    ] {
        assert_eq!(
            program().arguments("here", None, &call, &allowed).is_ok(),
            ok,
            "{allowed:?}"
        );
    }
    assert_eq!(
        program().arguments(
            "here",
            None,
            &ProgramCall::new("rm", ["x"]),
            &ServiceClass::ALL
        ),
        Err(ContractError::Unsupported)
    );
}

#[test]
fn an_argument_cannot_name_another_place() {
    let refused = |arg: &str| {
        program()
            .arguments("here", None, &ProgramCall::new("list", [arg]), &[])
            .is_err()
    };
    for arg in ["--at", "--at=x", "-A", "-Ax", "-A=x", "a\0b"] {
        assert!(refused(arg), "{arg}");
    }
    for arg in ["--attach", "at", "x--at", "--all"] {
        assert!(!refused(arg), "{arg}");
    }
    let many = ProgramCall::new("list", vec!["x"; MAX_COMMAND_ARGS]);
    assert!(program().arguments("here", None, &many, &[]).is_err());
    let long = ProgramCall::new("list", ["x".repeat(MAX_COMMAND_BYTES)]);
    assert!(program().arguments("here", None, &long, &[]).is_err());
}

#[test]
fn variables_that_redirect_a_program_are_refused_in_any_case() {
    let p = program();
    for name in [
        "PATH",
        "Path",
        "HOME",
        "LD_PRELOAD",
        "dyld_insert_libraries",
        "farm_host",
        "at",
    ] {
        assert!(!p.takes_variable(name), "{name}");
    }
    for name in ["PASSWORD", "LD", "ATTACH", "FARM", "é"] {
        assert!(p.takes_variable(name), "{name}");
    }
}

#[test]
fn fields_are_checked_by_what_they_hold() {
    let field = |id: &str, kind, required| ServiceRunField {
        id: id.into(),
        title: id.to_uppercase(),
        kind,
        values: vec![ServiceFacetValue {
            id: "small".into(),
            title: "Small".into(),
        }],
        required,
        hint: None,
    };
    let run = ServiceRunType {
        id: "worker".into(),
        title: "Worker".into(),
        classes: vec![ServiceClass::Execute],
        fields: vec![
            field("name", RunFieldKind::Text, true),
            field("size", RunFieldKind::Choice, false),
            field("file", RunFieldKind::Path, false),
            field("on", RunFieldKind::Flag, false),
            field("lines", RunFieldKind::Lines, false),
        ],
    };
    let check = |pairs: &[(&str, &str)]| {
        let settings: BTreeMap<_, _> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        run.check(&settings)
    };
    assert_eq!(check(&[]), ["NAME is missing"]);
    assert_eq!(check(&[("name", " ")]), ["NAME is missing"]);
    assert!(
        check(&[
            ("name", "a"),
            ("size", "small"),
            ("file", "conf/a.toml"),
            ("on", "true"),
            ("lines", "a\nb"),
        ])
        .is_empty()
    );
    for (id, value) in [
        ("size", "huge"),
        ("on", "yes"),
        ("name", "a\nb"),
        ("name", "a\u{202e}b"),
        ("lines", "a\tb"),
        ("other", "x"),
        ("file", "/etc/passwd"),
        ("file", "a/../../b"),
        ("file", "a\\..\\..\\b"),
        ("file", "C:\\x"),
        ("file", "\\\\host\\share"),
    ] {
        let mut all = vec![("name", "a")];
        all.retain(|(k, _)| *k != id);
        all.push((id, value));
        let problems = check(&all);
        assert!(!problems.is_empty(), "{id} = {value:?}");
    }
    let long = "x".repeat(MAX_RUN_VALUE + 1);
    assert_eq!(check(&[("name", &long)]).len(), 1);
}

fn with_planner() -> ServiceProgram {
    let mut p = program();
    p.tools = vec![ServiceTool {
        tool: "planner".into(),
        env: BTreeMap::from([
            ("FARM_AT".into(), "{endpoint}".into()),
            ("FARM_CONFIG".into(), "{settings}".into()),
            ("FARM_FETCH".into(), "false".into()),
        ]),
    }];
    p.commands.push(ServiceCommand {
        id: "plan".into(),
        words: Vec::new(),
        classes: vec![ServiceClass::Inspect],
        refuse: vec!["--file".into(), "-f".into()],
        local: false,
        tool: Some("planner".into()),
        then: vec!["plan".into(), "--no-clean".into()],
        signs_in: false,
        own_settings: false,
        ends_options: false,
    });
    p
}

#[test]
fn another_program_is_told_where_to_go_by_what_only_sorite_sets() {
    let p = with_planner();
    let call = ProgramCall::new("plan", ["web"]).with_options(["--name", "--colour=no"]);
    assert_eq!(
        p.arguments("here", None, &call, &[]).unwrap(),
        ["--name", "--colour=no", "plan", "--no-clean", "web"],
        "the place is not among its arguments"
    );
    assert_eq!(
        p.variables("plan", "here", Some("/own")).unwrap(),
        [
            ("FARM_AT", "here"),
            ("FARM_CONFIG", "/own"),
            ("FARM_FETCH", "false")
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
    );
    assert!(p.takes_settings());
    assert!(matches!(
        p.variables("plan", "here", None),
        Err(ContractError::Unavailable { .. })
    ));
    assert!(p.variables("list", "here", None).unwrap().is_empty());
    // Nowhere is nowhere for it too.
    assert!(p.arguments(" ", None, &call, &[]).is_err());
}

#[test]
fn options_before_the_last_words_are_options_and_none_that_is_refused() {
    let p = with_planner();
    for wrong in ["remove", "--file=x", "-f", "-fx"] {
        let call = ProgramCall::new("plan", ["web"]).with_options([wrong]);
        assert!(p.arguments("here", None, &call, &[]).is_err(), "{wrong}");
    }
    // A command without such a place takes none.
    let call = ProgramCall::new("list", ["x"]).with_options(["--all"]);
    assert!(p.arguments("here", None, &call, &[]).is_err());
}

/// What comes after `--` is for the program inside, so nothing is refused
/// there. Before it every option is whole: none can take the `--` away.
#[test]
fn a_command_that_starts_another_ends_its_options_first() {
    let mut p = program();
    p.commands.push(ServiceCommand {
        id: "hand".into(),
        words: vec!["hand".into()],
        classes: vec![ServiceClass::Inspect],
        refuse: vec!["--at".into(), "-c".into()],
        local: false,
        tool: None,
        then: Vec::new(),
        signs_in: false,
        own_settings: false,
        ends_options: true,
    });
    let arguments = |p: &ServiceProgram, args: &[&str]| {
        let call = ProgramCall::new("hand", args.iter().copied());
        p.arguments("here", None, &call, &[])
    };
    let good = ["--name=x", "--", "sh", "-c", "--at=there"];
    let all = arguments(&p, &good).unwrap();
    assert!(all.ends_with(&good.map(str::to_owned)), "{all:?}");
    for wrong in [
        &["--at=there", "--", "sh"][..],
        &["--name", "--", "--at=there"],
        &["-n=x", "--", "sh"],
        &["x", "--", "sh"],
        // Without an end nothing is for another program.
        &["sh", "-c"],
        &["--at=there"],
    ] {
        assert!(arguments(&p, wrong).is_err(), "{wrong:?}");
    }
    // Only a command that declares it.
    p.commands.last_mut().unwrap().ends_options = false;
    assert!(arguments(&p, &good).is_err());
}

#[test]
fn numbers_and_files_are_checked_as_they_are_filled_in() {
    let field = |id: &str, kind| ServiceRunField {
        id: id.into(),
        title: id.into(),
        kind,
        values: Vec::new(),
        required: false,
        hint: None,
    };
    let fields = [
        field("count", RunFieldKind::Number),
        field("files", RunFieldKind::Files),
    ];
    let check = |id: &str, value: &str| {
        check_fields("It", &fields, &BTreeMap::from([(id.into(), value.into())]))
    };
    for (id, value) in [
        ("count", "0"),
        ("count", "10000"),
        ("count", " 7 "),
        ("files", "a.yaml\n\nsub/b.yaml"),
    ] {
        assert!(check(id, value).is_empty(), "{value}");
    }
    for (id, value) in [
        ("count", "10001"),
        ("count", "-1"),
        ("count", "+1"),
        ("count", "3; rm"),
        ("count", "000000001"),
        ("files", "a.yaml\n../b.yaml"),
        ("files", "/etc/passwd"),
        ("files", "C:\\x"),
    ] {
        assert_eq!(check(id, value).len(), 1, "{value}");
    }
}
