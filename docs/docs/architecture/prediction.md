---
title: Predictive debugging
---

# Predictive debugging

While the debugger is paused, Sorite shows what the next statements of the paused function will do: values assigned, which way a condition goes, which branch cannot run, what the function returns and where it will fail. It works this out from the source and the values the debugger already shows. **Nothing runs**: no evaluation, no call, no step, no network, and no AI.

It is on by default and works with AI turned off. Turn it off in the Debug panel (**Predict next steps**), for one language there, or in `settings.toml`:

```toml
[prediction]
enabled = true
languages = { rust = false }   # per-language override
```

## What you see

| Display | Meaning |
|---|---|
| `predicted: c = 16` at the end of a line | the value the statement will assign |
| `predicted: condition true` | the condition's outcome |
| Muted, struck-through lines | a branch that will not run |
| `›` in the gutter | the next statement to run |
| `×` in the gutter and `predicted failure: …` | a statement that will panic or throw |
| `predicted return: 5` | the value the function will return |
| `prediction stops: calls are not followed` | where the analysis gives up, and why |

Every note says "predicted" so it is never mistaken for an observed value, and none relies on colour alone. Hovering a note shows the evidence (the observed values used, and that the source matched what was running) and the assumptions. The Debug panel shows the same summary as text. Everything disappears the moment the program resumes, the frame changes, the file is edited or prediction is turned off.

## Why it predicts that (P4-027)

**Prediction details** in the Debug panel also says what each prediction rests on:

