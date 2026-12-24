# ADR 0167: 捕まえられなかった例外を、実行形式の標準エラー出力と終了コードで知らせる

Status: superseded-pending [{"part":"実装しないことのうち、言語のフロントエンドが作る実行形式の変更について、`mimoid-hs` のネイティブの実行形式が捕まえない例外を知らせる文面と終了コード","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"supplement"},{"part":"言語のフロントエンドが作る実行形式を変えないことに、実行時の失敗の文面と終了コードを足すこと","by":["docs/adr/0234-report-runtime-failures-from-language-executables.md"],"kind":"supplement"}]

## 文脈

Haskell の `error` や、当てはまる節の無いパターン照合は、mimoid では例外として投げられる。
例外を誰も捕まえずに `main` から出ると、ネイティブの実行形式は何も書かずに終了コード `1` で終わる。
利用者には、プログラムが失敗したことも、その種類も分からない。

[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) は循環サンクを、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) は照合の失敗と前提の失敗を、`mimoid: runtime error <値>: <説明>` の文面と終了コード `70` で知らせる。
この ADR は、捕まえられなかった例外を同じ形にそろえる。

## 調査した事項

emet から import した Haskell の関数で、2026-12-22 に確かめた。
バイナリは emet `e8d33d3` のリリースビルド（mimoid `d05d60e8`）である。

| Haskell の定義 | 対象 | 結果 |
| --- | --- | --- |
| `f 0 = error "boom from hs"` に `0` を渡す | aarch64-apple-darwin | 出力なし、終了コード `1` |
| 当てはまる節の無いパターン照合 | aarch64-apple-darwin | 出力なし、終了コード `1` |
| `f 0 = error "boom from hs"` に `0` を渡す | wasm32-wasip1（wasmtime 50.0.1） | wasmtime が `wasm unreachable instruction executed` を出し、終了コード `134` |

mimoid `68d88ab` のコードでは、次のとおりである。

1. ネイティブの入口 `emit_exe_entry` は、`main` から戻った後に `DATA_OFF_EXC_ACTIVE` を調べ、`0` でなければ `exit(1)` を呼ぶ（`crates/mimoid-native/src/aarch64.rs:4636-4643`、`crates/mimoid-native/src/x86_64.rs:4971-4980`）。
2. wasm の入口は、同じ状態で `unreachable` を実行する（`crates/mimoid-wasm/src/wasm/entry.rs:60-67`）。
3. x86_64 の Windows の入口は、`ExitProcess(1)` を呼ぶ（`crates/mimoid-native/src/x86_64.rs:5089-5098`）。
4. emet は、Haskell の入口の関数 `_hs_main` と `mimoid_entry` を取り除いて、Haskell の関数だけを使う（emet `src/haskell_import.rs` の `prepare_primary_core_and_meta`）ので、1 と 2 の経路を通る。
5. mimoid の言語のフロントエンドが自分で作る実行形式は、この経路を通らない。`mimoid_entry` が例外を捕まえ（`languages/common/src/ir.rs:518-522`）、ホスト効果を持つモジュールはライブラリとして出力して C の `main` とリンクする（`languages/common/src/cli.rs:80-88`）。Haskell はさらに `_hs_main` で例外を捕まえ、自分を参照するサンクを評価して止める（`languages/haskell/src/lower.rs:1127,3966`）。

## 実装すること

### 入口での報告

ランタイムのエラーの値に、`9 = UncaughtException` を足す。
mimoid が作る入口は、例外が残ったまま `main` から戻ったとき、まず `DATA_OFF_ERR`（wasm では `GL_ERROR`）に `9` を書き、次のとおり終える。

| 出力 | 振る舞い |
| --- | --- |
| ネイティブの実行形式（macOS と Linux の `EmitKind::Auto` と `Exe`） | `mimoid: runtime error 9: uncaught exception\n` を標準エラー出力へ書き、終了コード `70` で終わる |
| wasm32-wasip1 の実行形式 | 同じ文面を `fd_write(2, …)` で書き、`proc_exit(70)` を呼ぶ |
| Windows の実行形式 | 文面を書かず、終了コードだけを `70` にする |
| wasm32-wasip2 の `ComponentCore`、wasm32-unknown-unknown、ライブラリ、ネイティブの `Obj` | 今と同じ |

`main` の値は、標準出力に書かない。
文面を書く処理は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) と共有し、ヒープの確保とサンクの強制をしない。
三つの ADR のうち最初に実装するものが、この処理と終了コードの定数 `MIMOID_EXIT_RUNTIME_ERROR` を足す。

