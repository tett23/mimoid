# 人気ライブラリのコンパイルできるファイルの数と、代入の費用の記録

五つの言語の人気ライブラリを一ファイルずつコンパイルし、ADR の実装の前後で通る数を数えた。
通る数は、[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) の誤りを入れたところで減り、ほかの変更ではほぼ減らずに増えた。
数えた最後の版 `164c5f5f` で通るのは、Koka 143、OCaml 367、F# 105、Scala 3 633、Idris 2 146 のファイルである。
異常終了したファイルは、どの版にも無い。

## 数えかた

GitHub Actions の実行 [51840550089](https://github.com/tett23/mimoid/actions/runs/51840550089)（2026-12-25、`ubuntu-latest`、x86_64）で数えた。
ワークフローは `main` に入れない一時的なもので、`164c5f5f` の上の `181e4e86` にある。

- 版ごとに `mimoid-<言語>` を release でビルドし、同じライブラリのファイルに使った。
- ライブラリは、`languages/<言語>/popular-libs.tsv` の 20 個を `scripts/fetch-popular-libs.sh --mode full` で取った。
- `scripts/run-popular-libs.sh --mode full --timeout 10` で、一ファイルずつ、四つのプロセスでコンパイルした。
- 「通る」は終了コード 0、「誤り」は 1 から 100、「異常終了」は 101 以上、「時間切れ」は 10 秒で終わらなかったものである。
- 「増」と「減」は、前の行の版と比べて、新しく通ったファイルと通らなくなったファイルの数である。

コンパイルだけを確かめ、できたプログラムは、F# の公式のテストと代入の費用のほかは動かしていない。
時間切れの数は、機械の混みかたで変わる。
[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) の前の版は、Koka でだけ数えた。

### 落ちた二つのジョブ

次の二つは、`mimoid-fsharp` のビルドが Rust のコンパイルの誤りで止まり、数が無い。
どちらも途中のコミットだけの誤りで、`164c5f5f` はビルドできる。

| ジョブ | 止まった版 | 誤り | 取れなかった数 |
| --- | --- | --- | --- |
| `assignments (fsharp, …)` | `15c8375f` | `src/lower/text.rs:360` の `E0500` と `E0501`（`self` の二重の借用） | F# の可変の欄に書く費用の、三つの版の全て |
| `official (b7020277)` | `b7020277` | `src/typeck.rs:667` の `E0063`（`Inference` の `first_input` が無い） | [ADR 0325](../adr/0325-run-fsharp-top-level-expressions-in-order.md) の前の、公式のテストの数 |

## Koka（329 ファイル）

| 版 | 変更 | 通る | 誤り | 時間切れ | 増 | 減 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `c992f0bb` | 始めの版 | 143 | 186 | 0 | | |
| `9f0f6891` | リテラルのエスケープ | 143 | 186 | 0 | 0 | 0 |
| `c391423c` | [ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) を含む | 128 | 201 | 0 | 0 | 15 |
| `6ff671ec` | [ADR 0310](../adr/0310-lower-early-returns-as-exits.md) | 128 | 201 | 0 | 0 | 0 |
| `1e07d56d` | [ADR 0316](../adr/0316-assign-through-mutable-fields.md) | 128 | 201 | 0 | 0 | 0 |
| `9b2793a1` | [ADR 0309](../adr/0309-use-checked-types-in-the-koka-frontend.md) | 128 | 201 | 0 | 0 | 0 |
| `3d374096` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) | 128 | 201 | 0 | 0 | 0 |
| `455508b8` | Idris 2 の変更 | 128 | 201 | 0 | 0 | 0 |
| `a4c2528d` | 最上位の値の中の関数の呼び出し | 127 | 202 | 0 | 0 | 1 |
| `d053d067` | 効果の直し（[ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) の前） | 127 | 202 | 0 | 0 | 0 |
| `555c3be3` | [ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) | 129 | 200 | 0 | 2 | 0 |
| `46a1b15a` | 名前付き引数の順（[ADR 0327](../adr/0327-read-remaining-koka-expression-forms.md) の前） | 129 | 200 | 0 | 0 | 0 |
| `adcbf735` | [ADR 0327](../adr/0327-read-remaining-koka-expression-forms.md) | 143 | 186 | 0 | 14 | 0 |
| `e5776cb5` | [ADR 0308](../adr/0308-stop-when-no-pattern-matches.md) | 143 | 186 | 0 | 0 | 0 |
| `2e500d74` | [ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) の直し | 143 | 186 | 0 | 0 | 0 |
| `75c08080` | [ADR 0327](../adr/0327-read-remaining-koka-expression-forms.md) の直し | 143 | 186 | 0 | 0 | 0 |
| `164c5f5f` | 最後の版 | 143 | 186 | 0 | 0 | 0 |

