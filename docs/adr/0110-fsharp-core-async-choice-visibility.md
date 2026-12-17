# ADR 0110: FSharpCore の `Async` と `Builders` チャンクへの `Operators` 定義可視化

Status: accepted-pending

## 文脈

[6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md) において、`languages/fsharp/lib/FSharpCore.fs` の全 14 チャンクを対象にコンパイルを検証したところ、12 チャンクが通過し、`Async` と `Builders` の 2 チャンクだけが `13:41: unresolved name Choice1Of2` で失敗した。`mimoid` IR やコード生成側のエラーは 0 件であり、失敗の原因は F# フロントエンドのライブラリチャンク解決だけにある。

この問題は、[ADR 0079](0079-fsharp-core-stdlib-and-dotnet-boundary.md) で導入した `FSharpCore.fs` のチャンク分割と遅延ローワリングにおいて、チャンク間の依存解決が片方向しか考慮されていないために起きる。`Async` と `Builders` を通過させ、`FSharpCore.fs` 全 14 チャンクをコンパイル可能にする設計を定める。

## 調査した事項

`languages/fsharp/lib/FSharpCore.fs` は `fsharp_core_chunk_sources`（`../../languages/fsharp/src/lower.rs` 97 から 145 行）によって `module <Name> =` を境界に 14 チャンク（`Operators`、`Option`、`ValueOption`、`Result`、`__CoreList`、`List`、`Array`、`Seq`、`String`、`Map`、`Set`、`Printf`、`Async`、`Builders`）へ分割される。先頭の `Operators` チャンク（`../../languages/fsharp/lib/FSharpCore.fs` 3 から 33 行）は `[<AutoOpen>]` 付きで `namespace global` 直下に置かれ、`Choice<'T1, 'T2>` 型とその値構築子 `Choice1Of2` および `Choice2Of2`（`../../languages/fsharp/lib/FSharpCore.fs` 5 から 7 行）を定義する。

一方、`Async` チャンク（`../../languages/fsharp/lib/FSharpCore.fs` 1108 から 1121 行）の `Catch` 関数（1119 行）は、分割後のチャンク先頭から 13 行目 41 列目で非修飾の `Choice1Of2` を参照している。また、`Builders` チャンク（`../../languages/fsharp/lib/FSharpCore.fs` 1123 から 1161 行）は `Async.Return`、`Async.Bind`、`Async.AsyncThunk`、`Async.RunSynchronously` を呼び出すため、`Async` チャンクに依存する。`FSharpCore.fs` 内の他の 12 チャンクは `Operators` の定義を参照していない。

各チャンクのインターフェース構築と環境注入は、利用者のソースコンパイル時とライブラリコンパイル時で異なる動きをする。`compile_source`（`../../languages/fsharp/src/lower.rs` 600 から 633 行）は `needed_fsharp_core_chunks_for_cst`（`../../languages/fsharp/src/lower.rs` 195 から 235 行）を呼び、198 行目で無条件に `"Operators"` を追加したうえで `with_fsharp_core_env_for_chunks`（`../../languages/fsharp/src/lower.rs` 237 から 255 行）により `NameEnv` へ組み込む。

これに対し、第 2 フェーズの `compile_fsharp_library`（`../../languages/fsharp/src/lower.rs` 364 から 484 行）では、ユーザーモジュールから収集した参照シンボル `queue` の接頭辞だけから `needed_chunks` を組み立てている（`../../languages/fsharp/src/lower.rs` 398 から 421 行）。依存の補完規則（`../../languages/fsharp/src/lower.rs` 422 から 431 行）は `"Builders"` から `"Async"` と `"__CoreList"` を、コレクション系 6 モジュールから `"__CoreList"` を足すが、`"Operators"` を補完する規則を持たない。そのため、ユーザーコードが `Operators__*` の関数を呼ばずに `Async.Catch` や `async { ... }` だけを使うと、`full_env`（`../../languages/fsharp/src/lower.rs` 436 から 439 行）に `ModulePath(["Operators"])` が入らず、`lookup_enclosing`（`../../languages/fsharp/src/lower.rs` 2104 から 2118 行）が `auto_opened(&ModulePath([]))` で `Choice1Of2` を見つけられずにエラーになる。

## 実装すること

