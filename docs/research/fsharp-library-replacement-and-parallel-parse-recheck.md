# F# 純粋評価対象 10 ライブラリの選定と再検証

## 概要

本調査は、[ADR 0088](../adr/0088-fsharp-library-replacement-and-parallel-parse.md) に基づき、F# の他言語依存 4 ライブラリ（`giraffe-fsharp/Giraffe`、`bryanedds/Nu`、`fsprojects/Avalonia.FuncUI`、`fsbolero/Bolero`）の差し替え候補 4 件（`fsprojects/FSharpx.Extras`、`fable-hub/Feliz`、`demystifyfp/FsToolkit.ErrorHandling`、`fsprojects/FsHttp`）の依存木を検査し、差し替え後の純粋 F# 10 ライブラリをリリース版 `mimoid-fsharp`（`--emit mcor --no-opt`）で再実行した結果を記録する。

検査の結果、次の 3 点を確認した。

1. 差し替え候補 4 件の本体 `.fsproj` はいずれも `.cs` ソースを含まず、外部 C# NuGet パッケージ依存も 0 件であった（`FSharpx.Extras` は `FSharp.Core` と純粋 F# の `FSharpx.Collections` のみ、`FsToolkit.ErrorHandling` と `FsHttp` は `FSharp.Core` のみ、`Feliz` は Fable 生態系の `Fable.AST`、`Fable.Core`、`Fable.React.Types`、`Fable.ReactDom.Types` のみを参照する）。
2. `fabulous-dev/Fabulous` は Avalonia と MAUI の C# 束縛を除外し、純粋 F# 核モジュールである `src/neutral/Fabulous.Core/Fabulous.Core.fsproj`（33 ファイル、185,643 バイト）のみを対象とする。
3. 差し替え後の 10 ライブラリすべてについて、先頭 5 ファイル（`FSharp.Data.fsproj` 単体は 1 ファイル）の一括コンパイルが 0.26 秒から 11.61 秒で終了し、タイムアウト無しで最初のエラー分類（構文解析エラー 4 件、未解決名前 5 件、未定義モジュール 1 件）まで到達した。

## 計測環境と再現条件

- 実行バイナリ: `languages/fsharp/target/release/mimoid-fsharp`（`cargo build --manifest-path languages/fsharp/Cargo.toml --release --locked`）
- 実行設定: `GHCRTS="-A4m -c"`、`MIMOID_PARSE_THREADS=1`（並列比較時のみ `=4`）、`--emit mcor --no-opt`、タイムアウト 60 秒
- 対象リポジトリ: `ghq get` で取得した各リポジトリの `HEAD`

## 候補 4 ライブラリの依存木検査結果

[ADR 0088](../adr/0088-fsharp-library-replacement-and-parallel-parse.md) が定める純粋 F# 評価対象の 2 条件（本体と推移的 F# 依存に `.cs` と `.csproj` を含まないこと、`FSharp.Core` と .NET 基本クラスライブラリ以外の外部 C# NuGet パッケージに依存しないこと）で 4 候補を検査した。

| 候補ライブラリ | 検査対象 `.fsproj` | 本体 `.cs` / `.csproj` | パッケージ・プロジェクト参照 | 判定 |
| --- | --- | --- | --- | --- |
| `fsprojects/FSharpx.Extras` | `src/FSharpx.Extras/FSharpx.Extras.fsproj` | 0 / 0 | `FSharp.Core` (6.0.6)、`FSharpx.Collections` (3.0.1、依存は `FSharp.Core` のみ) | 採用 |
| `fable-hub/Feliz` | `src/Feliz/Feliz.fsproj` | 0 / 0（別プロジェクト `Feliz.RoughViz` のみ `.csproj`） | `Feliz.CompilerPlugins.fsproj`、`Fable.AST`、`Fable.Core`、`Fable.React.Types`、`Fable.ReactDom.Types` | 採用 |
| `demystifyfp/FsToolkit.ErrorHandling` | `src/FsToolkit.ErrorHandling/FsToolkit.ErrorHandling.fsproj` | 0 / 0 | 暗黙の `FSharp.Core` のみ | 採用 |
| `fsprojects/FsHttp` | `src/FsHttp/FsHttp.fsproj` | 0 / 0（テスト用の `TestWebServer`、`Test.CSharp` のみ `.csproj`） | `FSharp.Core` (5.0.2) のみ | 採用 |

