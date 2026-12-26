//! Profiles and benchmark results read from each format: known weights,
//! hotspots, flame-graph layout, unknown symbols, malformed and oversized
//! input, and comparisons that refuse unequal inputs.

use ide_profiling::bench::{self, Framework};
use ide_profiling::{Format, MAX_CAPTURE_BYTES, MAX_DEPTH, Profile, UNKNOWN, Unit, compare, read};

fn hot(p: &Profile, name: &str) -> (u64, u64) {
    p.hotspots(usize::MAX)
        .into_iter()
        .find(|h| p.frame(h.frame).name == name)
        .map(|h| (h.self_weight, h.total_weight))
        .unwrap_or_else(|| panic!("no {name}"))
}

/// `main` calls `a` (which calls `b`, `c`, and itself) and `d`.
const FOLDED: &str = "\
main;a;b 3
main;a;c 2
main;d 5
main;a;a;b 1
";

#[test]
fn folded_stacks_give_known_weights_and_hotspots() {
    let p = read(FOLDED.as_bytes(), "x.folded").unwrap();
    assert_eq!((p.format, p.unit), (Format::Folded, Unit::Samples));
    assert_eq!(p.total(), 11);
    assert_eq!(p.stacks, 4);
    assert_eq!(p.dropped, 0);
    assert_eq!(hot(&p, "main"), (0, 11));
    // `a` recurses: its total counts each sample once.
    assert_eq!(hot(&p, "a"), (0, 6));
    assert_eq!(hot(&p, "b"), (4, 4));
    assert_eq!(hot(&p, "d"), (5, 5));
    let top: Vec<_> = p
        .hotspots(3)
        .iter()
        .map(|h| p.frame(h.frame).name.clone())
        .collect();
    assert_eq!(top, ["d", "b", "c"]);
}

#[test]
fn the_flame_graph_lays_children_out_inside_their_parent() {
    let p = read(FOLDED.as_bytes(), "x.folded").unwrap();
    let (rects, more) = p.flame(0.0);
    assert!(!more);
    let name = |r: &ide_profiling::FlameRect| p.frame(p.nodes[r.node as usize].frame).name.clone();
    let at = |n: &str, depth: u32| {
        rects
            .iter()
            .find(|r| name(r) == n && r.depth == depth)
            .copied()
            .unwrap()
    };
    assert_eq!((at("all", 0).x, at("all", 0).width), (0, 11));
    assert_eq!((at("main", 1).x, at("main", 1).width), (0, 11));
    // Children by name: a (6) then d (5).
    assert_eq!((at("a", 2).x, at("a", 2).width), (0, 6));
    assert_eq!((at("d", 2).x, at("d", 2).width), (6, 5));
    assert_eq!((at("a", 3).x, at("a", 3).width), (0, 1));
    assert_eq!((at("b", 3).x, at("b", 3).width), (1, 3));
    // Every child fits in its parent.
    for r in &rects {
        if let Some(parent) = p.nodes[r.node as usize].parent {
            let pr = rects.iter().find(|x| x.node == parent).unwrap();
            assert!(r.x >= pr.x && r.x + r.width <= pr.x + pr.width);
        }
    }
    // A minimum width leaves narrow nodes out.
    let (wide, _) = p.flame(0.2);
    assert!(wide.iter().all(|r| r.width >= 3));
    let path: Vec<_> = p
        .path(at("b", 4).node)
        .iter()
        .map(|f| p.frame(*f).name.clone())
        .collect();
    assert_eq!(path, ["main", "a", "a", "b"]);
}

#[test]
fn unnamed_frames_are_unknown_never_guessed() {
    let p = read(b"main;0x7f3a00ff;?? 2\nmain;[unknown] 1\n", "x.folded").unwrap();
    assert_eq!(hot(&p, UNKNOWN), (3, 3));
    let unknown = p.frames.iter().find(|f| f.name == UNKNOWN).unwrap();
    assert!(!unknown.known && unknown.file.is_none() && unknown.line.is_none());
    assert!(p.frames.iter().all(|f| !f.name.starts_with("0x")));
}

const CHROME: &str = r#"{
  "nodes": [
    {"id": 1, "callFrame": {"functionName": "(root)", "url": "", "lineNumber": -1}, "children": [2, 5]},
    {"id": 2, "callFrame": {"functionName": "main", "url": "file:///w/app.js", "lineNumber": 0}, "children": [3, 4]},
    {"id": 3, "callFrame": {"functionName": "hot", "url": "file:///w/app.js", "lineNumber": 9}},
    {"id": 4, "callFrame": {"functionName": "", "url": "", "lineNumber": -1}},
    {"id": 5, "callFrame": {"functionName": "(garbage collector)", "url": "", "lineNumber": -1}}
  ],
  "startTime": 1000, "endTime": 1500,
  "samples": [3, 3, 4, 5, 3],
  "timeDeltas": [0, 100, 100, 100, 100]
}"#;

