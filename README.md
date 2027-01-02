# mimoid

`mimoid` is a Rust compiler backend specialized for functional programming languages.
Rather than depending on LLVM, it adopts LLVM optimization techniques while specializing in optimizations built around pure functions and immutable data.

[日本語の README](README.ja.md)

This English version is canonical.
README.ja.md is a Japanese translation of it.

## Status

`mimoid` is an embeddable, pure-Rust compiler backend (`Cargo.toml` `[dependencies]` empty) targeting all nine Tier-1 targets across `mcore-ir v1/v2` (`MCOR`) input and extended Emet.
Its pipeline provides `mCore` and `mSSA` optimizations (DCE, control-flow compaction, integer arithmetic reassociation, and compiler-wide symbol interning), automatic CPS and consolidated bounce-closure trampolines, general `LetRec` and updatable thunks (`TAG_THUNK`), unboxed `Float64`/bitwise/string/mutable primitives, `While`/`Throw`/`TryCatch`, deterministic fuel and depth metering, library emit modes with reachable `AbiManifest` constructors, built-in compile/IR/size profiling (`--profile`, `--profile-json`), and multi-module `MCOR` static linking (`mimoid link`, `--link-mcor`).
With `--proofs <file>`, the language compilers check Lean proofs about mCore functions and TLA+ specifications before they write the output ([specifications](docs/specifications.md)).
Design decisions and invariants are recorded in `docs/adr/`, current behavior in [docs/specifications.md](docs/specifications.md), and upcoming work in [docs/roadmap.md](docs/roadmap.md).

- [Current specification](docs/specifications.md) (in Japanese)
- [Roadmap](docs/roadmap.md) (in Japanese)
- [Survey of LLVM optimization techniques, purity, and weakening mutability](docs/research/llvm-optimizations-and-purity.md) (in Japanese)
- [Survey of target languages and backend architecture](docs/research/target-languages-and-backend-architecture.md) (in Japanese)
- [Survey of optimization techniques and LLVM pass triage](docs/research/optimization-techniques-and-llvm-triage.md) (in Japanese)
- [Draft specification for the mimoid optimizing compiler backend](docs/research/backend-specification-draft.md) (in Japanese)
- [Survey of Haskell and Scala compilation requirements and official compilers](docs/research/haskell-and-scala-compilation-survey.md) (in Japanese)
- [Empirical evaluation of Haskell and Scala PoC integration approaches](docs/research/haskell-and-scala-poc-evaluation.md) (in Japanese)
- [Compilation trial of official GHC and Scala 3 test suites](docs/research/official-testsuite-compilation-trial.md) (in Japanese)
- [Compilation trial of Haskell and Scala 3 OSS libraries](docs/research/oss-libraries-compilation-trial.md) (in Japanese)
- [Experimental evaluation of IR design, optimizations, and using mold as a library](docs/research/ir-optimization-and-mold-evaluation.md) (in Japanese)
- [Catalog of unneeded LLVM IR elements and required mimoid-specific optimizations](docs/research/llvm-ir-unneeded-elements.md) (in Japanese)
- [Summary of mimoid design principles, IR inventory, implemented optimizations, and advantages over LLVM](docs/research/mimoid-ir-optimizations-and-llvm-advantages.md) (in Japanese)
- [Pass-rate report for the six-language E2E benchmark and OSS workloads](docs/research/six-language-e2e-pass-rates.md) (in Japanese)
- [Profiler investigation and optimization candidates for Emet and mimoid](docs/research/emet-and-mimoid-profiler-optimization-candidates.md) (in Japanese)
- [IR optimization, generated code size, and compile-speed baseline](docs/research/ir-optimization-size-and-compile-speed-baseline.md) (in Japanese)
- [Compilation trial of popular libraries in the six languages](docs/research/six-language-popular-library-compilation-trial.md) (in Japanese)
- [Trial of chaining Wasm stacks through JSPI in the Web Workers of WebKit](docs/research/adr-0296-jspi-on-webkit.md) (in Japanese)

When optimization is enabled and fuel metering is disabled, mSSA dead-instruction elimination uses a worklist to remove chains of unused instructions. See [ADR 0044](docs/adr/0044-mssa-worklist-dead-instruction-elimination.md).

## Target Languages and Approach

The verified target languages are:

