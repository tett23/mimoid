# ADR 0088: F# の他言語依存ライブラリの差し替え基準と全言語共通の並列構文解析

Status: proposed

## 文脈

[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)は、2 つの未決事項と性能上の課題を報告した。
同調査の未決事項のうち、Scala 3 の Java 依存ライブラリの差し替えと構文解析のメモリ予算は別ブランチ（`ADR 0073`）で扱われた。
しかし、F# の他言語依存 4 ライブラリの差し替え基準と、全言語フロントエンド共通の並列構文解析（`MIMOID_PARSE_THREADS` 実験）はまだ ADR 化されていない。

この ADR は、純粋 F# 評価対象ライブラリの境界と 4 ライブラリの差し替え検証手順を定め、あわせて `languages/common/src/cli.rs` に環境変数 `MIMOID_PARSE_THREADS` による決定的な並列構文解析を導入する仕様を定める。

## 調査した事項

### F# ライブラリの他言語依存と差し替え候補

[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)（116 から 130 行、431 から 488 行）の記録から、F# の 10 ライブラリの現状を確認した。

- `giraffe-fsharp/Giraffe`（49 ファイル除外、ASP.NET Core 依存）、`bryanedds/Nu`（239 ファイル除外、C# とネイティブライブラリ依存）、`fsprojects/Avalonia.FuncUI`（275 ファイル除外、Avalonia C# 依存）、および `fsbolero/Bolero`（57 ファイル除外、Blazor C# 依存）の 4 つは、本体パッケージが C# またはネイティブライブラリに依存するためコンパイル対象ファイルが 0 件である。
- `fabulous-dev/Fabulous` は Avalonia と MAUI の C# 束縛を除いた結果、本体 33 ファイル（185,643 バイト）のみが残り、1,018 ファイルが除外された。
- 差し替え候補として挙げられた純粋 F# ライブラリは `fsprojects/FSharpx.Extras`（スター 697）、`fable-hub/Feliz`（スター 615）、`demystifyfp/FsToolkit.ErrorHandling`（スター 555）、および `fsprojects/FsHttp`（スター 498）の 4 件のみであり、この 4 件で条件を満たす候補は尽きる（同 454 から 460 行）。
- 一方で、同調査の限界（499 行）が記すとおり、これら 4 候補の推移的な依存木に C# プロジェクトや外部 C# NuGet パッケージが含まれないかは未確認である。

### 全言語共通の並列構文解析の現状と実験結果

[languages/common/src/cli.rs](../../languages/common/src/cli.rs) および各言語の `main.rs`、ならびに試作実験の結果を調べた。

- `run_module_compiler_cli`（`languages/common/src/cli.rs:372-378`）は `fsharp`、`koka`、`ocaml`、`scala3`、`idris2` の 5 言語フロントエンドで共有されている（`languages/*/src/main.rs`）。
- `compile_sources`（`languages/common/src/cli.rs:339-346`）は `inputs.iter().map(|src| (frontend.parse)(src)...)` で全入力を単一スレッドで順に構文解析する。
- `with_compile_stack`（`languages/common/src/cli.rs:260-274`）は、`COMPILE_STACK_BYTES`（512 MiB）のスタックを持つ単一の作業スレッド `mimoid-frontend` を起動する。
- `MIMOID_PARSE_THREADS` を使った試作実験（同調査 384 から 412 行）では、`typelevel/cats` の 100 ファイル（671,920 バイト）に対して、1 スレッドの経過時間（wall）中央値 47.15 秒に対し、`MIMOID_PARSE_THREADS=4` かつ `GHCRTS='-N4 -A16m'` で wall 中央値 34.94 秒（約 26% 短縮）、user 時間 41.94 秒となった。

## 実装すること

### 純粋 F# 評価対象の基準と 4 ライブラリの検証および差し替え

F# のコンパイル検査における「純粋 F# 評価対象」を、次の 2 条件をともに満たすライブラリと定義する。

1. 本体パッケージおよび推移的 F# 依存のソースに `.cs` ファイルおよび C# プロジェクト（`.csproj`）を含まないこと。
2. `FSharp.Core` と .NET 基本クラスライブラリ（標準ライブラリ境界）以外の外部 C# NuGet パッケージに依存しないこと。

この基準に基づき、本体が 0 件となった `giraffe-fsharp/Giraffe`、`bryanedds/Nu`、`fsprojects/Avalonia.FuncUI`、`fsbolero/Bolero` の 4 ライブラリを評価対象から外し、候補 4 件（`fsprojects/FSharpx.Extras`、`fable-hub/Feliz`、`demystifyfp/FsToolkit.ErrorHandling`、`fsprojects/FsHttp`）について `paket.lock` とプロジェクトファイルを検査する。
2 条件を満たすことが確認できた候補で 4 枠を差し替え、満たさない候補が見つかった場合は除外理由を調査文書へ記録する。
また、`fabulous-dev/Fabulous` については核モジュールのみを残す現状の扱いをマニフェスト記録で明示する。

### `languages/common/src/cli.rs` の並列構文解析

`languages/common/src/cli.rs` の `compile_sources`（339 から 369 行）を拡張し、環境変数 `MIMOID_PARSE_THREADS` によるファイル単位の並列構文解析を導入する。