#[test]
fn a_chrome_profile_has_time_weights_locations_and_unknowns() {
    let p = read(CHROME.as_bytes(), "CPU.cpuprofile").unwrap();
    assert_eq!(
        (p.format, p.unit),
        (Format::ChromeCpuProfile, Unit::Nanoseconds)
    );
    // Five samples of 100 µs each.
    assert_eq!(p.total(), 500_000);
    assert_eq!(p.duration_ns, Some(500_000));
    assert_eq!(hot(&p, "hot"), (300_000, 300_000));
    assert_eq!(hot(&p, "main"), (0, 400_000));
    let hot_frame = p.frames.iter().find(|f| f.name == "hot").unwrap();
    assert_eq!(hot_frame.file.as_deref(), Some("file:///w/app.js"));
    assert_eq!(hot_frame.line, Some(10), "one-based");
    assert_eq!(hot(&p, UNKNOWN).0, 100_000);
    let gc = p
        .frames
        .iter()
        .find(|f| f.name == "(garbage collector)")
        .unwrap();
    assert!(gc.file.is_none(), "pseudo-frames have no location");
    assert!(!p.frames.iter().any(|f| f.name == "(root)"));
}

#[test]
fn speedscope_sampled_and_evented_profiles_read() {
    let sampled = r#"{"$schema": "https://www.speedscope.app/file-format-schema.json",
      "shared": {"frames": [{"name": "main", "file": "a.py", "line": 3}, {"name": "work", "file": "a.py", "line": 9}]},
      "profiles": [{"type": "sampled", "name": "MainThread", "unit": "milliseconds", "startValue": 0, "endValue": 3,
                    "samples": [[0, 1], [0, 1], [0]], "weights": [1, 1, 1]}]}"#;
    let p = read(sampled.as_bytes(), "p.json").unwrap();
    assert_eq!((p.format, p.unit), (Format::Speedscope, Unit::Nanoseconds));
    assert_eq!(p.name.as_deref(), Some("MainThread"));
    assert_eq!(hot(&p, "work"), (2_000_000, 2_000_000));
    assert_eq!(hot(&p, "main"), (1_000_000, 3_000_000));
    let evented = r#"{"$schema": "https://www.speedscope.app/file-format-schema.json",
      "shared": {"frames": [{"name": "main"}, {"name": "work"}]},
      "profiles": [{"type": "evented", "unit": "none", "startValue": 0, "endValue": 10,
                    "events": [{"type": "O", "frame": 0, "at": 0}, {"type": "O", "frame": 1, "at": 2},
                               {"type": "C", "frame": 1, "at": 8}, {"type": "C", "frame": 0, "at": 10}]}]}"#;
    let p = read(evented.as_bytes(), "p.json").unwrap();
    assert_eq!(p.unit, Unit::Samples);
    assert_eq!(hot(&p, "work"), (6, 6));
    assert_eq!(hot(&p, "main"), (4, 10));
}

#[test]
fn malformed_captures_are_refused_with_a_reason() {
    for (bytes, name, why) in [
        (&b""[..], "x", "empty"),
        (b"just some text\n", "x", "folded-stack form"),
        (b"{not json", "x.cpuprofile", "not a Chrome CPU profile"),
        (b"[1,2]", "x.json", "array"),
        (b"\xff\xfe", "x", "UTF-8"),
        (
            br#"{"nodes": [{"id": 1, "callFrame": {"functionName": "a"}, "children": [9]}], "samples": [1]}"#,
            "x.cpuprofile",
            "does not exist",
        ),
        (
            br#"{"nodes": [{"id": 1, "callFrame": {"functionName": "a"}, "children": [2]},
                           {"id": 2, "callFrame": {"functionName": "b"}, "children": [1]}], "samples": [1]}"#,
            "x.cpuprofile",
            "cycle",
        ),
        (
            br#"{"nodes": [{"id": 1, "callFrame": {"functionName": "a"}}], "samples": [7]}"#,
            "x.cpuprofile",
            "does not exist",
        ),
        (
            br#"{"$schema": "speedscope", "shared": {"frames": [{"name": "a"}]},
                 "profiles": [{"type": "evented", "unit": "none", "startValue": 0, "endValue": 2,
                 "events": [{"type": "O", "frame": 0, "at": 0}, {"type": "C", "frame": 0, "at": 1}, {"type": "C", "frame": 0, "at": 2}]}]}"#,
            "x.json",
            "close event",
        ),
        (
            br#"{"$schema": "speedscope", "shared": {"frames": []},
                 "profiles": [{"type": "sampled", "unit": "none", "samples": [[3]], "weights": [1]}]}"#,
            "x.json",
            "frame 3",
        ),
    ] {
        let e = read(bytes, name).unwrap_err();
        assert!(e.0.contains(why), "{name}: {e}");
    }
}

