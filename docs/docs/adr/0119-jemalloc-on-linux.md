# 0119: jemalloc as the allocator of the Linux programs

- Status: **Accepted** by the owner on 2026-12-28, on condition of integration and long verification ([decision](../roadmap/phase-4h-validation.md#p4h-008-owner)). What is verified so far is [in the ledger](../roadmap/phase-4h-validation.md#p4h-006-integrated).
- Date: 2026-12-28
- Builds on [0064](./0064-unsafe-rust-exception-policy.md). Evidence: [allocators compared](../roadmap/phase-4h-validation.md#p4h-006-compared), [the integrated build](../roadmap/phase-4h-validation.md#p4h-006-integrated).

## Context

Sorite allocates in many threads: the window, the index, the syntax trees, the terminal. The C library of Linux keeps what these threads free, in one area for each group of threads, and seldom gives it back to the system. A session that opened large files or indexed a folder stays large for as long as it runs. Settings of the C library were tried first and either cost speed (fewer areas) or saved little.

## Decision

1. **On Linux, Sorite uses jemalloc** through the crate `tikv-jemallocator`. Windows and macOS keep the allocator of the system.
2. **It serves all memory of the program**, also that of C code in it: syntax trees, the renderer, fonts. The crate calls this `unprefixed_malloc_on_supported_platforms`.
3. **Memory that was freed goes back to the system after one second**, by threads of jemalloc's own: `background_thread:true,dirty_decay_ms:1000,muzzy_decay_ms:0`. This is the measured setting; nothing else is tuned.
4. **The settings are compiled in** (`.cargo/config.toml`). Sorite sets no variable for them, so a language server, a task or a tool that it starts sees nothing and keeps its own allocator.
5. **The programs concerned** are `sorite`, which is also the supervisor of agent processes, and `sorite-perf`, which measures its core. The preview host, the workspace host and the frozen WebView build are unchanged.
6. **The way back is a build option.** `cargo build --release -p sorite-desktop --no-default-features --features wgpu` is the same program with the system's allocator. It is also what a comparison is made with.

There is no manual trimming, no second allocator and no tuning for a platform. Each would need its own evidence.

## Rust only, or all memory

| | Rust only | All memory (chosen) |
|---|---|---|
| Large folder, idle | 127 MiB (system: 131) | **101** |
| Files opened and closed again and again | 211 MiB (system: 209) | **177** |
| Who may free what | Two allocators: C code must free what C code allocated | One allocator for the whole program |
| A person's own `MALLOC_CONF` | Not read | Read, as by any program with jemalloc |
| Risk | Small | A library that is loaded with its own symbols first (`RTLD_DEEPBIND`) and hands memory over would mix two allocators |

Syntax trees and the renderer are C and C++ code, so without them the change does little. The GNU C library [documents replacing its functions](https://www.gnu.org/software/libc/manual/html_node/Replacing-malloc.html) in a program, and names those that have to be there. All of them are in the built program: `malloc`, `free`, `calloc`, `realloc`, `aligned_alloc`, `malloc_usable_size`, `memalign`, `posix_memalign`, `pvalloc`, `valloc`.

## Ownership across the boundary to C

- No code of ours frees memory that C allocated, or the other way round. Our own code has no `unsafe` outside the [register](../development/unsafe-exceptions.md), and nothing was added to it: declaring an allocator is safe Rust.
- Third-party crates that call `free` on memory of a C library get the same allocator as that library.
- Libraries loaded later (graphics drivers, input methods) use the program's functions, because the program comes first when names are looked up.
- **Not covered here:** a graphics driver of a manufacturer. This was run with Mesa's software renderer only; drivers belong to the check on physical machines (FINAL-000).

## Dependency

| Question | Answer |
|---|---|
| Crates | `tikv-jemallocator` 0.8.0 and `tikv-jemalloc-sys` 0.8.0, which holds jemalloc 5.4.0 as source. `libc` and `cc` were already in the tree. Nothing is downloaded while building |
| Licence | MIT or Apache 2.0; jemalloc: BSD 2-clause. Both are on the list of `deny.toml`. A release has to carry jemalloc's notice with the others |
| Maintenance | The crate had releases in October 2025, May 2026 and December 2026. jemalloc's repository was archived in 2025 and [opened again by Meta](https://engineering.fb.com/2026/03/02/data-infrastructure/investing-in-infrastructure-metas-renewed-commitment-to-jemalloc/) in March 2026 |
| Size | The program grows from 100.3 to 101.0 MB (0.7 %) |
| Time to build | 27 s on the four processors of the VM, once, beside a build of several minutes. Needs a C compiler and `make` |
| `unsafe` | In the crate and in C, as with the C library's own allocator. None of ours |

If jemalloc stops being maintained, or a fault in it cannot be waited for, the way back is point 6: no data and no file format depend on it.

## Architectures

| Linux on | State |
|---|---|
| x86-64 | The only Linux build that Sorite offers. All measurements are from it |
| 64-bit ARM | Not offered yet, but prepared. The size of a memory page is fixed when jemalloc is built, and a program built for 4 KiB ends at once on a system with 16 or 64 KiB. `.cargo/config.toml` builds for 64 KiB, which runs on all three. Tried with a small program in an emulator: built for 4 KiB it aborts with 16 and 64, built for 64 it runs with 4, 16 and 64 |
| Others | Not offered, not tried |

## Alternatives considered

| Alternative | Why not |
|---|---|
| The C library as it is | Over three hours of the soak test it holds 540 to 608 MiB where jemalloc holds 154 to 159 |
| The C library with fewer areas | One: 20 instead of 8 seconds of processor time to index Arrow. Four: 17 ms at the start, and saves less |
| Trimming by hand (E-05) | Needs `unsafe` of ours, and a rule for when to call it |
| mimalloc | Better with terminal output, but keeps more after large files and many files |
| `LD_PRELOAD` | Every program that Sorite starts would inherit it |

## Consequences

- Sorite has four more threads, which are asleep nearly always.
- Closing large files, a folder or many tabs lowers what the system shows, about a second later.
- Right after work with very large files more is held for that second than before.
- Reports about crashes in a graphics driver should be tried with the build of point 6 as well.

## Validation

- `the_allocator_has_the_settings_of_the_decision` (`apps/desktop/tests/cli.rs`) reads the settings from the built program, with nothing set for it.
- The tests of agent process containment also pass with `sorite` itself as the supervisor.
- `tools/perf/soak.py` runs a real window for hours. Three hours with both allocators, without an error and without steady growth: [the ledger](../roadmap/phase-4h-validation.md#p4h-006-integrated).
