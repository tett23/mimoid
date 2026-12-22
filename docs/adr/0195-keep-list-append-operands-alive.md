# ADR 0195: リストの連結の結果が指すセルを、連結の後の解放から守る

Status: accepted-pending

## 文脈

リストの連結 `PrimOp::Append` の結果は、右のオペランドのセルをそのまま指す。
ところが、mSSA の参照カウントの挿入は、`Append` の両方のオペランドを借用として扱い、連結がオペランドの最後の使用なら、連結の直後にそのオペランドを `Drop` する。
連結のランタイムは右のオペランドにも、左から写した先頭の値にも `Dup` を出さない。
そのため、右のオペランドの最後の参照が連結の直後に消えると、結果のリストは解放済みのセルを指す。
コードから推すと、左の要素がヒープの値で、左の最後の参照が連結の直後に消えるときも、結果の要素は解放済みのセルを指す（この調査では動かしていない）。

この誤りは、Emet のプログラムで見つかった。
`cs (x : r) = single x ++ cs r`（`cs [] = []`、`single x = [x]`）を `[1, 2, 4]` に当て、整数に符号化する（`enc (x : r) = (x + 1) + 37 * enc r`）と、`aarch64-apple-darwin` では正しい 6958 を返す。
同じ mcore-ir を `wasm32-wasip1` に下ろすと、wasmtime で `out of bounds memory access` の trap になる。
emet の `List.concatMap single [1, 2, 4]` も同じ trap になる。

`x86_64` の native には、これと別の誤りもある。
`__mimoid_append` は 32 バイトのフレームしか取らないのに、`rbp - 40` に出力のセルを置く。
そのため、`[1] ++ [2]` だけで、`x86_64-unknown-linux-gnu` の実行ファイルは segmentation fault になる。

この ADR は、連結の結果が指すセルの参照カウントを連結のランタイムで足し、`x86_64` の `__mimoid_append` のフレームを置いた値が収まる大きさにする。

## 調査した事項

調査は 2026-12-22 から 2026-12-23 に、mimoid の origin/main `4cd4380` で行った。
2026-12-23 の origin/main `0731243` は `4cd4380` に ADR の文書だけを足したもので、下に引くコードの行は `0731243` でも同じである。
Emet の側は、emet のブランチ `impl/adr-0136`（`bd1d154`）の mimoid の依存先を、`4cd4380` の作業ツリーへのパスに替えた写しを使った。
wasm は wasmtime 50.0.1 で動かした。
`x86_64` の実行ファイルは、Docker の `linux/amd64` の `debian:stable-slim` のコンテナで動かした（`uname -m` は `x86_64`）。

1. 最小のプログラムは、上の `cs` と `enc` と `main = enc (cs [1, 2, 4])` である。`emet build --emit mcore-ir` で得た 600 バイトの mcore-ir は、mimoid `d1692b9` の emet と `4cd4380` の emet で同じバイト列になった（`cmp` が一致）。
2. この mcore-ir を `mimoid compile <in> -o <out> --target <triple>` で下ろした結果は次の表のとおりである。wasm の trap は `memory fault at wasm address 0xffff0000 in linear memory of size 0xffff0000` で、終了コードは 134 である。`--no-opt` と `--no-tail-call` を付けても、wasm の trap は変わらない。

   | 入力 | `wasm32-wasip1` | `aarch64-apple-darwin` | `x86_64-unknown-linux-gnu` |
   | --- | --- | --- | --- |
   | `enc (cs [])` | 0 | 0 | 0 |
   | `enc (cs [1])` | 2 | 2 | segmentation fault（139） |
   | `enc (cs [1, 2])` | 113 | 113 | segmentation fault（139） |
   | `enc (cs [1, 2, 4])` | trap（134） | 6958 | segmentation fault（139） |
   | `enc ([1] ++ [2])` | 113 | 113 | segmentation fault（139） |
   | `enc [1, 2, 4]` | （未計測） | （未計測） | 6958 |