#[test]
fn oversized_and_deep_captures_are_bounded() {
    let huge = vec![b'a'; MAX_CAPTURE_BYTES + 1];
    assert!(read(&huge, "x").unwrap_err().0.contains("at most"));
    // A stack deeper than the bound is cut, and the cut is counted.
    let deep = (0..MAX_DEPTH + 10)
        .map(|i| format!("f{i}"))
        .collect::<Vec<_>>()
        .join(";");
    let p = read(format!("{deep} 1\nmain 1\n").as_bytes(), "x").unwrap();
    assert_eq!(p.total(), 2);
    assert_eq!(p.dropped, 1);
    // Bad lines among good ones are counted, not fatal.
    let p = read(b"main 1\nbroken line\nmain;x nope\n", "x").unwrap();
    assert_eq!((p.total(), p.dropped), (1, 2));
}

#[test]
fn profiles_compare_by_share_only_when_they_count_the_same_thing() {
    let a = read(b"main;a 8\nmain;b 2\n", "a").unwrap();
    let b = read(b"main;a 2\nmain;b 8\n", "b").unwrap();
    let d = compare(&a, &b).unwrap();
    assert_eq!(d[0].name, "a");
    assert!((d[0].before - 0.8).abs() < 1e-9 && (d[0].after - 0.2).abs() < 1e-9);
    let c = read(CHROME.as_bytes(), "c.cpuprofile").unwrap();
    let e = compare(&a, &c).unwrap_err();
    assert!(e.0[0].contains("samples") && e.0[0].contains("ns"), "{e}");
}

const GOOGLE: &str = r#"{
  "context": {"host_name": "box", "num_cpus": 8, "mhz_per_cpu": 3000, "cpu_scaling_enabled": false,
              "library_build_type": "release", "executable": "./bench"},
  "benchmarks": [
    {"name": "BM_Parse", "run_name": "BM_Parse", "run_type": "iteration", "iterations": 1000, "real_time": 2.5, "time_unit": "us"},
    {"name": "BM_Lex", "run_name": "BM_Lex", "run_type": "iteration", "iterations": 10, "real_time": 900, "time_unit": "ns"},
    {"name": "BM_Lex_mean", "run_name": "BM_Lex", "run_type": "aggregate", "aggregate_name": "mean", "real_time": 1000, "time_unit": "ns"},
    {"name": "BM_Lex_median", "run_name": "BM_Lex", "run_type": "aggregate", "aggregate_name": "median", "real_time": 990, "time_unit": "ns"},
    {"name": "BM_Lex_stddev", "run_name": "BM_Lex", "run_type": "aggregate", "aggregate_name": "stddev", "real_time": 20, "time_unit": "ns"}
  ]
}"#;

#[test]
fn google_benchmark_results_keep_their_context() {
    let run = bench::read(GOOGLE.as_bytes(), "parser", None).unwrap();
    assert_eq!(run.framework, Framework::GoogleBenchmark);
    assert_eq!(run.metadata.workload, "parser");
    assert_eq!(run.metadata.environment["host_name"], "box");
    assert_eq!(run.metadata.config["library_build_type"], "release");
    let parse = run.results.iter().find(|r| r.name == "BM_Parse").unwrap();
    assert_eq!(parse.mean_ns, 2500.0);
    assert_eq!(parse.samples, Some(1000));
    // Aggregates replace the iteration entry.
    let lex: Vec<_> = run.results.iter().filter(|r| r.name == "BM_Lex").collect();
    assert_eq!(lex.len(), 1);
    assert_eq!(
        (lex[0].mean_ns, lex[0].median_ns, lex[0].stddev_ns),
        (1000.0, Some(990.0), Some(20.0))
    );
}