[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) で通らなくなった 15 個の文面は、次のとおりである。

| ファイル | 文面 | `164c5f5f` |
| --- | --- | --- |
| `HeikoRibberink__koka-hlib/hlib/ext/list.kk` | ``63:39: unsupported expression `Atom` `` | 通る |
| `HeikoRibberink__koka-ui/tree.kk` | ``7:19: unsupported expression `Atom` `` | 通る |
| `LitFill__util-kk/src/utils/reader.kk` | ``39:5: unsupported expression `WithStat` `` | 通る |
| `koka-community__html/html/html-builder.kk` | ``101:5: unsupported pattern `PatAtom` `` | 通る |
| `koka-community__parsing/parsing/ast-simple.kk` | ``62:24: unsupported expression `Atom` `` | ``62:28: unsupported expression `Atom` `` |
| `koka-community__std/std/core-extras.kk` | ``68:55: unsupported expression `Atom` `` | 通る |
| `koka-community__std/std/effects/search-states.kk` | ``73:11: unsupported pattern `PatAtom` `` | ``42:9: `resume` inside a function value is not supported`` |
| `koka-community__std/std/effects/search.kk` | ``97:11: unsupported pattern `PatAtom` `` | ``94:26: `resume` inside a function value is not supported`` |
| `koka-community__std/std/pretty/printer.kk` | ``70:3: unsupported expression `WithStat` `` | 通る |
| `koka-lang__koka/lib/std/core/exn.kk` | ``67:3: unsupported expression `WithStat` `` | 通る |
| `koka-lang__koka/lib/std/core/list.kk` | ``184:41: unsupported expression `Atom` `` | 通る |
| `koka-lang__koka/lib/std/os/flags.kk` | ``174:10: unsupported pattern `NamedPattern` `` | 通る |
| `koka-lang__koka/lib/std/os/path.kk` | ``132:4: unsupported expression `Block` `` | 通る |
| `koka-lang__koka/lib/std/text/parse.kk` | ``65:3: unsupported expression `HandlerExpr` `` | ``82:5: a clause with a `resume` after another `resume` is not supported`` |
| `samosica__compkoka/src/ck/heap.kk` | ``68:5: unsupported pattern `PatAtom` `` | 通る |

`a4c2528d` で通らなくなった 1 個は `koka-lang__koka/lib/std/core/bytes.kk` で、文面は ``120:33: type mismatch: expected `bytes`, found `() -> _` `` である。
`164c5f5f` では通る。

[ADR 0328](../adr/0328-run-koka-finalizers-when-an-operation-does-not-resume.md) と [ADR 0327](../adr/0327-read-remaining-koka-expression-forms.md) の前に通ったファイルは、後も全て通る。

## OCaml（1,966 ファイル）

| 版 | 変更 | 通る | 誤り | 時間切れ | 増 | 減 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `b0c281e7` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) と [ADR 0313](../adr/0313-read-every-string-escape-and-format.md) の前 | 366 | 1594 | 6 | | |
| `b197a927` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) と [ADR 0313](../adr/0313-read-every-string-escape-and-format.md) | 366 | 1596 | 4 | 0 | 0 |
| `164c5f5f` | 最後の版 | 367 | 1595 | 4 | 2 | 1 |

最後の版で通らなくなったのは `c-cube__ocaml-containers/src/data/CCDeque.ml` で、文面は ``33:25: `Empty` is both an exception and a constructor; write its type, as in `(Empty : exn)` `` である。