3. `--dump-mssa` で見た `cs__direct` は、`BinOp { dst: 19, op: Append, lhs: 14, rhs: 16 }` の直後に `Drop { src: 14 }` と `Drop { src: 16 }` を置く。`v16` は再帰の呼び出し `cs__direct` の結果で、ほかに参照が無い。`v19` はこの関数の戻り値である。
4. `Drop` が入るのは、参照カウントの挿入が、`BinOp` を引数を消費する命令に数えないためである。`perceus_inst_consuming_args`（`crates/mimoid-ir/src/mssa/rc.rs:310-343`）は、`AllocCon` や `Call` などを挙げ、ほかを `_ => Vec::new()`（`rc.rs:342`）とする。
5. wasm の連結のランタイム `build_rt_append`（`crates/mimoid-wasm/src/wasm/runtime_emit.rs:3860`）は、左が 0 のとき（`runtime_emit.rs:3875`）と左が `Nil` のとき（`runtime_emit.rs:3984`）に右をそのまま返す。左が `Cons` のときは、先頭の値を `[lp+16]` から写し（`runtime_emit.rs:4022`）、末尾を `rt_append([lp+24], rhs)` とする（`runtime_emit.rs:4033`）。どの道でも `rt_dup` を呼ばない。
6. native の `__mimoid_append` も同じ形である。`aarch64` は `crates/mimoid-native/src/aarch64.rs:1802` から、`x86_64` は `crates/mimoid-native/src/x86_64.rs:1885` から始まる。リストの枝は、左が `Nil` なら右をそのまま返し、`Cons` なら先頭の値を写して末尾に右との連結を入れ、どちらでも `__mimoid_dup` を呼ばない（`aarch64.rs:1880-1906`、`x86_64.rs:1969-1995`）。
7. `x86_64` の `__mimoid_append` は `asm.rt_prologue(32, is_win)`（`x86_64.rs:1892`）でフレームを取り、出力のセルを `asm.store_m64(RBP, -40, RAX)`（`x86_64.rs:1976`）に置き、再帰の呼び出しの後に `x86_64.rs:1988` で読み直す。`rt_prologue` は Windows でないとき `frame_size` をそのまま `prologue` に渡し（`x86_64.rs:631-634`）、`prologue` は `push rbp`、`mov rbp, rsp` の後に `rsp` をその大きさだけ下げる（`x86_64.rs:131-138`）。そのため `rbp - 40` は `rsp` より下にあり、再帰の `call` が積む戻り番地で上書きされる。同じファイルのほかのランタイムでは、置く値がフレームに収まる（`__mimoid_apply1` はフレーム 48 バイトで最も深い位置が `rbp - 48`、`__mimoid_force` はフレーム 96 バイトで `rbp - 80`）。
8. 原因を切り分けるため、`4cd4380` の写しに二つの変更を試しに入れた。
   - `perceus_inst_consuming_args` に `SsaInst::BinOp { op: PrimOp::Append, rhs, .. } => vec![*rhs]` を足すと、`cs__direct` から `Drop { src: 16 }` が消え、wasm の `enc (cs [1, 2, 4])` は 6958 を返した。`x86_64` は segmentation fault のままだった。
   - `x86_64.rs:1892` のフレームを 48 バイトにすると、`x86_64` の `enc (cs [1, 2, 4])` は 6958 を、`enc ([1] ++ [2])` は 113 を返した。この結果は、一つ目の変更の有無で変わらなかった。
9. 既存の ADR と、手元の実装のブランチ（`impl/adr-0170`、`impl/adr-0172`、`impl/adr-0174`、`impl/adr-0178`、`impl/adr-0182`）の差分には、`PrimOp::Append`、`rt_append`、`__mimoid_append` を変える行が無い（`git diff origin/main...<branch>` の `+` と `-` の行を `grep -c` で数えて 0）。既存の ADR は、[ADR 0003](0003-tier1-build-targets.md)、[ADR 0024](0024-native-callee-guard-and-six-language-sample-parity.md)、[ADR 0072](0072-scala3-standard-library-and-jdk-boundary.md) がこれらの名前を挙げるだけである。
10. emet の CI（ubuntu-24.04、x86_64、emet の PR 204、`bd1d154`、mimoid `d1692b9`）では、emet の `tests/adr0136.rs:308` の `unqualified_foldmap` の native の実行が `status None` で終わったと報告されている。この CI の記録そのものは、この調査では読んでいない。8 の結果から、7 の誤りと同じものと推測する。