- Emet (the functional language inside [tett23/golem](https://github.com/tett23/golem))
- Haskell, Scala 3, OCaml 5, F# 8, Koka 3, and Idris 2 (standalone `libpeghs` `b4d5179`-based compiler projects under `languages/` and E2E verified via `MCOR` static linking; see [ADR 0086](docs/adr/0086-integrate-peg-hs-head.md), [ADR 0094](docs/adr/0094-update-peg-hs-head-5c9e704.md), [ADR 0123](docs/adr/0123-update-peg-hs-head-7b924e0.md), [ADR 0141](docs/adr/0141-update-peg-hs-head-4ced2f0.md), [ADR 0154](docs/adr/0154-update-peg-hs-head-758ba17.md), [ADR 0254](docs/adr/0254-update-peg-hs-head-b4d5179.md), and [six-language-e2e-pass-rates.md](docs/research/six-language-e2e-pass-rates.md))

Scala 3 numeric inference follows Scala 3.5.0 for `Int` constants in branches and collection elements. For example, `val x = if b then 1 else 2.0` infers `Double` for `x`. See [ADR 0346](docs/adr/0346-give-int-constants-the-type-of-the-other-branches.md).

For these languages, `mimoid` weakens support for mutability to maximize guarantees of purity and immutability, aiming for faster execution by reducing unnecessary branches and speculative execution.

## Tier-1 Targets

`mimoid` treats the following nine targets as Tier-1:

- `x86_64-unknown-linux-gnu`
- `x86_64-unknown-linux-musl`
- `aarch64-unknown-linux-gnu`
- `aarch64-apple-darwin`
- `x86_64-pc-windows-gnu`
- `x86_64-pc-windows-msvc`
- `wasm32-unknown-unknown`
- `wasm32-wasip1`
- `wasm32-wasip2`

When optimization is enabled and fuel metering is disabled, the Wasm backend emits structured branches and loops for simple control-flow graphs. Other multi-block functions use the dispatcher. See [ADR 0046](docs/adr/0046-wasm-structured-simple-control-flow.md).

A thunk that forces itself is reported with the origin the frontend passes in `FrontendCoreModule.origins`: native and `wasm32-wasip1` executables write that message to standard error and exit with status `70`, and libraries expose `__mimoid_last_error_origin`. Top-level zero-argument functions listed in `FrontendCoreModule.cafs` are evaluated at most once per run in global thunk cells, including across instances that share one memory in multithreaded Wasm output. Executables that return from `main` with an uncaught exception write `mimoid: runtime error 9: uncaught exception` to standard error and exit with status `70`; Windows executables only set the exit status ([ADR 0167](docs/adr/0167-report-uncaught-exceptions.md)). When an exception leaves an exported function of a library, `__mimoid_last_error` returns `9` ([ADR 0193](docs/adr/0193-report-exceptions-that-leave-library-functions.md)). A native library built with `ConcurrencyMode::SingleThread` (the default) may be called from any thread but not from two threads at once: a second thread that enters writes `mimoid: concurrent call into a single-threaded library` to standard error and calls `abort`, so hosts that call in parallel build with `ConcurrencyMode::MultiThread` ([ADR 0194](docs/adr/0194-stop-concurrent-calls-into-single-thread-libraries.md)). See [ADR 0161](docs/adr/0161-report-cyclic-thunk-with-frontend-origin.md), [ADR 0162](docs/adr/0162-caf-global-thunk-cells.md), and [ADR 0168](docs/adr/0168-amend-caf-cells-and-cyclic-origin-lookup.md).

A `BuiltinCall` whose name and argument count are not among the pairs the code generators implement (`BACKEND_BUILTINS`) fails the build with `CompileErrorKind::Lowering` and the message `unknown builtin '<name>' with <n> argument(s)`, instead of becoming the constant `0`. The builtins `__match_fail` and `__assume_fail` stop the program: native and `wasm32-wasip1` executables write `mimoid: runtime error 7: match failure` (or `mimoid: runtime error 8: assumption failed`) to standard error and exit with status `70`. See [ADR 0163](docs/adr/0163-reject-unknown-builtins-and-abort-on-match-failure.md).

Exact integers hold any value of at most `2^32` bits that fits in memory. A computation that exceeds the limit stops the program: native and `wasm32-wasip1` executables write `mimoid: runtime error 6: numeric overflow` to standard error and exit with status `70`. When memory runs out, the message is `mimoid: runtime error 4: out of memory`. Frontends can stop the program with `__numeric_overflow`, `__division_by_zero`, `__integer_out_of_range`, and `__fixed_width_overflow` in the same way. Raw `Div`, `Mod`, and `FloatToInt` never trap and give the same values on every target. See [ADR 0170](docs/adr/0170-report-numeric-failures.md) and [ADR 0185](docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md). Frontends of languages whose characters are Unicode scalar values can stop the program with `__invalid_char` when a number is not one: the message is `mimoid: runtime error 13: character is not a Unicode scalar value`, and the exit status is `70`. See [ADR 0191](docs/adr/0191-stop-on-invalid-characters.md). Frontends stop a program that needs something mimoid does not implement with `__unsupported`, which exception handlers do not catch: the message is `mimoid: runtime error 14: unsupported operation`. See [ADR 0259](docs/adr/0259-stop-on-unsupported-externals.md).

Haskell values at the top level, including argument-less methods and the dictionaries of instances without a context, are evaluated once, on first use, and stay in memory until the program ends or `__mimoid_reset_heap` is called. A value that needs itself stops the program, and a value that ended in an exception is evaluated again. See [ADR 0220](docs/adr/0220-evaluate-haskell-top-level-values-once.md). A handler of Haskell catches only exceptions of its type, and a program that ends with an uncaught exception writes `mimoid: uncaught exception <type>: <message>` to standard error and exits with status `1`, or with the status that `exitWith` was given. See [ADR 0190](docs/adr/0190-check-the-type-of-haskell-exceptions.md).

In the Haskell frontend, `Float` is a type of its own with binary32 results, not an alias of `Double`. `Rational` is an exact fraction of two `Integer`s. See [ADR 0169](docs/adr/0169-make-haskell-float-binary32.md) and [ADR 0188](docs/adr/0188-make-haskell-rational-exact.md).
The fixed-width integers (`Word8` to `Word64`, `Word`, and `Int8` to `Int64`) are also types of their own, which wrap at their width as in GHC. See [ADR 0173](docs/adr/0173-make-haskell-fixed-width-integers-distinct-types.md). `Integer` is an exact integer, distinct from `Int`, and numbers whose type is not determined default to it. See [ADR 0175](docs/adr/0175-make-haskell-integer-exact.md).
Haskell programs can call C functions and give functions to C with `foreign import` and `foreign export`. `mimoid-hs` compiles C files with `--c-source`, finds headers with `--c-include`, and passes `--link-arg` to the C linker. WebAssembly targets are not supported. See [ADR 0184](docs/adr/0184-call-c-functions-from-haskell.md).

Haskell programs on macOS and Linux can start threads with `forkIO`, wait with `MVar` and `threadDelay`, and run other programs with `System.Process`. One thread runs at a time, and another one gets its turn only when a thread waits. Other targets have `MVar`, and the rest throws an exception. See [ADR 0216](docs/adr/0216-run-haskell-threads-and-processes.md).

Haskell type classes are told apart by the module that declares them, so two modules can declare classes of the same name. Class names in the source must be in scope and unambiguous. Callers of `HaskellInterface::resolve_instance` pass qualified class names, such as `Prelude.Eq`. See [ADR 0180](docs/adr/0180-identify-haskell-classes-by-qualified-name.md).

Haskell character and string literals accept every number from `0` to `0x10FFFF`, including surrogates, as GHC does. A `Text` literal replaces a surrogate with `U+FFFD`, and a primitive string literal (`"…"#`) with a character above `0xFF` fails the build. See [ADR 0213](docs/adr/0213-keep-surrogates-in-haskell-literals.md).

Haskell supports stock `Data` derivation for the constructor shapes used by the initial `Data.Data` implementation. The supported reflection and traversal behavior is documented in the [specification](docs/specifications.md).

## Development

After cloning the repository, enable the Git hooks.

```sh
git config core.hooksPath .githooks
```

The pre-commit hook runs [adr-guard](https://github.com/tett23/adr-guard) to verify that committed ADRs have not been modified. CI runs [adr-guard v0.18.0](https://github.com/tett23/adr-guard/releases/tag/v0.18.0).
CI separates document checks (`.github/workflows/docs.yml`) from code builds (`.github/workflows/ci.yml`, running `changes`, `rust`, `build-languages`, `languages`, `haskell-e2e`, and `language-tests` jobs verified by the `ci` gate) and skips build/test jobs when changes touch only non-build documentation files (under `docs/`, root documentation files, or top-level `README*`/`*.md`/`docs/` inside `languages/*/`) or the independent `fuzz/` crate; non-doc changes isolated to specific `languages/<lang>/` crates compile once per `(os, lang)` in `build-languages` and share test binaries without triggering untouched languages or the root `rust` job ([ADR 0479](docs/adr/0479-share-compiled-test-artifacts-across-ci-shards.md)). On PR CI, `ubuntu-latest` runs full `language-tests` and 32 `haskell-e2e` shards while `macos-15` is capped at representative Darwin/ABI shards and `nightly.yml` retains full `macos-15` coverage ([ADR 0480](docs/adr/0480-rightsize-macos-ci-shards-and-linux-offload.md)), with pinned `actions/cache` v6 and `Swatinem/rust-cache` (`main`-only saves) ([ADR 0481](docs/adr/0481-add-rust-build-cache-and-unify-cache-actions.md)). Superseded `ci.yml` runs on both pull requests and `main` branch pushes are cancelled automatically while `nightly.yml`, tag release builds, and `docs.yml` push checks run to completion ([ADR 0478](docs/adr/0478-cancel-superseded-main-ci-runs.md)).
The CI execution budget is 300 seconds, defined in [docs/budgets.md](docs/budgets.md).
After a default-branch `CI` run completes, `.github/workflows/budget-report.yml` also measures total job compute seconds (`<= 3600`) and maximum `macos-15` queue wait seconds (`<= 900`) against [docs/budgets-ci-run.md](docs/budgets-ci-run.md) and records violations in `budget-violation` issues without failing the report job ([ADR 0482](docs/adr/0482-track-ci-total-compute-and-queue-metrics.md)).

Build and run tests with Cargo, build the standalone Emet compiler toolchain (`target/compiler/emetc`) supporting zero-external-linker cross-compilation via `--target` and `--emit`, build the six standalone `libpeghs`-based language compilers under `languages/{haskell,scala3,ocaml,fsharp,koka,idris2}` via `sh scripts/build-languages.sh`, or run coverage-guided fuzzing in the isolated `fuzz/` package via `sh scripts/fuzz.sh --smoke 5`.
To link multiple native object files or external libraries using `rui314/mold` as a Rust library without adding dependencies to the core crate, build and invoke the separate `linker/` (`mimoid-link`) crate via `--linker mold`.
Other language frontends and host embedders can target the binary `mcore-ir v1/v2` (`MCOR`) format via `--input-format mcore-ir`, statically link multiple `MCOR` modules via `mimoid link` or `mimoid compile --link-mcor`, construct `FrontendCoreModule` via the Rust crate API (`CompileOptions::for_embedding`, `compile_frontend_core`, `compile_frontend_cores`, `link_frontend_modules`, `link_mcore_binaries`, `compile_mcore_binary`, `compile_mcore_binaries`, and `AbiManifest`), emit embeddable static or dynamic libraries via `--emit staticlib` and `--emit sharedlib`, or link the optional zero-dependency `c-abi` C interface (`include/mimoid.h`) compiled with `--no-default-features --features c-abi`.

Frontends can pass effect type arguments separately from operation names in MCOR v2. Polymorphic calls carry the instantiated type arguments through to handler selection ([ADR 0456](docs/adr/0456-pass-effect-identity-separately-from-operation-names.md)).

With the Emet frontend enabled, `compile` and `lower-emet` accept one binary Emet AST from a file or standard input using `--input-format ast-cbor`.
The CBOR decoder reads the input incrementally, and `lower-emet` writes MCOR.
Running `mimoid` with no arguments or `mimoid help [<SUBCOMMAND>...]` prints human-readable help, while `mimoid help [<SUBCOMMAND>...] --ai` outputs machine-readable JSON help (`schema_version: "1"`).
The `--no-default-features` build excludes the Emet frontend and its AST decoders.

```sh
cargo test --all-targets
cargo test --locked --all-features --all-targets
cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011 --test binary_mcore_and_crate_api_adr0016 --test host_effects_metering_and_embed_abi_adr0018 --test fuzz_regression_adr0026 --test runtime_and_codegen_speed_adr0027 --test builtin_profiler_adr0028 --test reachable_abi_ctors_adr0029 --test mssa_dce_reassoc_and_valtype_adr0030 --test symbol_interning_speed_adr0031 --test cps_trampoline_consolidation_adr0032
cargo test --manifest-path linker/Cargo.toml --locked
sh scripts/build-compiler.sh
sh scripts/run-benchmarks.sh --quick
sh scripts/fuzz.sh --smoke 5
cargo run --release -- compile benchmarks/workloads.json -o /tmp/workloads.wasm --profile
./target/compiler/emetc examples/showcase.emet -o /tmp/showcase.wasm --target wasm32-wasip2
```

The upstream test tooling is available separately from popular-library compilation sampling. Run `scripts/run-upstream-tests.sh --self-test` for the runner tests, or `scripts/run-upstream-tests.sh inventory SOURCE_ROOT` to check the pinned inventory and local cache markers. The tooling can validate a prepared dependency lock, check separately pinned reference and Mimoid input manifests, and compare recorded test evidence. Execution requires a separate approval manifest and a working isolation backend. See the [upstream test specification](docs/specifications.md#人気ライブラリの上流テスト).

## Release packages

Compiler bundles for Apple Silicon macOS (`.tar.gz`), x86-64 Linux (`.tar.gz`), and x86-64 Windows (`.zip`) are attached to published [GitHub Releases](https://github.com/tett23/mimoid/releases).
The macOS and Linux archives contain the Emet, Haskell, Scala 3, OCaml, F#, Koka, and Idris 2 compiler commands in `bin/`.
The Windows archive currently contains `mimoid.exe` and `mimoid.wasm` while upstream `peg-hs` / `libpeghs` Windows support is pending.
Check each archive against `SHA256SUMS` and refer to its included runtime requirements before running a compiler.

## License

[MIT](LICENSE)