#[test]
fn pytest_and_criterion_results_read() {
    let pytest = r#"{"machine_info": {"node": "box", "python_version": "3.12.1", "system": "Linux",
                     "cpu": {"brand_raw": "Xeon", "count": 4}},
                     "commit_info": {"id": "abc", "dirty": false},
                     "benchmarks": [{"name": "test_sort", "fullname": "t.py::test_sort",
                                     "stats": {"mean": 0.002, "median": 0.0019, "stddev": 0.0001, "rounds": 50}}]}"#;
    let run = bench::read(pytest.as_bytes(), "t.py", None).unwrap();
    assert_eq!(run.framework, Framework::PytestBenchmark);
    assert_eq!(run.results[0].name, "t.py::test_sort");
    assert!((run.results[0].mean_ns - 2_000_000.0).abs() < 1e-3);
    assert_eq!(run.results[0].samples, Some(50));
    assert_eq!(run.metadata.environment["cpu"], "Xeon");
    assert_eq!(run.metadata.config["dirty"], "false");
    let estimates = r#"{"mean": {"confidence_interval": {}, "point_estimate": 1520.5, "standard_error": 3.0},
                        "median": {"point_estimate": 1500.0}, "std_dev": {"point_estimate": 40.0}}"#;
    let run = bench::read(estimates.as_bytes(), "cargo bench", Some("parse/small")).unwrap();
    assert_eq!(run.framework, Framework::Criterion);
    assert_eq!(run.results[0].name, "parse/small");
    assert_eq!(run.results[0].stddev_ns, Some(40.0));
    assert!(bench::read(b"{\"x\": 1}", "w", None).is_err());
    assert!(bench::read(b"[]", "w", None).is_err());
}

#[test]
fn benchmark_runs_compare_only_under_equal_conditions() {
    let before = bench::read(GOOGLE.as_bytes(), "parser", None).unwrap();
    let after_text = GOOGLE
        .replace("\"real_time\": 1000", "\"real_time\": 800")
        .replace("2.5", "2.0");
    let after = bench::read(after_text.as_bytes(), "parser", None).unwrap();
    let deltas = bench::compare(&before, &after).unwrap();
    let lex = deltas.iter().find(|d| d.name == "BM_Lex").unwrap();
    assert!((lex.change + 0.2).abs() < 1e-9);
    assert!(!lex.within_noise);
    // A different machine or a debug build is refused, with each reason.
    let other = GOOGLE
        .replace("\"host_name\": \"box\"", "\"host_name\": \"laptop\"")
        .replace("\"release\"", "\"debug\"");
    let other = bench::read(other.as_bytes(), "parser", None).unwrap();
    let why = bench::compare(&before, &other).unwrap_err();
    assert!(why.0.iter().any(|w| w.contains("host_name")), "{why}");
    assert!(
        why.0.iter().any(|w| w.contains("library_build_type")),
        "{why}"
    );
    // A different workload or framework is refused too.
    let elsewhere = bench::read(GOOGLE.as_bytes(), "lexer", None).unwrap();
    assert!(bench::compare(&before, &elsewhere).unwrap_err().0[0].contains("workloads"));
    let crit = bench::read(
        br#"{"mean": {"point_estimate": 1.0}, "median": {"point_estimate": 1.0}}"#,
        "parser",
        Some("x"),
    )
    .unwrap();
    let why = bench::compare(&before, &crit).unwrap_err();
    assert!(why.0[0].contains("frameworks"), "{why}");
}

/// `jfr print --json --events jdk.ExecutionSample` output, cut down: two
/// samples in `Hot.spin` (one truncated), one in `Hot.main`, and an event
/// of another type.
const JFR: &str = r#"{
  "recording": {
    "events": [
      {"type": "jdk.ExecutionSample", "values": {"startTime": "x", "stackTrace": {"truncated": false, "frames": [
        {"method": {"type": {"name": "Hot"}, "name": "spin", "descriptor": "(I)J"}, "lineNumber": 2, "type": "JIT compiled"},
        {"method": {"type": {"name": "Hot"}, "name": "main", "descriptor": "([Ljava/lang/String;)V"}, "lineNumber": 6, "type": "Interpreted"}
      ]}}},
      {"type": "jdk.ExecutionSample", "values": {"stackTrace": {"truncated": true, "frames": [
        {"method": {"type": {"name": "Hot"}, "name": "spin"}, "lineNumber": 2},
        {"method": {"type": {"name": "Hot"}, "name": "main"}, "lineNumber": 6}
      ]}}},
      {"type": "jdk.ExecutionSample", "values": {"stackTrace": {"truncated": false, "frames": [
        {"method": {"type": {"name": "com/acme/App$Inner"}, "name": "run"}, "lineNumber": -1},
        {"method": {"type": {"name": "Hot"}, "name": "main"}, "lineNumber": 6}
      ]}}},
      {"type": "jdk.CPULoad", "values": {"jvmUser": 0.5}}
    ]
  }
}"#;

