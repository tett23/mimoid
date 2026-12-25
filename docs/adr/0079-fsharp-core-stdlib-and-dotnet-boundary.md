# ADR 0079: F# の標準ライブラリ FSharp.Core の組み込みと .NET 依存境界

Status: superseded [{"part":"`Seq` の関数をリストで作ること","by":["docs/adr/0319-delay-fsharp-sequences.md"],"kind":"replace"}]

## 文脈

F# のフロントエンドは、標準ライブラリのモジュール（`List`、`Array`、`Seq`、`Option`、`ValueOption`、`Result`、`Map`、`Set`、`String`、`Operators` など）の名前を `STDLIB_MODULES`（`languages/fsharp/src/lower.rs` 41 から 63 行）に並べ、その `open` を読み飛ばす。
組み込みの関数として名前で照合するのは 12 個だけである（`is_builtin_call`、`lower.rs` 2912 から 2918 行）。
そのため、選んだ F# のライブラリを実行すると、`Option.fs:45:84` の `Error`、`IO.fs:15:53` の `not`、`Cmd.fs:21:12` の `List.iter` のように、標準ライブラリの名前で `unresolved name` になる。

一方、F# の式にある後置のドットアクセス（`x.IsAbsoluteUri` など）は、`apply_postfix`（`lower.rs` 2247 から 2309 行）で `.Length` と同一モジュールのレコードのフィールド以外は既定の `Ok(recv)` に落ちる。
そのため、`.NET` 基本クラスライブラリ（`System.*`）や未定義のメンバーの呼び出しがエラーにならずに通り、誤った値を返す。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md) の方針に従い、解決できない名前と `.NET` 依存を黙って通さず報告する必要がある。

この ADR は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) と [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) と同じく、`FSharp.Core` の主要モジュールを F# のソースから下ろして組み込み、`.NET` 基本クラスライブラリとの境界および 10 ライブラリの差し替えの扱いを決める。

## 調査した事項

2026-12-15 に、`mimoid-fsharp` のリリースビルドで F# の 10 ライブラリの一覧（`/private/tmp/claude-501/s/969936789140/scratchpad/manifest/fsharp/`）を調べた。
本体のパッケージが 0 ファイルとなった 4 個（`Giraffe`、`Nu`、`Avalonia.FuncUI`、`Bolero`）は、本体が ASP.NET Core、C# プロジェクト、Avalonia、Blazor に依存する。
非空の 6 ライブラリ（338 ファイル）で、`FSharp.Core` モジュールと演算子の参照数を正規表現で数えた結果は次のとおりである。

| モジュールまたは演算子 | 参照数 | 主な呼び出し例 |
| --- | ---: | --- |
| `Seq` | 1,609 | `Seq.map`、`Seq.truncate`、`Seq.toList` |
| `Array` | 1,606 | `Array.zeroCreate`、`Array.map`、`Array.exists` |
| `List` | 1,021 | `List.map`、`List.iter`、`List.fold`、`List.concat` |
| `Option` | 406 | `Option.map`、`Option.bind`、`Option.defaultValue` |
| `String` | 369 | `String.concat`、`String.IsNullOrEmpty` |
| `Map` / `Set` | 346 / 84 | `Map.tryFind`、`Map.add`、`Set.add` |
| `Result` / `ValueOption` | 312 / 22 | `Ok`、`Error`、`Result.bind`、`ValueSome`、`ValueNone` |
| `Operators` 群 | 6,000 超 | `not`（2,279）、`int`（1,684）、`box`（443）、`ignore`（416）、`failwith`（400）、`id`（356）、`sprintf`（284）、`fst`（250）、`defaultArg`（230）、`snd`（206） |

