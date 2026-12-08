# mimoid

`mimoid` is a Rust compiler backend specialized for functional programming languages.
Rather than depending on LLVM, it adopts LLVM optimization techniques while specializing in optimizations built around pure functions and immutable data.

[日本語の README](README.ja.md)

This English version is canonical.
README.ja.md is a Japanese translation of it.

## Status

This project is in the research and design stage, with no code generation or optimization passes implemented yet.
Design decisions are recorded as ADRs in `docs/adr/`, and background studies are placed in `docs/research/`.

- [Survey of LLVM optimization techniques, purity, and weakening mutability](docs/research/llvm-optimizations-and-purity.md) (in Japanese)
- [Survey of target languages and backend architecture](docs/research/target-languages-and-backend-architecture.md) (in Japanese)

## Target Languages and Approach

The initial target languages are:

- Emet (the functional language inside [tett23/golem](https://github.com/tett23/golem))
- Haskell
- Scala

For these languages, `mimoid` weakens support for mutability to maximize guarantees of purity and immutability, aiming for faster execution by reducing unnecessary branches and speculative execution.

## Tier-1 Targets

`mimoid` treats the following seven targets as Tier-1:

- `x86_64-unknown-linux-gnu`
- `x86_64-unknown-linux-musl`
- `aarch64-unknown-linux-gnu`
- `aarch64-apple-darwin`
- `wasm32-unknown-unknown`
- `wasm32-wasip1`
- `wasm32-wasip2`

## Development

After cloning the repository, enable the Git hooks.

```sh
git config core.hooksPath .githooks
```

The pre-commit hook runs [adr-guard](https://github.com/tett23/adr-guard) to verify that committed ADRs have not been modified.
CI runs the same check and skips Rust builds and tests when changes touch only `docs/` (excluding build or test inputs) or root documentation files.
The CI execution budget is 300 seconds, defined in [docs/budgets.md](docs/budgets.md).

Build and run tests with Cargo.

```sh
cargo test --all-targets
```

## License

[MIT](LICENSE)