#[test]
fn java_flight_recorder_samples_read_with_lines_and_truncation() {
    let p = read(JFR.as_bytes(), "rec.json").unwrap();
    assert_eq!((p.format, p.unit), (Format::JfrJson, Unit::Samples));
    assert_eq!(p.total(), 3);
    assert_eq!(p.dropped, 1, "the truncated stack is counted as incomplete");
    let top = p.hotspots(10);
    let spin = top
        .iter()
        .find(|h| p.frame(h.frame).name == "Hot.spin")
        .unwrap();
    assert_eq!((spin.self_weight, spin.total_weight), (2, 2));
    assert_eq!(p.frame(spin.frame).line, Some(2));
    let main = top
        .iter()
        .find(|h| p.frame(h.frame).name == "Hot.main")
        .unwrap();
    assert_eq!(main.total_weight, 3);
    // Packages and nested classes with dots; a negative line is no line.
    let inner = top
        .iter()
        .find(|h| p.frame(h.frame).name == "com.acme.App$Inner.run")
        .unwrap();
    assert_eq!(p.frame(inner.frame).line, None);
    // Not samples: refused with the reason.
    let none = r#"{"recording": {"events": [{"type": "jdk.CPULoad", "values": {}}]}}"#;
    let e = read(none.as_bytes(), "rec.json").unwrap_err();
    assert!(e.0.contains("no execution or allocation samples"), "{e}");
}

#[test]
fn every_thread_of_a_speedscope_file_is_read_under_its_name() {
    let text = r#"{"$schema": "https://www.speedscope.app/file-format-schema.json",
      "shared": {"frames": [{"name": "app!P.Main()"}, {"name": "app!P.Spin(int32)"}]},
      "profiles": [
        {"type": "evented", "name": "Thread (1)", "unit": "milliseconds", "startValue": 0, "endValue": 10,
         "events": [{"type": "O", "frame": 0, "at": 0}, {"type": "O", "frame": 1, "at": 2}, {"type": "C", "frame": 1, "at": 10}, {"type": "C", "frame": 0, "at": 10}]},
        {"type": "evented", "name": "Thread (2)", "unit": "milliseconds", "startValue": 0, "endValue": 4,
         "events": [{"type": "O", "frame": 1, "at": 0}, {"type": "C", "frame": 1, "at": 4}]}
      ]}"#;
    let p = read(text.as_bytes(), "trace.speedscope.json").unwrap();
    let spin = p
        .hotspots(10)
        .into_iter()
        .find(|h| p.frame(h.frame).name == "app!P.Spin(int32)")
        .unwrap();
    // 8 ms on thread 1 and 4 ms on thread 2, counted once each.
    assert_eq!(spin.self_weight, 12_000_000);
    assert!(p.frames.iter().any(|f| f.name == "Thread (2)"));
}

#[test]
fn perf_script_samples_read_with_sources_inlining_and_rust_names() {
    // Three samples by hand in `perf script -F comm,tid,ip,sym,srcline`
    // layout: two in spin (one through an inlined helper), one in main.
    let lines = [
        "hot   100 ",
        "\t    55dd444854c1 _RNvCsb1lSXxzcOsa_3hot4spin",
        "  /w/hot/src/main.rs:5",
        "\t    55dd44485446 _RNvCsb1lSXxzcOsa_3hot4main",
        "  /w/hot/src/main.rs:14",
        "\t    7fb11902a28b __libc_start_main@@GLIBC_2.34",
        "  libc-start.c:128",
        "",
        "hot   100 ",
        "\t    55dd444848d0 _ZN3hot6helper17h0123456789abcdefE",
        "  /w/hot/src/main.rs:20 (inlined)",
        "\t    55dd444848d0 _RNvCsb1lSXxzcOsa_3hot4spin",
        "  /w/hot/src/main.rs:6",
        "\t    55dd44485446 _RNvCsb1lSXxzcOsa_3hot4main",
        "  /w/hot/src/main.rs:14",
        "\t    7fb11902a28b __libc_start_main@@GLIBC_2.34",
        "  libc-start.c:128",
        "",
        "hot   100 ",
        "\t    55dd44485446 _RNvCsb1lSXxzcOsa_3hot4main",
        "  /w/hot/src/main.rs:14",
        "\t    55f669bcb545 [unknown]",
        "  ??:0",
    ];
    let text = lines.join("\n");
    let p = ide_profiling::read(text.as_bytes(), "perf.txt").unwrap();
    assert_eq!(p.format, ide_profiling::Format::PerfScript);
    assert_eq!(p.total(), 3);
    let named = |name: &str| {
        (0..p.frames.len() as u32)
            .filter(|&i| p.frame(i).name == name)
            .collect::<Vec<_>>()
    };
    // spin at two lines: two frames, both demangled and placed.
    let spins = named("hot::spin");
    assert_eq!(spins.len(), 2);
    for &s in &spins {
        assert_eq!(p.frame(s).file.as_deref(), Some("/w/hot/src/main.rs"));
    }
    let helper = named("hot::helper");
    assert_eq!(helper.len(), 1);
    assert_eq!(p.frame(helper[0]).line, Some(20));
    // A frame without a known line keeps no place; an unknown one is unknown.
    let libc = named("__libc_start_main");
    assert_eq!(p.frame(libc[0]).file.as_deref(), Some("libc-start.c"));
    assert!((0..p.frames.len() as u32).any(|i| !p.frame(i).known));
}