## F#（2,309 ファイル）

| 版 | 変更 | 通る | 誤り | 時間切れ | 増 | 減 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `b4dae6d4` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) の F# の前 | 99 | 2203 | 7 | | |
| `4d7b4966` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) | 99 | 2203 | 7 | 0 | 0 |
| `7f326445` | [ADR 0313](../adr/0313-read-every-string-escape-and-format.md) | 99 | 2201 | 9 | 0 | 0 |

`adcbf735` から後の版の数は、同じ実行の分も手元の分も、[F# の範囲、`seq`、文字列の計測記録](2026-12-26-fsharp-ranges-sequences-and-strings.md)にある。

### 公式のテスト（3,645 個）

[ADR 0325](../adr/0325-run-fsharp-top-level-expressions-in-order.md) の `A3` のために、公式のテストをコンパイルして動かした。

| 版 | 変更 | コンパイルできる | 終了コード 0 |
| --- | --- | ---: | ---: |
| `af5d4f1e` | [ADR 0325](../adr/0325-run-fsharp-top-level-expressions-in-order.md) | 730 | 701 |
| `164c5f5f` | 最後の版 | 749 | 721 |

前の版の数は無い（「落ちた二つのジョブ」）。
`af5d4f1e` でコンパイルでき、`164c5f5f` でできないのは、`TieBreakerRule01a.fs` と `TieBreakerRule01b.fs` の 2 個である。

## Scala 3（5,531 ファイル）

| 版 | 変更 | 通る | 誤り | 時間切れ | 増 | 減 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `5abdb630` | [ADR 0310](../adr/0310-lower-early-returns-as-exits.md) の前 | 614 | 4913 | 4 | | |
| `bf419a3d` | [ADR 0310](../adr/0310-lower-early-returns-as-exits.md) | 615 | 4912 | 4 | 1 | 0 |
| `77d1a2d8` | [ADR 0316](../adr/0316-assign-through-mutable-fields.md) の段 1 | 613 | 4916 | 2 | 0 | 2 |
| `6bf69d9f` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) の段 5 | 618 | 4906 | 7 | 5 | 0 |
| `51acdeac` | [ADR 0313](../adr/0313-read-every-string-escape-and-format.md) | 618 | 4905 | 8 | 0 | 0 |
| `f0e7465a` | [ADR 0315](../adr/0315-run-scala-for-loops-and-keep-record-updates.md) | 624 | 4900 | 7 | 6 | 0 |
| `164c5f5f` | 最後の版 | 633 | 4889 | 9 | 15 | 6 |

通らなくなったファイルの文面は、次のとおりである。

| 版 | ファイル | 文面 |
| --- | --- | --- |
| `77d1a2d8` | `http4s__http4s/…/org/http4s/util/SizedSeq.scala` | ``24:23: unresolved name `Seq.empty` `` |
| `77d1a2d8` | `monix__monix/…/forkJoin/StandardWorkerThreadFactory.scala` | `module link error: conflicting function definition '…__StandardWorkerThreadFactory__newThread'` |
| `164c5f5f` | `chipsalliance__chisel/…/chisel3/Width.scala` | ``49:3: unsupported expression `Expr` `` |
| `164c5f5f` | `chipsalliance__chisel/…/experimental/HasTypeAlias.scala` | ``22:82: unsupported expression `ParArgumentExprs` `` |
| `164c5f5f` | `monix__monix/…/rstreams/ReactivePullStrategy.scala` | ``75:5: unsupported expression `Expr` `` |
| `164c5f5f` | `playframework__playframework/…/mvc/Handler.scala` | `module link error: conflicting function definition 'play__api__mvc__Handler__Stage__ctor_args'` |
| `164c5f5f` | `playframework__playframework/…/request/NodePort.scala` | ``25:5: unsupported expression `Expr` `` |
| `164c5f5f` | `slick__slick/…/slick/ControlsConfig.scala` | ``37:19: unsupported expression `ArgumentExprs` `` |

## Idris 2（695 ファイルと、標準ライブラリの 150 ファイル）