`fable-hub/Feliz` の `src/Feliz.RoughViz/Feliz.RoughViz.csproj` および `fsprojects/FsHttp` の `src/TestWebServer/TestWebServer.csproj` と `src/Test.CSharp/Test.CSharp.csproj` は、いずれも各本体ライブラリ `.fsproj` の参照先ではないため境界外とした。

## 差し替え後 10 ライブラリのマニフェストと再実行結果

差し替え後の 10 ライブラリについて、対象 `.fsproj` のコンパイル対象 `.fs` / `.fsi` ファイル数、合計バイト数、先頭 5 ファイル（`FSharp.Data.fsproj` は 1 ファイル）の実行時間、および最初のエラー分類は次のとおりである。

| ライブラリ | 区分 | 対象 `.fsproj` | ファイル数 | 合計バイト | 所要時間 (s) | エラー分類と停止箇所 |
| --- | --- | --- | ---: | ---: | ---: | --- |
| `SuaveIO/suave` | 維持 | `src/Suave/Suave.fsproj` | 75 | 944,439 | 4.57 | 未解決名前: `Async.fs:12:18` `unresolved name 'Async.AwaitTask'` |
| `fabulous-dev/Fabulous` | 維持（核のみ） | `src/neutral/Fabulous.Core/Fabulous.Core.fsproj` | 33 | 185,643 | 11.61 | 未解決名前: `Array.fs:22:19` `unresolved name 'Span'` |
| `fscheck/FsCheck` | 維持 | `src/FsCheck/FsCheck.fsproj` | 26 | 302,803 | 4.26 | 未解決名前: `Internals.Common.fs:12:27` `unresolved name 'TryGetValue'` |
| `fslaborg/Deedle` | 維持 | `src/Deedle/Deedle.fsproj` | 49 | 1,328,817 | 2.06 | 構文エラー: `FSharp.Data/Net/Http.fs:1:1` `syntax error` |
| `fsprojects/FSharpPlus` | 維持 | `src/FSharpPlus/FSharpPlus.fsproj` | 86 | 1,192,685 | 2.02 | 構文エラー: `Extensions/Obj.fs:1:1` `syntax error` |
| `fsprojects/FSharp.Data` | 維持 | `src/FSharp.Data/FSharp.Data.fsproj` | 1 | 1,884 | 0.34 | 未解決名前: `Runtime.fs:28:9` `unresolved name 'JsonSchema.parseSchemaFromString'` |
| `fsprojects/FSharpx.Extras` | 差し替え（旧 `Giraffe`） | `src/FSharpx.Extras/FSharpx.Extras.fsproj` | 32 | 214,623 | 0.47 | 構文エラー: `Prelude.fs:1:1` `syntax error` |
| `fable-hub/Feliz` | 差し替え（旧 `Nu`） | `src/Feliz/Feliz.fsproj` | 29 | 1,084,525 | 0.49 | 未定義モジュール: `Types.fs:3:1` `unknown module 'Fable.Core'` |
| `demystifyfp/FsToolkit.ErrorHandling` | 差し替え（旧 `Avalonia.FuncUI`） | `src/FsToolkit.ErrorHandling/FsToolkit.ErrorHandling.fsproj` | 61 | 579,187 | 0.26 | 構文エラー: `Nullness.fs:1:1` `syntax error` |
| `fsprojects/FsHttp` | 差し替え（旧 `Bolero`） | `src/FsHttp/FsHttp.fsproj` | 18 | 193,499 | 0.52 | 構文エラー: `Defaults.fs:1:1` `syntax error` |

`fabulous-dev/Fabulous` の先頭 5 ファイルに対して `MIMOID_PARSE_THREADS=1`（5.22 秒）と `MIMOID_PARSE_THREADS=4`（8.05 秒、`GHCRTS="-A4m -c"`）を比較したところ、両方とも同一の `Array.fs:22:19: unresolved name 'Span'` を返し、並列実行時のエラー決定性を確認した。

## 参考文献

- [ADR 0088: F# の他言語依存ライブラリの差し替え基準と全言語共通の並列構文解析](../adr/0088-fsharp-library-replacement-and-parallel-parse.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](library-compilation-trial-with-same-language-dependencies.md)