## 実装しないこと

- `error` に渡した文字列を文面に入れること。文字列は遅延したリストなので、書くには入口でサンクを評価する必要があり、その途中で別の例外や無限の計算が起こりうる。
- 例外が投げられたソースの位置を示すこと。
- 例外を Emet から捕まえること。失敗を値として扱うには、Haskell の関数が `Maybe` か `Either` を返す。
- mimoid の言語のフロントエンドが作る実行形式の変更（調査の 5）。C の `main` と `mimoid_entry` の例外の扱いを変える必要があり、emet から Haskell を使う目的には要らない。
- Windows の実行形式で文面を書くこと。

## 型とデータ構造

```rust
// crates/mimoid-native/src/lib.rs
pub(crate) const NATIVE_ERR_UNCAUGHT_EXCEPTION: u64 = 9;
// crates/mimoid-wasm/src/wasm_embed.rs
pub(crate) const ERR_UNCAUGHT_EXCEPTION: i32 = 9;
```

`7` と `8` は、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) が使う。

## 不変条件

- I1: 例外が残ったまま `main` から戻った macOS と Linux のネイティブと wasm32-wasip1 の実行形式は、終了コード `70` で終わり、標準エラー出力に `mimoid: runtime error 9: uncaught exception\n` をちょうど 1 回書き、`main` の値を標準出力に書かない。
- I2: 例外を途中で捕まえたプログラムと、例外を投げないプログラムの出力と終了コードは、この ADR の前と同じである。
- I3: 例外の前に書いた標準出力は失われない。
- I4: 循環サンクで止まるプログラムの報告は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) のままである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `main = 42`（例外の源が無い） | `42`、終了コード `0` | I2 |
| `Throw` を一つだけ含む `main` | 終了コード `70`、文面が 1 回 | I1 |
| サンクの評価の中で投げた例外 | 同じ | I1 |
| `TryCatch` で捕まえた例外 | 捕まえた後の値、終了コード `0` | I2 |
| 捕まえた後で投げ直した例外 | 終了コード `70`、文面が 1 回 | I1 |
| `a` を標準出力へ書くホスト効果の後に `Throw` する `main`（wasm32-wasip1） | 標準出力 `a`、終了コード `70` | I1, I3 |
| 循環サンク（[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の実装の後） | `runtime error 3` | I4 |

## 受けいれ条件

- A1: ネイティブの試験が aarch64-apple-darwin と x86_64 の Linux で、wasm の試験が wasm32-wasip1 で通る。
- A2: 既存の試験が通る。`tests/mutable_loops_and_exceptions_adr0021.rs` の 857 行からの試験は、node の WASI の `start` が例外で抜けることを前提にしているので、`start` の戻り値を終了コードにして `70` を期待するように直す。
- A3: emet が固定する版を上げた後、`error` に達する Haskell の関数を呼ぶ emet のプログラムが、終了コード `70` と文面で終わる。

## テスト設計

- `crates/mimoid-native/tests/adr0167.rs` と `crates/mimoid-wasm/tests/adr0167.rs`:
  - `adr0167_i1_uncaught_exception_exits_70`
  - `adr0167_i2_caught_exception_is_unchanged`
  - `adr0167_i3_stdout_before_exception_is_kept`（wasm だけ）
  - `adr0167_i4_cyclic_thunk_is_not_reported_as_exception`: [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の実装の後に足す。

## トレードオフ

終了コードが `1` から `70` に変わるので、`1` を調べているスクリプトは直しが要る。
[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) と [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) と同じ値にすることで、mimoid の実行時の失敗を一つの終了コードで判定できる。

`error` の文字列を出さないため、利用者は原因を文面だけからは特定できない。
それでも、黙って終わる今の状態よりは、失敗と種類が分かる。
文字列を出すには、評価の量を限るなどの決定が別に要る。

## 参考文献

- [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)
- [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md)
- [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)
- `tett23/mimoid` `68d88ab`: `crates/mimoid-native/src/aarch64.rs:4636-4643`、`crates/mimoid-native/src/x86_64.rs:4971-4980`、`crates/mimoid-wasm/src/wasm/entry.rs:60-67`、`crates/mimoid-native/src/x86_64.rs:5089-5098`、`languages/haskell/src/lower.rs:1127,3966`、`languages/common/src/ir.rs:518-522`、`languages/common/src/cli.rs:80-88`、`tests/mutable_loops_and_exceptions_adr0021.rs:857-873`