`dotnet/fsharp`（MIT ライセンス、`License.txt` 1 から 23 行）の `src/FSharp.Core/` を調べた結果、`prim-types.fs` は IL インライン構文 `(# "ceq" ... #)` を持ち、`list.fs`、`array.fs`、`seq.fs`、`map.fs`、`set.fs`、`string.fs` も `open System` と `System.Collections.Generic` を使う。
そのため、元の `.fs` ファイルをそのまま置くだけでは `System.*` の呼び出しが通らない。
一方で、配列生成と要素読み書き、文字列の長さと連結、整数と浮動小数点数の変換、例外の送出という少数のプリミティブを下ろしが提供すれば、上記の主要モジュールは純粋な F# のソースだけで書ける。

また、回帰修正（コミット `7072ad9`）後に構文解析を通るサブセットで 6 ライブラリを実行したところ、次の位置で止まった。

| ライブラリ | 対象ファイル数 | 最初のエラー |
| --- | ---: | --- |
| `fabulous-dev/Fabulous` | 33 | `Array.fs:22:19: unresolved name Span` |
| `fsprojects/FSharp.Data` | 51（構文通過分） | `Http.fs:86:51: unresolved name CultureInfo.InvariantCulture` |
| `fsprojects/FSharpPlus` | 79（構文通過分） | `Option.fs:45:84: unresolved name Error` |
| `fslaborg/Deedle` | 45（構文通過分） | `IO.fs:15:53: unresolved name not` |
| `SuaveIO/suave` | 71（構文通過分） | `Async.fs:8:8: unsupported declaration TypeDefn` |
| `fscheck/FsCheck` | 21（構文通過分） | `AssemblyInfo.fs:14:1: unsupported declaration SeqItem` |

[同一言語の依存関係を含むライブラリ試行調査](../research/library-compilation-trial-with-same-language-dependencies.md)の 454 から 457 行で挙げられた F# の差し替え候補 4 件（`fsprojects/FSharpx.Extras`、`fable-hub/Feliz`、`demystifyfp/FsToolkit.ErrorHandling`、`fsprojects/FsHttp`）も、`.fsproj` 内の依存は純粋 F# である一方、本文では `System.*` または Fable 固有の構文や F# 9 構文を参照することを確認した。

## 実装すること

### 組み込みの構築子と基本型

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の組み込み構築子に、次の固定タグを足す。

| 構築子 | タグ | 引数の数 |
| --- | ---: | ---: |
| `Ok` | 107 | 1 |
| `Error` | 108 | 1 |
| `ValueNone` | 109 | 0 |
| `ValueSome` | 110 | 1 |

`Ok` と `Error`、`ValueNone` と `ValueSome` は、どのモジュールからも修飾無しで値とパターンとして使えるようにする。
`FSharp.Core.Result` と `FSharp.Core.ValueOption` による修飾参照も解決する。

### ソースからの `FSharp.Core` の提供

`languages/fsharp/lib/FSharpCore.fs` に、`dotnet/fsharp` の MIT ライセンス表記（`LICENSE` と `NOTICE`）を添えて、`FSharp.Core` の純粋 F# 実装を置く。
対象モジュールは `Operators`（`[<AutoOpen>]` として `Microsoft.FSharp.Core` 配下に置く）、`Option`、`ValueOption`、`Result`、`List`、`Array`、`Seq`、`String`、`Map`、`Set`、`Printf` とする。
`ModuleFrontend::compile_library`（`languages/common/src/cli.rs` 316 行）を使い、入力ファイルに無い標準ライブラリモジュールだけを `NameEnv` と出力モジュール列へ追加する。
入力ファイルに同名のモジュール（例として `Fabulous` の `Array` モジュール）がある場合は、入力のモジュールが優先される。

組み込みソースの内部で配列、文字列、数値変換、参照セル、例外を扱うプリミティブは、`__mimoid_` で始まる内部名（`__mimoid_array_new`、`__mimoid_array_get`、`__mimoid_array_set`、`__mimoid_array_len`、`__mimoid_str_len`、`__mimoid_str_at`、`__mimoid_str_concat`、`__mimoid_str_sub`、`__mimoid_int_to_str`、`__mimoid_char_to_int`、`__mimoid_int_to_char`、`__mimoid_ref_new`、`__mimoid_ref_get`、`__mimoid_ref_set`、`__mimoid_throw`）で呼び、下ろしが `PrimOp` へ変換する。
入力ファイル（利用者のコード）からは `__mimoid_` 内部名を呼べないようにし、埋め込みライブラリだけで有効とする。