`compile_fsharp_library`（`../../languages/fsharp/src/lower.rs` 422 から 434 行）において、`needed_chunks` が空でない場合に `"Operators"` を無条件で `needed_chunks` に追加する。具体的には、`needed_chunks.is_empty()` の早期リターン判定の前に処理するのではなく、空判定を通過した後（または `needed_chunks` に 1 つでもチャンクが入った後）に `needed_chunks.insert("Operators")` を実行する。

この変更により、`Async` や `Builders` を含む任意の `FSharpCore.fs` チャンクを下ろす際、`with_fsharp_core_env_for_chunks` が常に `Operators` チャンクを解析し、`auto_open: true` を持つ `ModulePath(["Operators"])` を `full_env` へ登録する。`compile_fsharp_library` の末尾（`../../languages/fsharp/src/lower.rs` 465 から 480 行）は `queue` からの到達可能性で出力関数を絞り込むため、未使用の `Operators` 関数が出力モジュールへ混入することはない。なお、ユーザーコードが独自の `Operators` モジュールを定義している場合は、`with_fsharp_core_env_for_chunks`（`../../languages/fsharp/src/lower.rs` 248 から 250 行）および `compile_fsharp_library`（`../../languages/fsharp/src/lower.rs` 451 から 459 行）の既存ガードによりユーザー定義が優先される。

## 実装しないこと

- `Choice<'T1, 'T2>`（`Choice1Of2` / `Choice2Of2`）を `LowerCtx::new`（`../../languages/fsharp/src/lower.rs` 1003 から 1016 行）の固定タグ組み込み構築子へ移す変更。`Operators` モジュールを `full_env` に含めれば、`compile_source` と `compile_fsharp_library` の双方が `parse_fsharp_core_chunk("Operators")` 由来の同一タグとシンボル `Operators__Choice1Of2` / `Operators__Choice2Of2` を参照できるため、固定タグ化は不要である。
- `FSharpCore.fs` の `Async` や `Builders` の実装仕様（例外捕捉や非同期スレッド実行のランタイム拡張）。本 ADR は既存 `FSharpCore.fs` の可視性と全 14 チャンクの通過のみを扱う。
- `FSharpCore.fs` をチャンク分割せずに毎回全量解析・ローワリングする方式への回帰。チャンク単位のオンデマンド読み込みを維持し、コンパイル速度への影響を抑える。

## 型とデータ構造

新しい型やデータ構造の追加はない。既存の `compile_fsharp_library`（`../../languages/fsharp/src/lower.rs` 422 から 439 行）における `needed_chunks: BTreeSet<&'static str>` の構築規則に、非空時の `"Operators"` 注入を 1 行加えるだけである。

```rust
    if !needed_chunks.is_empty() {
        needed_chunks.insert("Operators");
    }
```

## 不変条件

- `I1`: ユーザーコードが `Operators` の関数を直接参照せず `Async.Catch` のみを呼び出した場合でも、`compile_fsharp_library` は `Choice1Of2` を `Operators__Choice1Of2` として解決し、エラーなくコンパイルを完了する。
- `I2`: ユーザーコードが `Operators` の関数を直接参照せず `async { ... }` コンピュテーション式（`Builders` チャンク）を使用した場合でも、`Async` チャンクのローワリングを含めてエラーなくコンパイルを完了する。
- `I3`: `FSharpCore.fs` の全 14 チャンクをそれぞれ利用するプログラムをコンパイルしたとき、14 チャンクすべてがエラーなく通過する。
- `I4`: ユーザーコードが `FSharpCore.fs` のどのモジュールも参照しない場合、`compile_fsharp_library` は追加モジュールを出力せず早期リターンする。
- `I5`: ユーザーコードが独自の `Operators` モジュールを定義している場合、`FSharpCore.fs` の `Operators` よりもユーザー定義が優先される（[ADR 0079](0079-fsharp-core-stdlib-and-dotnet-boundary.md) `I3` の維持）。
- `I6`: `Async.Catch` が生成した `Choice1Of2` 値をユーザーコードでパターン照合したとき、`compile_fsharp_library` 側と `compile_source` 側の構築子タグが一致し、実行時に正しい分岐へ進む。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `FSharpCore.fs` を一切参照しない空の `main` | 追加の標準ライブラリモジュールを生成せず通過 | `I4` |
| `Operators` を呼ばずに `Async.Catch` のみ呼ぶ | `Choice1Of2` が解決し、`Choice1Of2` として一致 | `I1, I6` |
| `Operators` を呼ばずに `async { return 1 }` のみ使う | `Builders` と `Async` がともに通過し `1` を返す | `I2` |
| 14 チャンクすべてを個別に参照する 14 本のプログラム | 14/14 がコンパイルを通過 | `I3` |
| 同名の `module Operators` をユーザー側に定義 | ユーザー側の `Operators` 定義が使われる | `I5` |

