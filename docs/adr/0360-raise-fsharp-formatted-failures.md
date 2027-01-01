# ADR 0360: F# の failwithf を書式付きの例外として下ろす

Status: accepted-pending

## 文脈

F# の `failwithf` は、書式と引数から作った文面で例外を投げる標準関数である。
[ADR 0079](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0079-fsharp-core-stdlib-and-dotnet-boundary.md) は FSharp.Core の組み込み範囲を定める。
本 ADR は既存の書式処理と例外処理を用いて、観測された未解決名を扱う。

## 調査した事項

FsToolkit.ErrorHandling の固定版の `TestData.fs` は、単独の MCOR 生成では 3 行目の `SampleDomain` が未解決だった。
`SampleDomain.fs` を同梱すると、同ファイル 3 行目の `FsToolkit.ErrorHandling` が未解決となった。
ライブラリの `Result.fs`、`Option.fs`、`Validation.fs` も同梱すると、`SampleDomain.fs:10:18` の `failwithf` が未解決となった。
三つの実行はいずれも終了値 1 だった。
この観測では、同梱モジュールを加えると未解決のモジュールの診断を越えた。

FSharp.Core の公開 API は、自動で開く `ExtraTopLevelOperators` と `Printf` に `failwithf` を置く。
資料は、書式を処理して作った文面で `Exception` を投げると示している。
mimoid の書式処理には `sprintf` があり、書式を文字列にする処理を再利用できる。

## 実装すること

`failwithf` を FSharp.Core の宣言として登録する。
修飾しない名前、`Printf.failwithf`、および標準の完全修飾名を、F# フロントエンドの通常の名前解決で引けるようにする。
同じ範囲でユーザーが定義した `failwithf` が優先される場合は、その定義を使う。

書式と引数には既存の `sprintf` と同じ型の決め方と書式処理を使う。
後続の引数が残る部分適用は関数値を返し、すべての引数を受け取ったときに書式を処理する。
書式を処理して得た文字列を例外の文面に使い、同じ文字列で `failwith` を呼ぶ場合と同じ例外を投げる。
標準出力や標準エラー出力への書式の直接出力は行わない。

## 実装しないこと

外部パッケージの探索と upstream テストの起動は、[ADR 0357](0357-run-pinned-popular-library-test-suites.md) と [ADR 0358](0358-build-upstream-test-dependency-graphs.md) の範囲とする。
この変更の受けいれ条件は、FsToolkit.ErrorHandling の全テストのビルドや通過を含まない。

モジュールやエイリアス全般の名前解決は、再現できる別の診断が得られたときに扱う。
基底クラスの非対応は集計で観測されたが、同じ診断が同じ基底型や継承の形を指すかは未確認である。
基底クラスを追加する案は、[ADR 0080](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0080-fsharp-types-members-ce-fsi-and-syntax.md) の継承の範囲と [ADR 0324](https://github.com/tett23/mimoid/blob/1726b9d46b54f0a10393ddb0f71582c25d02cdf0/docs/adr/0324-tell-fsharp-types-apart-by-type-parameters.md) の既存診断に照らし、基底型と宣言の形を特定して別に判断する。

## 不変条件

- `I1`: 既存の書式処理で扱える書式に対し、最後の引数を受け取った標準の `failwithf` は、`sprintf` の結果を `failwith` に渡したときと同じ型と文面の例外を投げる。
- `I2`: 書式の後続引数が残る間、標準の `failwithf` は例外を投げず、残る引数を受け取る関数を返す。
- `I3`: 同じ名前のユーザー定義がスコープで優先されるとき、その呼び出しは標準の例外経路に入らない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `failwithf "plain"` | 追加引数なしで文面 `plain` の例外 | `I1` |
| `Printf.failwithf "bad %s: %d" "n" 3` | 文面 `bad n: 3` の例外 | `I1` |
| `let reject = failwithf "bad %d"` | 定義時に例外を投げず、`reject 3` で文面 `bad 3` の例外 | `I1`, `I2` |
| ローカルの `let failwithf x = x` と `failwithf "ok"` | 文字列 `ok` を返す | `I3` |

## 受けいれ条件

- `A1`: `SampleDomain.fs:10` の書式付き例外を依存の無い最小例で再現し、最小例のオブジェクトを生成できる。
- `A2`: 書式の引数が 0 個、1 個、2 個の例と部分適用の例を .NET 8 の F# と比較し、捕まえた例外の型、文面、出力が一致する。

## テスト設計

`languages/fsharp/tests/adr0360.rs` の `adr0360_i1_a1_formats_a_failure` で、元の診断を表す最小例がコンパイルでき、例外の文面を取得できることを確かめる。
`adr0360_i1_i2_a2_raises_after_the_last_argument` で、部分適用を挟んだ出力順、例外の型と文面を .NET 8 の出力と比較する。
`adr0360_i3_resolves_locally_defined_failwithf` で、同名のローカル関数を呼ぶことを確かめる。
実行する例は最適化の有無を切り替え、ネイティブと Wasm で同じ出力を確かめる。

## トレードオフ

既存の書式処理を再利用すると、受け付ける書式と書式の結果を `sprintf` とそろえられる。
FSharp.Core の書式のうち既存の下ろしが対応していないものは、`failwithf` でも同じ範囲の非対応として扱う。

## 参考文献

- [ライブラリ調査の記録](../research/2026-12-26-popular-library-build-failures.md) の「F#、OCaml、Koka の複数ファイル入力」。
- demystifyfp、[`d53b4324` の SampleDomain.fs](https://github.com/demystifyfp/FsToolkit.ErrorHandling/blob/d53b432427bcfa3e28a1eda6087796b7cff8345c/tests/FsToolkit.ErrorHandling.Tests/SampleDomain.fs#L10)。
- FSharp.Core、[ExtraTopLevelOperators.failwithf](https://fsharp.github.io/fsharp-core-docs/reference/fsharp-core-extratopleveloperators.html#failwithf) と [Printf.failwithf](https://fsharp.github.io/fsharp-core-docs/reference/fsharp-core-printfmodule.html#failwithf)。