/// A V8 sampling heap profile as Node `--heap-prof` writes it: `main`
/// allocates 64 bytes itself and calls `grow` (4096 bytes, and `leaf`
/// with 1024); an unnamed frame holds 32 bytes.
const HEAP: &str = r#"{"head": {"callFrame": {"functionName": "(root)", "scriptId": "0", "url": "", "lineNumber": -1, "columnNumber": -1}, "selfSize": 0, "id": 1, "children": [
  {"callFrame": {"functionName": "main", "scriptId": "1", "url": "file:///w/app.js", "lineNumber": 0, "columnNumber": 0}, "selfSize": 64, "id": 2, "children": [
    {"callFrame": {"functionName": "grow", "scriptId": "1", "url": "file:///w/app.js", "lineNumber": 4, "columnNumber": 2}, "selfSize": 4096, "id": 3, "children": [
      {"callFrame": {"functionName": "leaf", "scriptId": "1", "url": "file:///w/app.js", "lineNumber": 8, "columnNumber": 2}, "selfSize": 1024, "id": 4, "children": []}
    ]}
  ]},
  {"callFrame": {"functionName": "", "scriptId": "0", "url": "", "lineNumber": -1, "columnNumber": -1}, "selfSize": 32, "id": 5, "children": []},
  {"callFrame": {"functionName": "(V8 API)", "scriptId": "0", "url": "", "lineNumber": -1, "columnNumber": -1}, "selfSize": 0, "id": 6, "children": []}
]}, "samples": [{"size": 64, "nodeId": 2, "ordinal": 1}]}"#;

#[test]
fn a_heap_profile_has_byte_weights_and_is_not_compared_with_cpu() {
    let p = read(HEAP.as_bytes(), "Heap.heapprofile").unwrap();
    assert_eq!((p.format, p.unit), (Format::V8HeapProfile, Unit::Bytes));
    assert_eq!(p.total(), 64 + 4096 + 1024 + 32);
    assert_eq!(hot(&p, "grow"), (4096, 4096 + 1024));
    assert_eq!(hot(&p, "main"), (64, 64 + 4096 + 1024));
    assert_eq!(hot(&p, UNKNOWN).0, 32);
    let leaf = p.frames.iter().find(|f| f.name == "leaf").unwrap();
    assert_eq!(leaf.line, Some(9), "one-based");
    assert!(!p.frames.iter().any(|f| f.name == "(root)"));
    // Told apart by content, whatever the file is called.
    assert_eq!(
        read(HEAP.as_bytes(), "capture.json").unwrap().format,
        Format::V8HeapProfile
    );
    // Bytes are never compared with time.
    let cpu = read(CHROME.as_bytes(), "CPU.cpuprofile").unwrap();
    let why = compare(&p, &cpu).unwrap_err().to_string();
    assert!(why.contains("bytes"), "{why}");
    // Comparing two heap profiles works.
    assert!(compare(&p, &p).is_ok());
}