## 実装すること

連結のランタイムは、結果が指すことになるセルの参照カウントを、自分で一つ足す。
これにより、`Append` の両方のオペランドを借用とする今の参照カウントの挿入を変えずに、連結の後の `Drop` が結果のセルを解放しなくなる。
[ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md) と [ADR 0146](0146-perceus-ownership-unification-reuse-and-remove-hcon.md) は、引数を所有に回す位置（エスケープの位置）を挙げ、そこに `BinOp` を含めない。
足す場所は、wasm の `build_rt_append` と、`aarch64` と `x86_64` の `__mimoid_append` の三つである。

- 左が 0 のときと左が `Nil` のときは、右を返す前に右を `Dup` する。
- 左が `Cons` のときは、写した先頭の値を `Dup` する。右は、末尾の再帰が左の終わりの `Nil` に着いたときに一度だけ `Dup` される。
- `Dup` には、各ターゲットの既存のランタイム（wasm の `rt_dup`、native の `__mimoid_dup`）を使う。wasm の `rt_dup` は、`2^32` 以上の値、ヒープの先頭に 8 を足した値より小さい値、下位 3 ビットが 0 でない値を数えずに返す（`crates/mimoid-wasm/src/wasm/runtime_drop.rs:107-128`）。`aarch64` と `x86_64` の `__mimoid_dup` は、符号つきで `0xFFF` 以下の値と下位 3 ビットが 0 でない値を数えない（`aarch64.rs:1569-1575`、`x86_64.rs:1636-1644`）。そのため、`(n << 1) | 1` の即値の先頭を `Dup` しても参照カウントは変わらない。
- ただし、閉じた単型のコンストラクタは、生の整数のフィールド（`ClosedCtorFieldKind::RawScalar`）を持ち、ヘッダのオフセット 12 の `ptr_mask` でそのビットを 0 にする（[仕様書](../specifications.md) の参照カウントの段落）。生の整数が 8 の倍数で `0xFFF` より大きいと、上の判定を通ってポインタとして数えられる。そのため、先頭の `Dup` は、左のセルの `ptr_mask` で先頭の位置のビットが立っているときだけ行う。リストのセルが生の整数の先頭を持ちうるかは、この調査では確かめていない。

`x86_64` の `__mimoid_append` のフレームは、置く値がすべて収まる 48 バイトにする。
フレームの大きさは 16 の倍数のまま保ち、`call` の前の `rsp` の揃え方を変えない。

## 実装しないこと

参照カウントの挿入で `Append` の右のオペランドを消費とする変更（調査した事項の 8 の一つ目）は入れない。
この変更は wasm の trap を消したが、文字列の連結では右をバイトの写しに使うだけなので、消費とすると右を解放する場所が無くなる。
文字列とリストで所有の扱いを分けると、型の分からない `Append` の扱いを決める必要も生まれる。

左のセルを再利用して連結する最適化（左が一意なときに末尾を書き換える形）も入れない。
これは性能の変更で、この ADR の誤りとは別に決める。

文字列の連結の枝は変えない。
文字列の連結は新しいセルに両方のバイトを写すので、結果は右のセルを指さない。

## 不変条件

ここでいう「連結の結果」は、`PrimOp::Append` の結果のリストである。
「オペランドを解放する」は、mSSA の `Drop` でオペランドの最後の参照を消すことである。

- `I1`: `Int` のリスト `xs` と `ys` について、`enc (xs ++ ys)` の値は、`wasm32-wasip1`、`aarch64-apple-darwin`、`x86_64-unknown-linux-gnu` のどれでも、試験の Rust のコードで `xs` と `ys` をつないだ列に `enc` の式を当てた値に等しい。右のオペランドが、連結の直後に解放される関数の結果であるときも等しい。
- `I2`: 左のオペランドの要素がヒープの値（文字列）のとき、左のオペランドを連結の直後に解放しても、連結の結果の各要素は元の文字列に等しい。
- `I3`: 連結の結果とオペランドをすべて解放した後のヒープの使用量は、連結の前の使用量に等しい（足した `Dup` が漏れを生まない）。
- `I4`: 文字列の連結の結果は、この ADR の前と同じバイト列である。