`Operators` の中核関数（`not`、`ignore`、`id`、`fst`、`snd`、`defaultArg`、`char`、`byte`、`int64`、`string`、`sprintf`、`invalidArg`、`invalidOp`、`min`、`max`、`box`、`unbox`、`(|>)`、`(<|)`、`(>>)`、`(<<)`）は、`FSharpCore.fs` の定義または同等のプリミティブ下ろしで提供する。
リストリテラル `[a; b; c]`、配列リテラル `[| a; b; c |]`、配列と文字列の新しい添字構文 `xs[i]` と `xs[i] <- v`、およびリスト結合演算子 `(@)` を式とパターンで下ろす。

### `.NET` 依存境界と未解決メンバーの報告

`FSharp.Core` の上記モジュールで提供する範囲を標準ライブラリの境界とし、`System.*` と `Microsoft.*`（`System.Span`、`System.Globalization.CultureInfo`、`System.Net.*`、`System.Threading.Tasks.*` など）は `.NET` 基本クラスライブラリとして境界の外に置く。
`open System.*` の読み飛ばしは [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と同じに保つが、`open` で持ち込んだ未提供の `.NET` の型や関数を呼んだ箇所は `unresolved name` として報告する。

`apply_postfix`（`lower.rs` 2247 から 2309 行）の末尾にある既定の `Ok(recv)` を廃止し、`.Length` やレコードのフィールド、後続の型メンバー（[ADR 0080](0080-fsharp-types-members-ce-fsi-and-syntax.md)）に解決できない `.Name` または `.Method(...)` は、`<行>:<列>: unresolved name `<名前>`` のエラーにする。
これで `CultureInfo.InvariantCulture` や `Span.Empty`、`uri.IsAbsoluteUri` のような `.NET` 依存の箇所が黙って通らなくなる。

[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `STDLIB_MODULES` のうち、今回 `FSharpCore.fs` で提供するモジュールについては、読み飛ばしを廃止して埋め込みソースの公開定義を使うように置き換える。

## 実装しないこと

- `.NET` 基本クラスライブラリ（`System.IO`、`System.Net`、`System.Reflection`、`System.Threading.Tasks`、`System.Span`）の実装。
- C# 依存で 0 ファイルとなった 4 ライブラリ（`Giraffe`、`Nu`、`Avalonia.FuncUI`、`Bolero`）の本番ベンチマーク対象からの自動差し替え。差し替え候補 4 件（`FSharpx.Extras`、`Feliz`、`FsToolkit.ErrorHandling`、`FsHttp`）の調査結果は記録にとどめ、対象一覧の入れ替えは別の判断に委ねる。
- `printf` と `sprintf` の書式指定子のうち、`%d`、`%s`、`%b`、`%f`、`%c` 以外の複雑な書式（`%04x`、`%A` の深い構造印字など）の完全互換。

## 型とデータ構造

`languages/fsharp/src/lower.rs` に次の固定タグ定数と組み込みライブラリ読み込み用のエントリを追加する。

```rust
const TAG_OK: u32 = 107;
const TAG_ERROR: u32 = 108;
const TAG_VALUE_NONE: u32 = 109;
const TAG_VALUE_SOME: u32 = 110;

const FSHARP_CORE_SRC: &str = include_str!("../lib/FSharpCore.fs");
```

`FRONTEND`（`ModuleFrontend`）の `compile_library` を `Some(compile_fsharp_library)` に設定し、`FSHARP_CORE_SRC` を解析して、`NameEnv` の公開モジュールと競合しないモジュールだけを下ろしてリンク列の末尾へ追加する。
`compile_source` の `is_stdlib_call`（`__mimoid_*`）は `is_stdlib_unit: bool` のフラグを持ち、埋め込みライブラリをコンパイルするときだけ `true` にする。

## 不変条件

- `I1`: `Ok`、`Error`、`ValueSome`、`ValueNone` は全モジュールで同一の固定タグを持ち、値構築とパターン照合が正しく動く。
- `I2`: `Operators`（`not`、`ignore`、`id`、`fst`、`snd`、`defaultArg`、`min`、`max`、`sprintf`）と `List`、`Array`、`Option`、`ValueOption`、`Result`、`String`、`Map`、`Set`、`Seq` の関数が `unresolved name` にならず正しい結果を出力する。
- `I3`: 入力ソースに `List` や `Array` など同名のモジュールが定義されているときは、埋め込みの `FSharp.Core` より入力の定義が優先される。
- `I4`: リストリテラル `[1; 2; 3]`、配列リテラル `[| 1; 2; 3 |]`、`xs[i]`、`xs[i] <- v`、および `xs @ ys` が正しい値と副作用を持つ。
- `I5`: 利用者のソースが `__mimoid_*` の内部プリミティブ名を直接呼ぶと、`unresolved name` のエラーになる。
- `I6`: 未解決のインスタンスメンバーや `.NET` BCL のメンバーアクセス（`x.UnknownProp`、`Span.Empty` など）は、黙って `x` を返さずに `unresolved name` のエラーになる。
- `I7`: 既存の E2E テストと回帰テストがすべて同じ出力で通る。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `match Ok 42 with Ok x -> x \| Error _ -> 0` | `42` | `I1` |
| `not false`、`defaultArg (Some 42) 0`、`List.fold (+) 0 [1; 2; 3]` | `true`、`42`、`6` | `I2`、`I4` |
| `Array.map (fun x -> x * 2) [\| 10; 11 \|]` の `[1]` | `22` | `I2`、`I4` |
| 入力に `module List = let length _ = 99` がある状態で `List.length [1]` | `99` | `I3` |
| 利用者のコードに `__mimoid_str_len "a"` | `unresolved name` | `I5` |
| `let x = 1 in x.NonExistentProp` | `unresolved name` | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行について、ネイティブ実行と Wasm 実行の両方で期待どおりの結果（エラー検査行はエラー）を確かめるテストが通る。
- `A2`: 既存の `languages/fsharp` テストと `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: `docs/specifications.md` と `README.md` に `FSharp.Core` の組み込みと `.NET` 境界を反映し、`adr-guard` の検査が通る。

## テスト設計

`languages/fsharp/tests/adr0079.rs` に、境界の表の各行と `Map`、`Set`、`Seq`、`Option`、`Result`、`ValueOption`、`String`、`sprintf` の振る舞いを確かめるテストを `adr0079_i1_...` の名前で先に書き、失敗を確認してから実装する。
出力を確かめるテストは `assert_e2e_wasm_and_native` を通してネイティブと Wasm の両方で実行する。

## トレードオフ

`dotnet/fsharp` の `FSharp.Core` の元ファイルを無加工で埋め込む方式は、`System.*` と `(# ... #)` のためそのままでは動かない。
代わりに純粋 F# の実装と最小の `__mimoid_*` プリミティブを組み合わせることで、`.NET` ランタイムを持ち込まずに単体ネイティブバイナリと Wasm へコンパイルできる。
一方で、`.NET` BCL 固有の型（`Span`、`CultureInfo`、`Task`、`Regex` など）に依存するコードは意図的にエラーとし、暗黙の誤動作を防ぐ。

## 参考文献

- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0063](0063-fix-silently-wrong-lowering-of-lambdas-arguments-and-active-patterns.md)
- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [同一言語の依存関係を含むライブラリ試行調査](../research/library-compilation-trial-with-same-language-dependencies.md)
- `dotnet/fsharp`（MIT ライセンス、`License.txt` および `src/FSharp.Core/`）