標準ライブラリは、`scripts/fetch-lang-libs.sh idris2-std` で取り、60 秒を限りに `--emit mcor` でコンパイルした。

| 版 | 変更 | 通る | 誤り | 時間切れ | 増 | 減 | 標準ライブラリで通る |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `e5e3fb4b` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) の前 | 136 | 557 | 2 | | | 84 |
| `b07b2242` | [ADR 0312](../adr/0312-follow-each-languages-numbers-and-bounds.md) | 136 | 557 | 2 | 0 | 0 | 84 |
| `793a1d8e` | [ADR 0313](../adr/0313-read-every-string-escape-and-format.md) | 136 | 557 | 2 | 0 | 0 | 84 |
| `0e344f48` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の前 | 137 | 556 | 2 | 1 | 0 | 84 |
| `735f1c10` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の `!`、イディオムなど | 144 | 549 | 2 | 7 | 0 | 98 |
| `b432a5d9` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の依存対 | 150 | 543 | 2 | 6 | 0 | 105 |
| `daf56706` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の `with` | 152 | 540 | 3 | 2 | 0 | 122 |
| `72931cb4` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の `_` と `%search` | 152 | 540 | 3 | 0 | 0 | 125 |
| `4a5d07be` | リンクの直し | 152 | 541 | 2 | 0 | 0 | 125 |
| `725e1779` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の引用 | 158 | 535 | 2 | 6 | 0 | 128 |
| `f4276410` | [ADR 0323](../adr/0323-lower-remaining-idris-forms.md) の直し | 158 | 535 | 2 | 0 | 0 | 128 |
| `164c5f5f` | 最後の版（[ADR 0307](../adr/0307-reject-unsupported-expressions-and-patterns.md) の `55730f29` を含む） | 146 | 547 | 2 | 0 | 12 | 116 |

最後の版で通らなくなった 24 個（ライブラリの 12 個と標準ライブラリの 12 個）の文面は、全て ``cannot determine the value of `…` `` である。

## Koka のベクトルを埋める費用

[ADR 0316](../adr/0316-assign-through-mutable-fields.md) の `A3` のために、同じ実行で命令数と時間を取った。
機械は Intel Xeon Platinum 8370C で、命令数は `valgrind --tool=cachegrind`、時間は 21 回の中央値である。

```koka
fun main()
  var v := vector(1000, 0)
  for(0, 999) fn(i)
    v[i] := i
  println(v[999])
```

| 長さ | `165abeac`（前） | `1e07d56d`（後） | `164c5f5f` | 時間（前 → 後 → 最後、ミリ秒） |
| ---: | ---: | ---: | ---: | --- |
| 1 | 154,333 | 154,432 | 154,435 | 3 → 3 → 3 |
| 1,000 | 710,118 | 809,118 | 809,121 | 3 → 3 → 3 |
| 100,000 | 56,537,706 | 66,437,706 | 66,437,709 | 9 → 10 → 10 |

一回の代入あたり、およそ 99 命令増えた。

## F# の可変の欄に書く費用

CI のジョブが落ちたので、手元で計った。
計測は 2026-12-26 に、Apple M1 Max、macOS 27.0 で、`1d8aed74` の `mimoid-fsharp`（release）が作った aarch64 の実行ファイルを `/usr/bin/time -l` で 5 回ずつ動かした。
ほかの作業が動いていて、1 分間のロードアベレージは 190 ほどだった。

```fsharp
module Main

type R = { mutable A: int; B: int }

let rec go (r: R) n =
  if n = 0 then r.A
  else
    r.A <- n
    go r (n - 1)

[<EntryPoint>]
let main _ =
  printfn "%d" (go { A = 0; B = 2 } 1000000)
  0
```

| 書く回数 | 命令数（百万、最小） | 時間（秒、中央値） |
| ---: | ---: | ---: |
| 0 | 11.4 | 0.00 |
| 1,000,000 | 83.3 | 0.01 |

繰り返しの一回は、呼び出しと比較を含めて、およそ 72 命令である。
`time` の表示は 0.01 秒きざみなので、時間は目安である。
前の版とは比べていない。