境界の入力は次のとおりである。
`cs` は文脈の節の関数、`strs` は `["a", "b"]` を新しく作って返す関数である。
`cs` の再帰は `cs__direct` に下ろされ、残りの深さ 64 から呼ぶたびに 1 を引き、1 より小さくなると CPS の版に移る（`crates/mimoid-ir/src/mcore/tailrec.rs:128`、`tailrec.rs:268-278`、`tailrec.rs:345-348`）。
要素が n 個のリストでは `cs` が n + 1 回呼ばれるので、直接の再帰だけで終わる最長は 63 個で、64 個で初めて CPS に移る（コードから推した値で、動かしていない）。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `enc ([] ++ [])` | 0 | `I1` |
| `enc ([] ++ [2])` | 3 | `I1` |
| `enc ([1] ++ [])` | 2 | `I1` |
| `enc ([1] ++ [2])` | 113 | `I1` |
| `enc (cs [])` | 0 | `I1` |
| `enc (cs [1])` | 2 | `I1` |
| `enc (cs [1, 2])` | 113 | `I1` |
| `enc (cs [1, 2, 4])` | 6958 | `I1`, `I3` |
| `enc (cs [1 .. 63])`（直接の再帰だけで終わる最長） | Rust で計算した値 | `I1`, `I3` |
| `enc (cs [1 .. 64])`（最後の呼び出しが CPS に移る） | Rust で計算した値 | `I1`, `I3` |
| `strs ++ ["c"]` の後に `strs` の結果を `Drop` し、連結の結果の先頭を読む | `"a"` | `I2`, `I3` |
| `"ab" ++ "cd"` | `"abcd"` | `I4` |

## 受けいれ条件

- `A1`: 不変条件の表のすべての行が、`wasm32-wasip1`（wasmtime）、`aarch64-apple-darwin`、`x86_64-unknown-linux-gnu` で期待の値を返す。実行できないターゲットの行は、そのホストの CI で確かめる。
- `A2`: emet の `tests/adr0136.rs` の `unqualified_foldmap` を wasm の行に戻し、この ADR を入れた mimoid の版で、emet の CI の native と wasm の両方が通る。これは emet の側で確かめる。

## テスト設計

試験は `tests/list_append_operands_adr0195.rs` に置き、mcore-ir を Rust の `FrontendCoreModule` で組み立てる（`tests/adr0163.rs` と同じ形）。
各試験は、ホストで動かせるターゲットだけを実行し、wasm は wasmtime があるときに動かす。

- `adr0195_i1_append_matches_expected_enc`: 不変条件の表の `I1` の行を、三つのターゲットで動かし、Rust で計算した `enc` の値と比べる。
- `adr0195_i1_i3_append_of_dropped_call_result`: `enc (cs ...)` の行を動かし、`__mimoid_heap_in_use` を連結の前と後で比べる。native はこの関数を常に出す（`aarch64.rs:2987`、`x86_64.rs:3185`）。wasm はライブラリの形（`WasmFlavor::UnknownUnknown` か `SharedImport`）のときだけ書き出す（`crates/mimoid-wasm/src/wasm/mod.rs:316-319`、`mod.rs:1350`）ので、wasm ではその形で組む。
- `adr0195_i2_i3_heap_heads_survive_lhs_drop`: 文字列のリストを左にして連結し、左を解放した後に結果の要素を読む。
- `adr0195_i4_string_append_unchanged`: 文字列の連結の結果のバイト列を比べる。
- `adr0195_a1_x86_64_append_frame`: `x86_64` の `__mimoid_append` が置く `rbp` からの距離が、`rt_prologue` に渡すフレームの大きさを超えないことを、生成したコードの命令列で確かめる。Linux の `x86_64` の CI では、`enc ([1] ++ [2])` を実行して 113 を確かめる。

## トレードオフ

連結のランタイムで `Dup` を足すと、左の要素ごとに一度、`Dup` の呼び出しが増える。
右のオペランドについては一度の `Dup` が増え、連結の後の借用の `Drop` と対になって残る。
右を消費とする設計なら右の対は消えるが、実装しないことの節のとおり、文字列の連結の所有の扱いが二つに分かれる。
この ADR は、所有の規則を一つに保つことを、対の分の命令の数より優先する。

## 参考文献

なし
