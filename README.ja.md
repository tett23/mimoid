# mimoid

`mimoid` は、関数型言語に特化した Rust 製のコンパイラバックエンドである。
LLVM に依存せず、LLVM の最適化手法を取り入れながら、純粋関数と不変データを前提にした最適化を突き詰めることを目指す。

[English README](README.md)

英語版が正である。
README.ja.md はその日本語訳である。

## 状態

現在は調査および構想の段階であり、コード生成や最適化の実装はまだない。
設計判断は `docs/adr/` に ADR として記録し、調査のまとめは `docs/research/` に置く。

- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](docs/research/llvm-optimizations-and-purity.md)
- [対象言語とバックエンド構成の調査](docs/research/target-languages-and-backend-architecture.md)

## 対象言語と方針

初期のビルド対象は、次の 3 言語である。

- Emet（[tett23/golem](https://github.com/tett23/golem) 内の関数型言語）
- Haskell
- Scala

これらの言語に対し、可変性のサポートを弱めて純粋関数の割合と不変性の保証を高めることで、不要な分岐や投機的実行を抑えた高速化を狙う。

## 第 1 級ターゲット

`mimoid` は、次の 7 つのターゲットを第 1 級として扱う。

- `x86_64-unknown-linux-gnu`
- `x86_64-unknown-linux-musl`
- `aarch64-unknown-linux-gnu`
- `aarch64-apple-darwin`
- `wasm32-unknown-unknown`
- `wasm32-wasip1`
- `wasm32-wasip2`

## 開発

クローン後、Git のフックを有効化する。

```sh
git config core.hooksPath .githooks
```

pre-commit フックは [adr-guard](https://github.com/tett23/adr-guard) を使い、コミット済みの ADR が書き換えられていないかを検査する。
CI でも同じ検査を行い、ビルドやテストの入力を除く `docs/` 配下またはルートの文書だけを変更した場合は Rust のビルドとテストを省略する。
通常 CI の実行時間予算は 300 秒であり、[docs/budgets.md](docs/budgets.md) に定義している。

ビルドとテストは Cargo で実行する。

```sh
cargo test --all-targets
```

## License

[MIT](LICENSE)