- `MIMOID_PARSE_THREADS` が正の整数として解釈できる場合はその値をスレッド数の上限とし、未設定または無効な値（`0`、負数、非数値）の場合は既定値 `1` とする。実際のスレッド数は入力ファイル数 `inputs.len().max(1)` で上限を丸める。
- スレッド数が `1` 以下のときは従来どおり逐次実行し、余分なスレッド生成を行わない。
- スレッド数が `2` 以上のときは `std::thread::scope` を用いてストライド割り当て（ワーカー `w` が `w, w + threads, ...` 番目を担当）で各入力の `(frontend.parse)(src)` を並列実行する。各ワーカースレッドは [ADR 0059](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の深い構文木に対応するため `COMPILE_STACK_BYTES` のスタックサイズで起動する。
- 構文解析のエラー報告は入力順に決定的とし、複数のファイルで構文解析エラーが発生した場合でも、入力インデックスが最小のファイルのエラーを返す。成功時は入力順の `Vec<CstNode>` へ再配置して `collect_interface` 以降へ渡す。
- `ModuleFrontend::parse`（`languages/common/src/cli.rs:304`）および `SourceText` の境界を通じ、`inputs` 要素が `Sync` であることを活用して全 5 言語の `run_module_compiler_cli` 利用フロントエンドへ追加変更なしで適用する。

## 実装しないこと

- C# ソースファイル（`.cs`）の構文解析および .NET IL バイトコードの読み込み。
- `MIMOID_PARSE_THREADS` 未設定時における論理コア数への自動並列化（`GHCRTS` の設定や高負荷環境でのメモリ消費への影響を避けるため、既定値は `1` に保つ）。
- 4 候補以外の F# 新規ライブラリの追加探索（調査で条件を満たす候補が 4 件のみと確認済みであるため）。
- F# フロントエンド自体の構文拡張や型検査の変更（差し替え後の最初のエラー記録を先に行う）。

## CLI の呼び出しとヘルプ

`mimoid-<lang>` の CLI 引数および `--help` 表示（`languages/common/src/cli.rs:395-397`）は変更しない。
並列構文解析は環境変数 `MIMOID_PARSE_THREADS` により制御する。

```sh
# 4 スレッドで並列構文解析を実行する例
MIMOID_PARSE_THREADS=4 mimoid-fsharp file1.fs file2.fs file3.fs file4.fs -o out.o --emit obj --no-opt
```

## 不変条件

- `I1`: 純粋 F# 評価対象として確定した差し替え後の F# ライブラリ一覧には、本体および推移的依存に `.cs` ソースも外部 C# NuGet 依存も 1 件も含まれない。
- `I2`: `MIMOID_PARSE_THREADS` の値（`1`、複数スレッド、未設定、または不正値）に関わらず、`compile_program` が返す `FrontendCoreModule` の列は入力順で逐次実行と完全に一致する。
- `I3`: 複数の入力ファイルに構文解析エラーがある場合でも、`MIMOID_PARSE_THREADS` の値に関わらず常に入力インデックスが最小のファイルのエラーを返す。
- `I4`: 各並列構文解析ワーカーは `COMPILE_STACK_BYTES` のスタックを持ち、深い構文木を含む複数ファイルの並列構文解析でもスタックオーバーフローを起こさない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 検証済み F# 差し替え候補の `.files` と `.tsv` | `.cs` 依存数 0、外部 C# パッケージ依存数 0 | `I1` |
| 正常系複数ファイルを `MIMOID_PARSE_THREADS=1` と `=4` でコンパイル | 出力 `FrontendCoreModule` 列が一致 | `I2` |
| 2 番目と 4 番目のファイルに構文エラーがある入力を `MIMOID_PARSE_THREADS=4` でコンパイル | 常に 2 番目のファイルのエラーを返す | `I3` |
| `MIMOID_PARSE_THREADS=0` または `"abc"` を指定してコンパイル | 既定値 `1` として正常に動作する | `I2` |
| 深い入れ子の複数ファイルを `MIMOID_PARSE_THREADS=2` でコンパイル | スタックオーバーフローせず完了する | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行を検証するテストが `languages/common` で通る。
- `A2`: `languages/common` および全言語フロントエンドの既存テストと `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: F# の 4 候補（`FSharpx.Extras`、`Feliz`、`FsToolkit.ErrorHandling`、`FsHttp`）の依存木を確認した結果を `docs/research/` に記録し、条件を満たしたライブラリで差し替えた 10 ライブラリの再検査結果（エラー分類と所要時間）を残す。

## テスト設計

`languages/common/tests/` に `adr0088_i2_...`、`adr0088_i3_...`、`adr0088_i4_...` のテストを先に書き、並列構文解析の導入前に失敗または未実装であることを確認してから実装する。
テスト内で環境変数 `MIMOID_PARSE_THREADS` を操作する際は、テスト間の競合を避けるため直列実行または内部関数 `compile_sources_with_threads` の直接呼び出しを併用し、環境変数パースの境界値（未設定、`0`、負数、非数値、入力数より大きい数値）を網羅する。
`I1` および `A3` は F# 候補リポジトリの `.fsproj` / `paket.lock` の検査と `mimoid-fsharp` リリースバイナリの実行により確かめ、結果を調査文書に記録する。

## トレードオフ

ファイル単位の並列構文解析は、`ModuleFrontend::parse` が純粋関数として独立している性質を活かして全 5 言語へ低コストで導入できる。
一方で、実験が示したように 1 つの極端に大きいファイルが全体の経過時間を支配する場合や、GHC ランタイムがマルチスレッド実行時にヒープ割り当てや GC で競合する場合は、スレッド数を増やしても線形には速くならない。
さらに、ワーカーごとに `COMPILE_STACK_BYTES`（512 MiB）を割り当てる場合、仮想メモリ予約量が増えるため、既定値は `1` とし、必要な計測や大規模バッチ実行時のみ `MIMOID_PARSE_THREADS` を指定する運用とした。

## 参考文献

- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)
- [ADR 0059: 言語のフロントエンドで、深い構文木と UTF-8 でないソースを受け付ける](0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md)
- [languages/common/src/cli.rs](../../languages/common/src/cli.rs)
- [languages/fsharp/src/main.rs](../../languages/fsharp/src/main.rs)