- **Inputs of each prediction.** Every name and number a predicted statement uses, with its class: *observed* (the debugger showed it at this stop), *static* (written in the source, or reported by the language's own analyser) or *speculative* (worked out from an earlier prediction, so right only if everything before it was).
- **Predicted state.** Each variable's last predicted value for the rest of the analysed code (16 at most).
- **Reported by the language's analysers.** Diagnostics the language's compiler or analyser already published on the predicted lines, for possible null dereferences, exceptions and resource lifecycle problems. When a value at this stop makes one real (Pyright says `user.upper()` may be on `None`, and `user` is observed as `None`), the status line says that line may fail and why. It stays labelled as the analyser's report, never as a certainty.
- **Suggested breakpoint.** Where the prediction stops (a call, a loop), with **Set Suggested Breakpoint**. That sets your own plain breakpoint, exactly as the gutter does. Nothing is suggested at the line you are already stopped on.

![Paused on line 4 of a Python file. The status says line 6 may fail: possible null dereference (Pyright/reportOptionalMemberAccess), and user is observed as null. Prediction details list the analyser's report, inputs with their classes, the predicted state and a Set Suggested Breakpoint button.](/img/docs/guides/debugging/prediction-hazards-dark.png)

| Language | Diagnostics read as hazards |
|---|---|
| Python | Pyright (and basedpyright) `reportOptionalMemberAccess`, `…Subscript`, `…Call`, `…Iterable`, `…Operand`, `…ContextManager` |
| C# | compiler `CS8600`, `CS8602`, `CS8603`, `CS8604` (nullable); analysers `CA2000`, `CA1001`, `CA2213` (disposal) |
| JavaScript and TypeScript | TypeScript `2531`, `2532`, `2533`, `18047`, `18048`, `18049` (possibly null or undefined) |
| Rust | rustc `unconditional_panic`, `arithmetic_overflow` |
| C and C++ | clang `-Wnull-dereference`, `-Wdivision-by-zero`; clang-tidy `bugprone-use-after-move` |
| Java | none yet: the codes JDT LS sends for null analysis are not verified |

Each language declares its table as data (`LanguageProvider::prediction_hazards`, provider contract 3.28). The host takes at most 64 matching diagnostics of the paused file (an open document's live ones, otherwise what the server last published), keeps those on the predicted path (16 at most) and matches them on the prediction worker. Nothing is run or requested for it: without a running language server, there are simply no hazards. A change in those diagnostics starts a new prediction. Agents get the same inputs, hazards and suggestion in their Predicted evidence record; an agent may set a suggested breakpoint only as its own unconditional breakpoint within its charter.

:::note clangd reports few hazards
clangd turns the Clang static analyser off, so leaks and most null paths in C and C++ are not reported. Only compiler warnings and the clang-tidy checks you enable reach prediction.
:::

## How it works

```mermaid
sequenceDiagram
    participant UI as Desktop
    participant Core as ide-core
    participant W as Prediction worker
    participant P as Language provider
    Core->>Core: stop: frame, locals, document revision
    Core->>W: one job per context (newer cancels older)
    W->>W: read file, compare with hash at launch and build time
    W->>P: predict(source, line, typed locals, limits)
    P-->>W: result or "unknown: reason"
    W-->>Core: result (wakes the UI)
    Core->>Core: keep only if the context is still current
    Core-->>UI: notes for the current file
```

- **Context.** Session, suspend generation, thread, frame, line, file, document revision, provider and the observed locals. A result is shown only while its context is current, and cached (8 entries) by the whole context.
- **One worker at a time.** A new context cancels the running prediction and waits in a single slot; it never queues more.
- **Source match.** The worker reads the file and checks it against the content hash taken at launch and, for a compiled program, the build time. A file with unsaved edits, changed on disk or not part of the program is reported instead of predicted.
- **Typed values only.** The language's provider turns each local the debugger reported into an exact value only when the adapter's type name is one it renders exactly (`int`, `bool`, …) and the text parses exactly. Everything else (strings, objects, floats, `u8` shown as a character) is opaque, and using it stops the prediction.
- **Inspection without side effects.** The debugger lists a frame's locals only when asked. The core asks itself only when the language's debug provider says listing locals runs no program code (lldb-dap and GDB read memory and debug information). debugpy shows values with `repr()`, netcoredbg and js-debug may call property getters, and java-debug calls `toString()`, so for Python, C#, JavaScript and Java prediction waits until you open **Locals**.
- **Limits.** Source size (1 MiB), syntax nodes (20,000), nesting (48), conditions (32), statements (64), integer size (120 bits for Python), annotations (64), value length (48 characters) and time (250 ms). Reaching one ends the prediction and says so.

## What each language models

Each language has its own interpreter over its Tree-sitter syntax, starting at the paused statement and staying in the current function. It follows straight-line code, assignments, `if`/`else` and `return`; it stops at calls, loops (including the end of a loop body), fields, indexing and anything else it does not model. An unknown condition stops it: no branch is guessed.

| | Rust | C# | Python |
|---|---|---|---|
| Values | `i16`…`i128`, `u16`…`u128`, `isize`/`usize`, `bool` | `sbyte`…`ulong`, `bool`, `null` | exact `int`, `bool`, `None` |
| Integers | width and sign from the debugger's type; unsuffixed literals need a typed operand | binary numeric promotion (`byte + byte` is `int`) | arbitrary precision, bounded |
| Overflow | panics or wraps per `overflow-checks`; unknown when that is not known | throws in `checked`, wraps in `unchecked`; outside both, unknown unless `CheckForOverflowUnderflow` is known | none |
| Division | truncates; `/ 0`, `% 0`, `MIN / -1` panic | truncates; `/ 0` throws; `MIN / -1` throws when checked, unknown otherwise (implementation-defined) | `//` floors, `%` takes the divisor's sign; `/` proves only `ZeroDivisionError` |
| Null | none (`Option` is not modelled) | `null` string receiver proves `NullReferenceException` for a few `System.String` members | `None` in arithmetic or ordering proves `TypeError`; a non-dunder attribute proves `AttributeError` |
| Not modelled | macros, `match`, references, shifts, `as`, floats | `char`, floats, `decimal`, nullable value types, shifts, casts | floats, `str`, `**`, shifts, `is` between integers |

| | Java | JavaScript and TypeScript | C and C++ |
|---|---|---|---|
| Values | `byte`, `short`, `int`, `long`, `boolean`, `null` | a `number` while it holds an exact integer (up to 2^53), `boolean`, `null` | standard integer types, `<stdint.h>` types, `size_t`, `bool` |
| Integers | binary numeric promotion; `int` constants narrow when they fit | exact or unknown: a fraction, `-0`, `Infinity`, `NaN` or an inexact result stops it; bitwise operators and shifts work on 32-bit integers | integer promotions and the usual arithmetic conversions (`-1 < 1u` is false) |
| Overflow | always wraps; casts and compound assignment narrow | none (results past 2^53 are unknown) | unsigned wraps; signed overflow is undefined: unknown |
| Division | truncates; `/ 0` and `% 0` throw `ArithmeticException`; `MIN / -1` is `MIN` | exact quotients only; `/ 0` is unknown | truncates; `/ 0` and `MIN / -1` are undefined: unknown |
| Shifts | distance masked (`& 31`, `& 63`) | distance masked (`& 31`) | a negative or too large count, or a negative value, is unknown |
| Null | a no-argument `String` instance method on `null` proves `NullPointerException` | reading a property of `null` proves `TypeError` (with V8's message) | none: nothing proves a crash, so C and C++ never predict a failure |
| Also | casts between integer types; declarations without a value | `let`/`const` block scopes and the temporal dead zone; `&&`, `||`, `??` return an operand; `?:`; TypeScript type-only syntax is ignored | reading an uninitialised local, converting an out-of-range value to a signed type, and falling off the end of a non-void function are unknown; `main` returns 0 |
| Not modelled | `char`, floats, strings, boxed types, `switch` | strings, coercion between types, `undefined`, `BigInt`, `typeof`, getters, generators, `with` | pointers, references, arrays, plain `char`, floats, `static` and `volatile` locals, macros, lambdas |

:::note Assumptions are shown
Build settings are not read yet, so Rust overflow and C# overflow outside an explicit context are reported as unknown. `usize`, C's `long` and `size_t` are taken to be the size used on the computer running Sorite. A Python value whose type debugpy names `int` is taken to be the built-in `int`.
:::

## Testing

- Truth tables per language in each language crate (negative division, overflow by build mode, zero, `MIN / -1`, short circuit around an unknown call, early return, `null`/`None`, unsupported calls, shadowed locals, limits and cancellation).
- `ide-core` `tests/prediction.rs` with the fake adapter: no request other than inspection reaches the adapter, resume hides at once, the guarantee for listing locals, unsaved edits, changed sources, settings, tiny limits, and a slow provider whose superseded result is cancelled and never shown.
- `tests/debug_real.rs` (opt-in): with lldb-dap (Rust and C++), debugpy and netcoredbg, a call is unknown, assignment, branch and return are predicted and then the real steps follow the predicted lines, and a predicted failure is then observed in the program's output (for C++, the division by zero is predicted unknown). `javascript_real.rs` does the same through js-debug.
- `debug_real.rs` `debugpy_and_pyright_forecast_a_none_dereference_that_the_run_confirms` (opt-in): Pyright's warning plus the observed `None` forecast a failure, and the run then raises `AttributeError` on that line. `measure_prediction_step_latency_and_false_forecasts` records step latency with prediction on and off and the forecasts on six controlled programs ([measurements](../roadmap/phase-4-validation.md#p4-027)).
- `predict_real` in `ide-lang-java`, `ide-lang-javascript` and `ide-lang-cpp` (opt-in): dozens of small functions are predicted, then run on a real JVM, Node.js, or compiled with the undefined-behaviour sanitizer, and every predicted result must match.

:::warning Java is not checked step by step
The released java-debug plugin (0.53.1) listens on every network interface, so Sorite refuses to use it ([ADR 0066](../adr/0066-debug-adapter-transports-and-child-sessions.md)). Java predictions are checked against a real JVM instead, until a release with the loopback fix ships.
:::

See [debugging](./debugging.md) for the debugger itself and [ADR 0023](../adr/0023-predictive-debugging.md) for the decision.