#[test]
fn malformed_and_empty_heap_profiles_are_refused() {
    let empty = r#"{"head": {"callFrame": {"functionName": "(root)", "url": "", "lineNumber": -1}, "selfSize": 0, "children": []}, "samples": []}"#;
    let e = read(empty.as_bytes(), "x.heapprofile").unwrap_err().0;
    assert!(e.contains("no sampled allocations"), "{e}");
    let e = read(br#"{"head": {"selfSize": 3}}"#, "x.heapprofile")
        .unwrap_err()
        .0;
    assert!(e.contains("not a V8 sampling heap profile"), "{e}");
    // Nesting deeper than the JSON reader allows is refused, not recursed.
    let deep = format!(
        "{{\"head\": {}{}}}",
        "{\"callFrame\": {\"functionName\": \"f\"}, \"selfSize\": 1, \"children\": [".repeat(300),
        "]}".repeat(300)
    );
    assert!(read(deep.as_bytes(), "x.heapprofile").is_err());
}

const JFR_ALLOC: &str = r#"{
  "recording": {
    "events": [
      {"type": "jdk.ObjectAllocationSample", "values": {
        "startTime": "2026-12-23T08:36:02.100000000Z",
        "eventThread": {"javaName": "main", "osName": "main"},
        "objectClass": {"name": "[B"}, "weight": 3000,
        "stackTrace": {"truncated": false, "frames": [
          {"method": {"type": {"name": "Alloc"}, "name": "allocateBuffers"}, "lineNumber": 5},
          {"method": {"type": {"name": "Alloc"}, "name": "main"}, "lineNumber": 14}
        ]}}},
      {"type": "jdk.ObjectAllocationSample", "values": {
        "startTime": "2026-12-23T08:36:02.200000000Z",
        "eventThread": {"javaName": "worker"},
        "objectClass": {"name": "java/util/ArrayList"}, "weight": 1000,
        "stackTrace": {"truncated": false, "frames": [
          {"method": {"type": {"name": "Alloc"}, "name": "main"}, "lineNumber": 14}
        ]}}},
      {"type": "jdk.GarbageCollection", "values": {
        "startTime": "2026-12-23T08:36:02.300000000Z", "duration": "PT0.004S",
        "eventThread": {"javaName": null, "osName": "VM Thread"},
        "name": "G1New", "cause": "G1 Evacuation Pause"}},
      {"type": "jdk.JavaMonitorEnter", "values": {
        "startTime": "2026-12-23T08:36:02.250000000Z", "duration": "PT0.131S",
        "eventThread": {"javaName": "worker"},
        "monitorClass": {"name": "java/lang/Object"},
        "stackTrace": {"truncated": false, "frames": [
          {"method": {"type": {"name": "Alloc"}, "name": "lambda$contend$0"}, "lineNumber": 7}
        ]}}}
    ]
  }
}"#;

#[test]
fn flight_recorder_allocations_read_as_bytes_with_classes_threads_and_a_timeline() {
    let p = read(JFR_ALLOC.as_bytes(), "rec.json").unwrap();
    assert_eq!((p.format, p.unit), (Format::JfrJson, Unit::Bytes));
    assert_eq!(p.total(), 4000);
    let top = p.hotspots(10);
    assert_eq!(p.frame(top[0].frame).name, "new byte[]");
    assert_eq!(top[0].self_weight, 3000);
    assert!(
        top.iter()
            .any(|h| p.frame(h.frame).name == "new java.util.ArrayList")
    );
    let threads: Vec<(&str, u64)> = p
        .threads
        .iter()
        .map(|t| (t.name.as_str(), t.weight))
        .collect();
    assert_eq!(threads, [("main", 3000), ("worker", 1000)]);
    // In time order, from the first event; the lock wait keeps its stack.
    assert_eq!(p.timeline.len(), 2);
    assert_eq!(p.timeline[0].kind, ide_profiling::EventKind::LockWait);
    assert_eq!(p.timeline[0].start_ns, 150_000_000);
    assert_eq!(p.timeline[0].duration_ns, 131_000_000);
    assert_eq!(p.timeline[0].detail, "java.lang.Object");
    assert_eq!(p.timeline[0].thread.as_deref(), Some("worker"));
    assert_eq!(
        p.frame(p.timeline[0].stack[0]).name,
        "Alloc.lambda$contend$0"
    );
    assert_eq!(p.timeline[1].kind, ide_profiling::EventKind::GcPause);
    assert_eq!(p.timeline[1].detail, "G1New: G1 Evacuation Pause");
    assert_eq!(p.timeline[1].thread.as_deref(), Some("VM Thread"));
    // A CPU recording keeps execution samples as the profile even when
    // allocation samples are printed too.
    let both = JFR_ALLOC.replacen(
        "\"events\": [",
        r#""events": [{"type": "jdk.ExecutionSample", "values": {"sampledThread": {"javaName": "main"}, "stackTrace": {"truncated": false, "frames": [{"method": {"type": {"name": "Hot"}, "name": "spin"}, "lineNumber": 2}]}}},"#,
        1,
    );
    let p = read(both.as_bytes(), "rec.json").unwrap();
    assert_eq!((p.unit, p.total()), (Unit::Samples, 1));
    assert_eq!(p.threads[0].name, "main");
    assert_eq!(p.timeline.len(), 2);
}