## 受けいれ条件

- `A1`: `languages/fsharp/src/lower.rs` の `compile_fsharp_library` で、非空の `needed_chunks` に `"Operators"` が含まれる。
- `A2`: `cargo test --manifest-path languages/fsharp/Cargo.toml` が既存の全テストを含めて通過し、新規追加の `adr0110_i*` テストが Wasm とネイティブの両バックエンドで通過する。
- `A3`: `FSharpCore.fs` 全 14 チャンクを対象としたコンパイル検証で `14/14` 通過する。

## テスト設計

`languages/fsharp/tests/adr0110.rs` を新設し、以下のテストケースを追加する。各テストは `compile_program` と `assert_e2e_wasm_and_native`（`adr0079.rs` と同じテストハーネス）を用いて検証する。

- `adr0110_i1_i6_async_catch_without_operators_call`: `Operators` の関数を呼ばずに `Async.Catch (Async.Return 42)` を実行し、`Choice1Of2 v -> v` / `Choice2Of2 _ -> -1` でパターン照合して `42` が出力されることを確かめる。
- `adr0110_i2_async_builder_without_operators_call`: `Operators` の関数を呼ばずに `async { return 7 }` を `Async.RunSynchronously` で実行し、`7` が出力されることを確かめる。
- `adr0110_i3_all_fourteen_fsharp_core_chunks_compile`: `FSharpCore.fs` の 14 チャンク（`Operators`、`Option`、`ValueOption`、`Result`、`__CoreList`、`List`、`Array`、`Seq`、`String`、`Map`、`Set`、`Printf`、`Async`、`Builders`）それぞれの公開シンボルを参照する最小プログラム 14 件がすべて `compile_program` を通過することを確かめる。
- `adr0110_i4_unused_fsharp_core_emits_no_extra_module`: `FSharpCore.fs` を参照しない最小プログラムで `compile_program` の出力モジュール数が増えないことを確かめる。
- `adr0110_i5_user_operators_overrides_embedded`: ユーザーコードに `module Operators` を定義した場合にユーザー定義の値が返ることを確かめる。

## トレードオフ

`compile_fsharp_library` で非空の `needed_chunks` に対して `"Operators"` を常に含める方式は、他のチャンクから `Operators` への暗黙の `[<AutoOpen>]` 参照（将来的に `Option` や `List` 等へ `Choice1Of2` や `not` などの参照が増えても）を一括で解決でき、チャンク間の手書き依存テーブルを増やさずに済む。一方で、`Operators` を使わないチャンク（`Option` や `List` など）をコンパイルするときも `parse_fsharp_core_chunk("Operators")` が 1 回だけ呼ばれるが、`OnceLock` によりプロセス内でキャッシュされるため実行時コストは無視できる。

代替案として、依存補完規則に `"Async"` のときだけ `"Operators"` を追加する方式や、`Choice1Of2` / `Choice2Of2` を `LowerCtx::new` の固定タグ組み込み構築子に移す方式も検討した。前者は将来別のチャンクが `Operators` の `[<AutoOpen>]` 名を参照するたびに依存テーブルの更新が漏れる恐れがあり、後者は `FSharpCore.fs` 側の `type Choice` 定義と二重管理になるため採らない。

## 参考文献

- [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)
- [ADR 0079: F# の標準ライブラリ FSharp.Core の組み込みと .NET 依存境界](0079-fsharp-core-stdlib-and-dotnet-boundary.md)
- `languages/fsharp/src/lower.rs`（`fsharp_core_chunk_sources`、`needed_fsharp_core_chunks_for_cst`、`with_fsharp_core_env_for_chunks`、`compile_fsharp_library`）
- `languages/fsharp/lib/FSharpCore.fs`（`Operators`、`Async`、`Builders`）