#[test]
fn memray_speedscope_bytes_are_read_and_its_counts_left_out() {
    let text = r#"{"$schema": "https://www.speedscope.app/file-format-schema.json",
      "shared": {"frames": [{"name": "main", "file": "a.py", "line": 6},
                            {"name": "make_buffers", "file": "a.py", "line": 4}]},
      "profiles": [
        {"type": "sampled", "name": "Memory", "unit": "bytes", "startValue": 0, "endValue": 10,
         "samples": [[0, 1], [0]], "weights": [10000000, 500]},
        {"type": "sampled", "name": "Allocations", "unit": "none", "startValue": 0, "endValue": 2,
         "samples": [[0, 1]], "weights": [100]}
      ]}"#;
    let p = read(text.as_bytes(), "memray.speedscope.json").unwrap();
    assert_eq!(p.unit, Unit::Bytes);
    assert_eq!(p.total(), 10_000_500);
    assert_eq!(p.frame(p.hotspots(1)[0].frame).name, "make_buffers");
    assert!(p.threads.is_empty(), "one profile names no threads");
}

#[test]
fn perf_samples_name_their_threads() {
    let text =
        "hot 100\n\t1000 spin\n\t  /w/a.rs:3\n\nhot 101\n\t1000 spin\n\nhot 100\n\t1000 spin\n";
    let p = read(text.as_bytes(), "perf.txt").unwrap();
    let threads: Vec<(&str, u64)> = p
        .threads
        .iter()
        .map(|t| (t.name.as_str(), t.weight))
        .collect();
    assert_eq!(threads, [("hot (100)", 2), ("hot (101)", 1)]);
}

#[test]
fn a_huge_timeline_is_bounded_and_counted() {
    let mut text = String::from(
        r#"{"recording": {"events": [{"type": "jdk.ObjectAllocationSample", "values": {"weight": 1, "stackTrace": {"truncated": false, "frames": [{"method": {"type": {"name": "A"}, "name": "b"}}]}}}"#,
    );
    let n = ide_profiling::MAX_EVENTS + 5;
    for i in 0..n {
        text.push_str(&format!(
            r#",{{"type": "jdk.GarbageCollection", "values": {{"startTime": "2026-12-23T08:00:{:02}.{:09}Z", "duration": "PT0.001S", "name": "G1New"}}}}"#,
            (i / 1_000_000) % 60,
            i % 1_000_000_000
        ));
    }
    text.push_str("]}}");
    let p = read(text.as_bytes(), "rec.json").unwrap();
    assert_eq!(p.timeline.len(), ide_profiling::MAX_EVENTS);
    assert_eq!(p.timeline_dropped, 5);
}

/// One sample at a second line of `main` once hid the line that calls the
/// work, and the function was listed twice.
#[test]
fn a_function_that_ran_at_several_lines_is_one_hotspot() {
    let sample = |frames: &str| {
        format!(
            "jdk.ExecutionSample {{\n  state = \"STATE_RUNNABLE\"\n  stackTrace = [\n{frames}  ]\n}}\n\n"
        )
    };
    let work = "    Deep.down(int) line: 6\n    Deep.down(int) line: 4\n    Deep.main(String[]) line: 12\n";
    let mut text = sample(work).repeat(9);
    text.push_str(&sample("    Deep.main(String[]) line: 13\n"));
    let p = read(text.as_bytes(), "deep.txt").unwrap();
    let listed: Vec<_> = (p.hotspots(usize::MAX).iter())
        .map(|h| {
            let f = p.frame(h.frame);
            (f.name.as_str(), f.line, h.self_weight, h.total_weight)
        })
        .collect();
    // `main` is on all ten stacks and `down` once on each of its nine,
    // though it called itself from another line.
    assert_eq!(
        listed,
        [("Deep.down", Some(6), 9, 9), ("Deep.main", Some(12), 1, 10),]
    );
}

/// V8's line is where a function starts: two of the same name stay two.
#[test]
fn functions_of_the_same_name_in_a_v8_profile_stay_apart() {
    let node = |id: u32, line: u32, children: &str| {
        format!(
            r#"{{"id":{id},"callFrame":{{"functionName":"run","scriptId":"1","url":"file:///a.js","lineNumber":{line},"columnNumber":0}},"children":[{children}]}}"#
        )
    };
    let text = format!(
        r#"{{"nodes":[{{"id":1,"callFrame":{{"functionName":"(root)","scriptId":"0","url":"","lineNumber":-1,"columnNumber":-1}},"children":[2,3]}},{},{}],"startTime":0,"endTime":30,"samples":[2,3,3],"timeDeltas":[10,10,10]}}"#,
        node(2, 4, ""),
        node(3, 9, "")
    );
    let p = read(text.as_bytes(), "a.cpuprofile").unwrap();
    let runs = (p.hotspots(usize::MAX).iter())
        .filter(|h| p.frame(h.frame).name == "run")
        .count();
    assert_eq!(runs, 2);
}
