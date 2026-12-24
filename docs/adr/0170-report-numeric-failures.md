# ADR 0170: 数の計算の意味をターゲットの間でそろえ、失敗の起こしかたをフロントエンドが選ぶ

Status: superseded [{"part":"失敗 `6` になる境を `2^4096` とする部分（文面、終了コード、組み込みは変えない）","by":["docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"],"kind":"replace"},{"part":"実装しないことのうち、Haskell の `ArithException` などの例外の型と、Haskell の捕まえない例外の終了コードと文面","by":["docs/adr/0190-check-the-type-of-haskell-exceptions.md"],"kind":"supplement"},{"part":"型とデータ構造のうち、`RuntimeFailure::ALL` の要素の数を 6 個とする部分に、失敗 `13` を足すこと","by":["docs/adr/0191-stop-on-invalid-characters.md"],"kind":"supplement"},{"part":"失敗の組み込みを、値を使わない計算の中で消してよい決定に、`__unsupported` の例外を足すこと","by":["docs/adr/0259-stop-on-unsupported-externals.md"],"kind":"supplement"},{"part":"ライブラリと `Obj` が失敗の文面を書かず、プロセスを終えないことに、文面を書いて終える設定を足すこと（既定は変えない）","by":["docs/adr/0234-report-runtime-failures-from-language-executables.md"],"kind":"supplement"}]

## 文脈

mimoid の正確な整数（`SmallInt`）は、絶対値が `2^4096` 未満の整数を表す。
計算の結果がこの範囲を超えると、ネイティブの実行形式は何も書かずに SIGTRAP で終わり、wasm は `unreachable` で止まる。
利用者には、止まった理由が分からない。

[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) は循環サンクを、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) は照合の失敗と前提の失敗を、`mimoid: runtime error <値>: <説明>` の文面と終了コード `70` で知らせる。
[ADR 0167](0167-report-uncaught-exceptions.md)は、捕まえられなかった例外を同じ形で知らせる。
上限の超過は、この形にそろっていない。

`tett23/emet ADR 0144` は、`Int` と `Nat` を正確な整数に下ろす。
固定幅の整数（`Int8` など）の計算は、結果が型の範囲に入らなければ止める。
この変更の後は、emet のプログラムが、上限の超過、`0` での除算、64 ビットに入らない値の受け渡し、固定幅のあふれで止まる。
後の三つは emet が下ろした式の中で見つかるので、emet から mimoid の失敗を起こす方法が要る。
しかし、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の後は、mimoid が知らない名前の組み込みを拒むので、emet だけでは足せない。

数の失敗の扱いは、言語ごとに違う。
`0` での除算は、Haskell、OCaml、F#、Scala では捕まえられる例外になり、Koka の `/` では値 `0` になる。
mimoid の IR は、各言語の挙動に合わせられなければならない。
しかし、今の `Div`、`Mod`、`FloatToInt` は、ターゲットによって値を返したり止まったりするので、フロントエンドが頼れる意味を持たない。

この ADR では、IR がどのターゲットでも同じ意味の部品を持ち、どれを使うかをフロントエンドが言語に合わせて決める。
そのために、`Div`、`Mod`、`FloatToInt` の意味を一つに定め、数の失敗で止まる言語のための四つの組み込みを足す。
`2^4096` の上限は mimoid の制限で、上限の無い整数を持つ言語の挙動とは違うが、この ADR では変えず、どの言語でも同じ形で知らせる。
あわせて、実行しない式の超過でプログラムが止まる誤りを直す。

## 調査した事項

調査は 2026-12-22 に、`tett23/mimoid` の main のコードで行った。
行番号は、全て main の `efef4ac` のものである。
上限の超過と実行しない式の実行には、ブランチ `impl/adr-0163`（`10eda17`）のデバッグ版のライブラリで、mcore-ir の小さなモジュールを作った。
対象は、aarch64-apple-darwin と wasm32-wasip1（wasmtime 50.0.1）である。
x86_64 は、コードを読んだだけで、動かしていない。

### 上限の超過

| 式 | ネイティブ | wasm |
| --- | --- | --- |
| `2^4095 + 2^4095` | 出力なし、SIGTRAP（終了コード `133`） | `unreachable` で停止 |
| `2^2047 * 2^2047` | 正しい値 | 正しい値 |
| `2^2048 * 2^2048` | 出力なしで停止 | `unreachable` で停止 |

止める処理は、計算の結果を即値か箱にまとめるランタイムの関数の中にある。

1. aarch64 は、`DATA_OFF_ERR` に `6`（`NATIVE_ERR_NUMERIC_OVERFLOW`）を書く。`TrapMode::WasmTrap` なら `brk` で止まり、ほかは値を `0` にして続ける（`crates/mimoid-native/src/aarch64.rs:4260-4270`）。
2. x86_64 は、`ud2` を使うほかは同じである（`crates/mimoid-native/src/x86_64.rs:4529-4538`）。
3. wasm は、いつも `unreachable` で止まる。`GL_ERROR` に `6` を書くのは、計量が有効なときだけである（`crates/mimoid-wasm/src/wasm_embed.rs:1306-1318`）。

[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の `RuntimeFail` は、別の場所で止める。
ネイティブは、実行形式のランタイムの関数 `__mimoid_runtime_fail` を呼ぶ（`aarch64.rs:8057-8076`）。
wasm にはこの関数が無く、`RuntimeFail` のある場所に、書き出しと終了の命令を直接並べる（`crates/mimoid-wasm/src/wasm/codegen.rs:2749-2775`）。
文面のデータは、`RuntimeFail` を持つプログラムにだけ入る（`crates/mimoid-native/src/lib.rs:1217`）。

ライブラリでは、二つの失敗の終わり方が違う。
`RuntimeFail` が `0` を返して戻るのは、計量が有効で `TrapMode::StructuredError` のネイティブだけである。
計算の超過は、計量が無効でも、`TrapMode::StructuredError` なら `0` にして続ける。

### 実行しない式の超過

最適化は、実行しない式の正確な計算を先に行い、プログラムを止めることがある。
次の二つのプログラムは、どちらも超過する式を実行しない。
しかし、ネイティブは出力なしで止まり、wasm は `unreachable` で止まった。

| プログラム | 期待 | 結果 |
| --- | --- | --- |
| `f c k = if c == 0 then k else k * k` を `f 0 (2^4000)` で呼ぶ | `2^4000` | 停止 |
| `i < n` の間 `k * k` を足すループを、`n` を `0`、`k` を `2^4000` にして呼ぶ | `acc` の始めの値 | 停止 |

`is_pure_hoistable_inst` は、`Neg`、`Add`、`Sub`、`Mul` を、値の型を見ずに、いつ実行してもよい命令とする（`crates/mimoid-ir/src/mssa/cfg.rs:318-356`）。
分岐を `Select` に変える処理（同 222-286 行）と、ループの前へ命令を動かす処理（同 790 行から）が、この判定を使う。
二つめのプログラムの mSSA では、`k * k` がループの前の `bb0` にあった。
共通部分式の除去も、同じ判定で対象を選ぶ（同 1126、1199 行）。
この段階の仮想レジスタの型は、フロントエンドが決めたもののほかは `Unknown` である（`crates/mimoid-ir/src/mssa/lower.rs:421`）。
そのため、結果の型が `Unknown` かどうかでは、生の整数の計算と正確な計算を分けられない。

mCore の純粋さの推論も、正確な整数の `Add`、`Sub`、`Mul`、`Neg` を `TotalPure` とする（`crates/mimoid-ir/src/mcore/purity.rs:106-110`）。
`Div` と `Mod` は、`PartialPure` である。
この推論は変数の型を受け取らないので、`k * k` が正確な計算かを区別できない。

`TotalPure` の小さな式は、サンクにしても先に計算される。
`strictify_thunks` は、使われるか分からないサンクでも、値が 8 節点以下の `TotalPure` の式なら、ふつうの束縛に変える（`crates/mimoid-ir/src/mcore/thunk.rs:458-462,764-784`）。
循環しない `LetRec` の束縛にも、同じ変換がある（`crates/mimoid-ir/src/mcore/simplify.rs:311-315,1433-1443`）。
したがって、使わない分岐にある `lazy (k * k)` も、上の二つと同じ理由で止まると推測する。
この形は、まだ動かしていない。

使わない値の計算は、最適化で消える。
`2^4000` の 2 乗を計算して捨て、`5` を返す関数は、`5` を返した。

### エラーの値

使われている値は、次のとおりである。

| 値 | 名前 | 出どころ |
| --- | --- | --- |
| `1` から `6` | `STEP_LIMIT`、`DEPTH_LIMIT`、`CYCLIC_THUNK`、`HEAP_LIMIT`、`HOST_EFFECT`、`NUMERIC_OVERFLOW` | `crates/mimoid-native/src/lib.rs:1032-1037`、`crates/mimoid-wasm/src/wasm_embed.rs:30-35` |
| `7`、`8` | `MATCH_FAIL`、`ASSUME_FAIL` | [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) |
| `9` | `UNCAUGHT_EXCEPTION` | [ADR 0167](0167-report-uncaught-exceptions.md) |

main の定数を調べた範囲では、`1` から `9` が使われ、`10` 以上の値を使うものは無かった。
上限の超過には、既に `6` がある。

### 生の整数と小数の計算のターゲットの差

main の `469abcf`（`crates/` は `efef4ac` と同じ）で、演算を一つだけ持つ mcore-ir のモジュールを作り、実行形式にして動かした。
x86_64 の列は、コードからの推測である。

| 演算 | aarch64 | wasm | x86_64（推測） |
| --- | --- | --- | --- |
| `Div` 7, 0 | `0` | 停止 | SIGFPE |
| `Mod` 7, 0 | `7` | 停止 | SIGFPE |
| `Div` 最小値, -1 | 最小値 | 停止 | SIGFPE |
| `Mod` 最小値, -1 | `0` | `0` | SIGFPE |
| `UDiv` 7, 0 と `UMod` 7, 0 | どちらも `0` | 同じ | 同じ |
| `Shl` 1, 64 | `1` | `1` | `1` |
| `Shl` 1, -1 | 最小値 | 最小値 | 最小値 |
| `AShr` -8, 65 | `-4` | `-4` | `-4` |
| `FloatToInt` 1e30 | 最大値 | 停止 | 最小値 |
| `FloatToInt` -1e30 | 最小値 | 停止 | 最小値 |
| `FloatToInt` NaN | `0` | 停止 | 最小値 |

差があるのは、`Div`、`Mod`、`FloatToInt` だけである。
aarch64 は `sdiv` と `msub`、x86_64 は検査の無い `idiv`（`crates/mimoid-native/src/x86_64.rs:6749-6758`）、wasm は `i64.div_s` と `i64.rem_s`（`crates/mimoid-wasm/src/wasm/codegen.rs:1025-1026`）を使う。
`FloatToInt` は、順に `fcvtzs`、`cvttsd2si`（`x86_64.rs:6481-6484`）、`i64.trunc_f64_s`（`codegen.rs:601-606`）を使う。
`FloatToInt` は、いつ実行してもよい命令の一覧に入っている（`crates/mimoid-ir/src/mssa/cfg.rs:335`）。
wasm では、実行しない分岐の `FloatToInt` が先に動いて止まるおそれがあるが、試した一つのプログラムでは起きなかった。

生の `Add`、`Sub`、`Mul` は、定数の計算（同 1363-1365 行）とどのターゲットの命令も、2 の補数で折り返す。

### 言語ごとの挙動

言語の挙動は、処理系で動かすか、公式の文書とソースで確かめた。

| 言語 | 確かめかた |
| --- | --- |
| Haskell | GHC 9.14.1 で実行 |
| F# | .NET SDK 6.0.403 で実行 |
| Scala 3 | 処理系は動かしていない。同じ JVM の整数演算を、Java で実行した |
| OCaml | 処理系が無く、動かしていない。`ocaml/ocaml` `fa9d197` の `stdlib/stdlib.mli:292-399,616-619` と `runtime/printexc.c:130,161` を読んだ |
| Koka | 処理系が無く、動かしていない。`koka-lang/koka` `a73c1c10` の `lib/std/core/int.kk:103-137` と `lib/std/num/int64.kk:273-280,464-545` を読んだ |
| Idris 2 | 処理系が無く、動かしていない。`idris-lang/Idris2` `cecc1d5d9d` の `libs/prelude/Prelude/Num.idr:90-133` と `support/chez/support.ss:33-105` を読んだ |
| emet | `tett23/emet ADR 0144` の決定を読んだ |

| 言語 | 既定の整数のあふれ | 商の丸め | `0` での除算 | 最小値を `-1` で割る | 使わない除算の失敗 | 捕まえない例外の終了コード |
| --- | --- | --- | --- | --- | --- | --- |
| Haskell（`Int`） | 折り返す | `quot` は切り捨て、`div` は床 | 例外 `divide by zero` | `quot` は例外 `arithmetic overflow`、`rem` は `0` | 起きない（遅延） | `1` |
| OCaml（63 ビットの `int`） | 折り返す | 切り捨て | 例外 `Division_by_zero` | 最小値と `0` になると読める（推測）。文書は、演算が `2^Sys.int_size` を法とし、あふれで失敗しないと書く | 起きる（正格） | `2` |
| F#（32 ビットの `int`） | 折り返す | 切り捨て | 例外 `DivideByZeroException` | 商も剰余も例外 `OverflowException` | 起きる | `134` |
| Scala 3（32 ビットの `Int`） | 折り返す | 切り捨て | 例外 `ArithmeticException` | 商は最小値、剰余は `0` | 起きる | `1` |
| Koka（`int64`） | 折り返す | `/` はユークリッド、`cdiv` は切り捨て | `/` は `0`、`%` は被除数。`cdiv` は例外 | `/` は最小値、`%` は `0`。`cdiv` は例外 | `cdiv` は起きる | 未確認 |
| Idris 2（`Int`） | 折り返す | ユークリッド | 部分関数。当てはまる節が無く、止まる | 折り返して最小値 | 未確認 | 未確認 |
| emet（固定幅の型） | 失敗 `12` で止まる | `quot` は切り捨て、`div` は剰余が `0` 以上 | 失敗 `10` で止まる | 失敗 `12` で止まる | 消えてよい | 例外ではなく `70` |

「切り捨て」は `0` の方向、「床」は小さい方向へ丸める。
「ユークリッド」は、剰余が `0` 以上になるように丸める。

OCaml、Koka、Idris 2、emet の「使わない除算の失敗」は、正格な評価の規則と上の文書からの判断で、処理系では動かしていない。
Haskell の `Integer`、Koka の `int`、Idris 2 の `Integer`、F# の `bigint`、Scala の `BigInt` は、`2^4096` に上限を置かない。
F# の `bigint` と、Scala の `BigInt` が使う JVM の `BigInteger` では、`2^5000` の 2 乗を計算できた。
emet の `Int` も上限の無い整数だが、`tett23/emet ADR 0144` は、mimoid の上限で止まることを受けいれている。

変換とシフトも、言語ごとに違う。

| 言語 | `300` を 8 ビットの符号つきにする | 幅と同じ量の左シフト | `1e30` を整数にする |
| --- | --- | --- | --- |
| Haskell | `44` | `0` | 一定しない。下の表のとおり |
| F# | `44` | 量を 32 で割った余りを使い、`1` | `2147483647`（aarch64 での実行） |
| Scala 3（JVM） | `44` | 同じく `1` | `2147483647` |
| OCaml | 既定の型には無い | `Sys.int_size` を超える量と負の量は未規定 | 未規定 |
| Koka（`int64`） | 未確認 | 量を 64 で割った余りを使う | 未確認 |
| Idris 2 | 折り返す | 整数のシフトの後に幅で切り、`0` | 未確認 |
| emet | 失敗 `12` で止まる | 今の評価器の `Bits.shiftL` は、量を 64 で割った余りを使い、負の量は `0` とみなす | `tett23/emet ADR 0146` が、範囲を確かめてから変換すると決める |

GHC 9.14.1（arm64）で、`1e30` を `Int` に変換した結果は、最適化の設定と、値が定数かどうかで変わった。

| 式 | `-O0` | `-O1` と `-O2` |
| --- | --- | --- |
| `truncate`、定数 | `5076964154930102272` | `5076944270305263616` |
| `truncate`、実行時の値 | `5076964154930102272` | `9223372036854775807` |
| `double2Int`、定数 | `9223372036854775807` | `5076944270305263616` |
| `double2Int`、実行時の値 | `9223372036854775807` | `9223372036854775807` |

したがって、範囲の外の変換には、合わせるべき一つの値が Haskell に無い。

### 今の mimoid のフロントエンドの結果

同じ試験のプログラムを、main の `469abcf` のフロントエンドで aarch64-apple-darwin の実行形式にして動かした。
フロントエンドが作る wasm は、`golem_host::rt_putstr` を取り込むので wasmtime では起動できず、動かしていない。

| 言語 | 言語と合うもの | 言語と違うもの |
| --- | --- | --- |
| Haskell | 64 ビットの折り返し、シフト、使わない除算 | `0` での `quot`、`div` が `0`、`rem`、`mod` が `7`。最小値の `quot` が最小値。`Int8` への変換が `300` |
| OCaml | 折り返し。ただし、[仕様](../specifications.md)のとおり 64 ビットの幅で折り返す | `7 / 0` が `0`、`7 mod 0` が `7` で、例外にならない |
| F# | `int64` の折り返し | `7 / 0` が `0`、`7 % 0` が `7`。最小値を `-1` で割っても例外にならない。`int` が 32 ビットで折り返さず、`1 <<< 32` が `0` になる |
| Scala 3 | 最小値の剰余 | `7 / 0` が `0`、`7 % 0` が `7`。`Int` が 32 ビットで折り返さない |
| Koka | 試した 11 項目の全て。`cdiv` の例外は、結果を使わなくても起きる | 無し |
| Idris 2 | 64 ビットの折り返し | 中置の `div` が計算されず、左辺を返す（`100 div 3` が `100`）。`7 mod 0` が `7` で止まらず、`-7 mod 2` が `1` でなく `-1` になる |

Koka は、除数を調べる分岐と例外を、フロントエンドが今の IR の部品で組み立てている（`languages/koka/src/externs.rs:143-170`）。
OCaml にも、同じ形で `Division_by_zero` を投げる `div_checked` がある（`languages/ocaml/src/externs.rs:1223-1230`）。
`Int64.div 7L 0L` に当たる計算は、値を出さずに終了コード `1` で終わった。
ただし、演算子の `/` と `mod` を変換する経路は、これを通らない（`languages/ocaml/src/lower.rs:3247-3248`）。
したがって、例外を選ぶ言語に、新しい IR の部品は要らない。

正格な束縛の中の `Throw` は、値を使わなくても最適化で消えない。
純粋さの推論が、`Throw` と `TryCatch` を `MutOrHostEffect` とするためである（`crates/mimoid-ir/src/mcore/purity.rs:130-132`）。

## 実装すること

### IR の部品とフロントエンドの分担

IR は、どのターゲットでも同じ意味の部品を持つ。
フロントエンドは、自分の言語の挙動になるように、部品を選んで組み立てる。
IR とバックエンドは、`source_lang` などで言語を見分けて、数の計算の意味を変えない。

| 部品 | 全てのターゲットでの意味 | 使う場面 |
| --- | --- | --- |
| 生の `Add`、`Sub`、`Mul`、`Neg` | 64 ビットの 2 の補数で折り返す | 折り返す言語。狭い幅は、符号つきなら `Shl` と `AShr`、符号なしなら `BitAnd` か、`Shl` と `LShr` で切る |
| 生の `Div`、`Mod` | 止まらない。値は次の節の表のとおり | 値を返す言語と、除数を調べた後の計算。床とユークリッドの除算は、商と剰余を符号で直して作る |
| `UDiv`、`UMod` | `0` で割ると `0` | 同じ |
| `Shl`、`AShr`、`LShr` | 量を 64 で割った余りを使う | 量の扱いが違う言語は、先に量を調べる |
| `FloatToInt` | 止まらない。値は次の節の表のとおり | 扱いが違う言語は、先に範囲を調べる |
| `Throw`、`TryCatch` | 例外を投げ、捕まえる。正格に実行する計算の中では、値を使わなくても消えない | 失敗が、捕まえられる例外になる言語 |
| 四つの組み込み | 文面を書いて止まる。捕まえられない | 失敗が、プログラムの停止になる言語 |
| 正確な `Add`、`Sub`、`Mul` | 上限まで正確に計算し、超えると失敗 `6` で止まる | 上限の無い整数を持つ言語 |

生の `Add` などの折り返し、`UDiv`、`UMod`、シフトは、今の意味を変えず、仕様に書く。
既にどのターゲットでも同じで、折り返す言語にも、調べてから使う言語にも使えるためである。
商を符号で直す例は、Koka の `euclid` にある（`languages/koka/src/externs.rs:145-186`）。

正格に実行する計算で、使わない値の失敗を残す必要がある言語は、`Throw` を使う。
評価しないサンクの中の `Throw` は、実行されないので例外を投げない。
四つの組み込みは、使わない値の計算の中では消えてよいので、失敗が消えてよい言語だけが直接使う。

mimoid が作る入口は、捕まえない例外を [ADR 0167](0167-report-uncaught-exceptions.md) のとおり、失敗 `9` と終了コード `70` で知らせる。
言語の終了コードと文面に合わせる部品は今は無く、別の ADR で足す。
戻り値を終了コードにできるのは、C の `main` とリンクする経路だけである（`languages/common/src/cli.rs:345-348`）。
終了コード `70` は、四つの組み込み、上限の超過、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) と [ADR 0167](0167-report-uncaught-exceptions.md) の失敗に使う。

### 除算と、小数から整数への変換の意味

生の `Div`、`Mod`、`FloatToInt` を、どのターゲットでも止まらない計算にする。

| 演算 | 値 |
| --- | --- |
| `Div` x, 0 | `0` |
| `Mod` x, 0 | `x` |
| `Div` 最小値, -1 | 最小値 |
| `Mod` 最小値, -1 | `0` |
| ほかの `Div` と `Mod` | `0` の方向へ丸めた商と、その剰余 |
| `FloatToInt` に 64 ビットの範囲より大きい値 | 最大値 |
| `FloatToInt` に範囲より小さい値 | 最小値 |
| `FloatToInt` に NaN | `0` |

値は、今の aarch64 の結果と同じである。

- x86_64 の `Div` と `Mod` は、除数が `0` と `-1` のときに `idiv` を使わない。
- wasm の `Div` は、除数が `0` と `-1` のときに `i64.div_s` を使わない。`Mod` は、`0` のときに `i64.rem_s` を使わない。
- 除数が `0` と `-1` のどちらでもない定数なら、どのターゲットも検査を出さない。
- x86_64 の `FloatToInt` は、`cvttsd2si` の結果が最小値のときだけ、元の値を調べて直す。
- wasm の `FloatToInt` は、`i64.trunc_sat_f64_s` を使う。
- 定数の計算（`eval_const_int_arith`）は、上の値を返してもよい。返すなら、表と同じ値にする。

`Div` と `Mod` の純粋さは、`PartialPure` のままとする。
動かしても誤りにはならなくなるが、除算は遅いので、実行しない除算を先に動かさない。

### 上限の超過の報告

正確な計算が上限を超えたときの振る舞いを、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の `RuntimeFail` と同じにする。

| 出力 | 振る舞い |
| --- | --- |
| ネイティブの実行形式（`EmitKind::Auto` と `Exe`） | `mimoid: runtime error 6: numeric overflow\n` を標準エラー出力へ書き、終了コード `70` で終わる。`TrapMode` と計量の設定によらない |
| wasm32-wasip1 の実行形式 | 同じ文面を `fd_write(2, …)` で書き、`proc_exit(70)` を呼ぶ。`TrapMode` と計量の設定によらない |
| Windows の実行形式 | 文面を書かず、終了コードだけを `70` にする（[ADR 0167](0167-report-uncaught-exceptions.md) と同じ） |
| ライブラリ、ネイティブの `Obj`、wasm32-wasip2 の `ComponentCore`、wasm32-unknown-unknown | 「ライブラリでの知らせ方」の表のとおり |

ネイティブの超過の処理は、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の `__mimoid_runtime_fail` を、値 `6` で呼ぶ。
wasm では、`RuntimeFail` の場所に並べている命令を、失敗の値を受け取るランタイムの関数に移す。
`RuntimeFail` と、正確な計算の結果をまとめる関数は、どちらもこの関数を呼ぶ。
どちらの処理も、ヒープの確保とサンクの強制をしない。

上限の無い整数を持つ言語では、正しい挙動は、計算した値を返すことである。
mimoid は `2^4096` 以上の値を表せないので、この点では、各言語の挙動に合わせられない。
言語の例外にしても正しい挙動にはならないので、どの言語でもこの失敗で止め、違いを[仕様](../specifications.md)に書く。
上限を上げるかは、別の ADR で決める。

文面のデータと処理は、`RuntimeFail` か正確な計算を持つプログラムにだけ入れる。
wasm では、`fd_write` と `proc_exit` の取り込みと、`GL_ERROR` も、同じ条件で入れる。

### ライブラリでの知らせ方

ライブラリは、文面を書かず、プロセスを終えない。
呼び出し元は、[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の `__mimoid_last_error()` で、失敗を調べる。

計算の超過と四つの組み込みは、同じ条件で止める。

| 出力 | 計量 | `TrapMode` | 計算の超過 | 四つの組み込み |
| --- | --- | --- | --- | --- |
| ネイティブ | 有効 | `StructuredError` | エラーの値を書き、`0` を結果として続ける | エラーの値を書き、その関数から `0` を返す |
| ネイティブ | 無効 | `StructuredError` | エラーの値を書き、停止命令で止まる | 同じ |
| ネイティブ | 問わない | `WasmTrap`（既定） | エラーの値を書き、停止命令で止まる | 同じ |
| wasm | 問わない | 問わない | `GL_ERROR` に値を書き、`unreachable` で止まる | 同じ |

今と違うのは、次の二点である。

- 計量が無効なネイティブの `StructuredError` で、計算の超過が `0` で続かずに止まる。
- wasm が、計量が無効でも `GL_ERROR` に `6` を書く。

組み込みの列は、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) が `RuntimeFail` に定めた扱いのままである。
[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の決定は変えず、計算の超過をそれにそろえる。
[ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md) の循環サンクが、計量の有無によらず `0` で戻ることも変えない。

計量が有効な `StructuredError` で失敗した後の戻り値は、正しくない。
呼び出し元は、戻り値を使う前に `__mimoid_last_error()` を調べ、`0` でなければ戻り値を捨てる。
この決まりを[仕様](../specifications.md)に書く。

### 数の失敗を起こす組み込み

数の失敗でプログラムを止める言語のために、次の四つの組み込みを、`BACKEND_BUILTINS` に足す。
失敗を例外にする言語は、`__numeric_overflow` のほかの三つを使わず、`Throw` を使う。
どれも引数を取らず、値を返さずに実行を止める。

| 組み込み | 値 | 文面 |
| --- | --- | --- |
| `__numeric_overflow` | `6` | `mimoid: runtime error 6: numeric overflow\n` |
| `__division_by_zero` | `10` | `mimoid: runtime error 10: division by zero\n` |
| `__integer_out_of_range` | `11` | `mimoid: runtime error 11: integer out of 64-bit range\n` |
| `__fixed_width_overflow` | `12` | `mimoid: runtime error 12: fixed-width integer overflow\n` |

`__numeric_overflow` は、フロントエンドが組み立てた計算（冪など）が、実際に計算する前に上限の超過を見つけたときに使う。
`__integer_out_of_range` は、正確な整数を生の 64 ビット整数に直すときに使う。
`__fixed_width_overflow` は、固定幅の整数の計算の結果が、型の範囲に入らないときに使う。
範囲はフロントエンドが調べ、mimoid は組み込みに達したら止めるだけである。

変換は、`__match_fail` と同じ形で `SsaTerm::RuntimeFail` に下ろす。
純粋さは、[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の二つの組み込みと同じ `PartialPure` とする。

### 実行しない式の計算をしない

正確な整数の `Add`、`Sub`、`Mul` は、実行を止めうる命令として扱う。
範囲は正と負で対称なので、`Neg` は超過しない。
`Neg` と整数の比較の扱いは変えない。

`Add`、`Sub`、`Mul` は、両辺が生の整数だと分かるときだけ、止まらない命令とする。
分からないときは、正確な計算とみなす。
生の整数だと分かるのは、次の値である。

- 生の整数のリテラル
- 型が `Scalar` だと宣言された仮引数、フィールド、呼び出しの結果
- 比較、ビット演算、長さとバイトの読み出し、`Div`、`Mod`、`UDiv`、`UMod`、`FloatToInt` のように、結果がいつも生の値である演算の結果
- 上の値だけから、`Add`、`Sub`、`Mul`、`Neg`、`Copy`、`Select` で作った値
- 全ての入り口から上の値だけを受け取る、ブロックの引数

正確な整数のリテラル、型の決まっていない仮引数とフィールド、サンクとクロージャの結果、配列と参照から読んだ値は、生の整数だと分からない値である。

この判定を、次の二つに使う。

- mSSA では、分岐を `Select` に変える処理と、ループの前へ命令を動かす処理が使う。生の整数だと分からない `Add`、`Sub`、`Mul` は動かさない。
- mCore の純粋さの推論は、生の整数だと分かる変数の集合を受け取る。両辺が生の整数だと分からない `Add`、`Sub`、`Mul` を `PartialPure` とする。集合を渡さない呼び出しでは、変数は全て分からないとみなす。

共通部分式の除去は、この判定を使わず、今と同じ命令を対象にする。
先に必ず実行した計算の結果を使い直すだけで、実行しない計算を増やさないためである。
`is_pure_hoistable_inst` は、動かしてよいかの判定と、使い直してよいかの判定の二つに分ける。

生の整数だけの計算は、今と同じく動かせる。

使わない値の計算を消すことは許す。
プログラムの値に使わない計算が超過しても、プログラムは止まらなくてよい。
この決まりは、正確な計算と四つの組み込みのもので、正格に実行する計算の中の `Throw` には当てはまらない。

### 前の決定との関係

[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) は、この ADR を「フロントエンドが除数を調べて `__division_by_zero` を使うと書く」と説明している。
この説明は、この ADR の前の草案のものである。
この ADR では、例外になる言語は `Throw` を使い、止まる言語だけが `__division_by_zero` を使う。
Haskell のフロントエンドが例外を投げるという、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) の決定は変えない。

[ADR 0172](0172-fix-koka-exact-integer-edges.md) が、この ADR に任せた上限の超過の文面と終了コードは、「上限の超過の報告」で決める。

## 実装しないこと

- `2^4096` の上限の変更。上限の無い整数を持つ言語との違いが残る。変える大きさは「トレードオフ」に書く。
- `Div` と `Mod` に、`0` で止まる版や例外を投げる版を足すこと。フロントエンドが除数を調べ、止まる言語は `__division_by_zero` を、例外の言語は `Throw` を使う。
- 失敗したソースの位置を文面に入れること。
- `STEP_LIMIT`、`DEPTH_LIMIT`、`HEAP_LIMIT`、`HOST_EFFECT` の報告の変更。
- 計量が有効なネイティブのライブラリで、`TrapMode::StructuredError` のとき、超過の後に計算を続けることの変更。
- mimoid の言語のフロントエンドの変更。調査した事項の「言語と違うもの」は、言語ごとの ADR で直す。Haskell の `Int` と固定幅の整数は、[ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md) が決める。
- Haskell の `ArithException` のような、言語の例外の型。例外の値はフロントエンドが作るので、言語ごとの ADR で決める。
- 捕まえない例外の終了コードと文面を、言語の処理系に合わせること。合わせるための部品が今の IR に無いので、別の ADR で足す。それまでは、mimoid が作る入口は終了コード `70` で終わり、OCaml の `2` や Haskell の `1` とは違う。
- 固定幅の整数の範囲を調べる命令を足すこと。フロントエンドが、今ある命令で調べる。

## 型とデータ構造

```rust
// crates/mimoid-ir/src/builtins.rs の BACKEND_BUILTINS に加える
("__numeric_overflow", 0),
("__division_by_zero", 0),
("__integer_out_of_range", 0),
("__fixed_width_overflow", 0),

// crates/mimoid-ir/src/mssa/llir.rs
pub enum RuntimeFailure {
    MatchFail,         // 7
    AssumeFail,        // 8
    NumericOverflow,   // 6
    DivisionByZero,    // 10
    IntegerOutOfRange, // 11
    FixedWidthOverflow, // 12
}

// crates/mimoid-ir/src/mssa/cfg.rs
/// 分岐の外やループの前で、先に実行してよいか。
fn is_speculatable_inst(inst: &SsaInst, raw: &[bool]) -> bool;
/// 先に実行した同じ計算の結果を、使い直してよいか。
fn is_reusable_inst(inst: &SsaInst) -> bool;
/// 仮想レジスタごとに、生の整数だと分かるか。
fn compute_raw_ints(func: &SsaFunc, env: &SsaFuncEnv) -> Vec<bool>;
```

`RuntimeFailure` の `error_code`、`message`、`ALL` に、四つの種類を足す。
`ALL` の要素は 6 個になる。
ネイティブの `native_runtime_fail_code` と、wasm の `wasm_runtime_fail_code`、`WasmRuntimeFailExe::iov` も、6 個の種類を扱う。

ネイティブには、`u64` の定数 `NATIVE_ERR_DIVISION_BY_ZERO`（`10`）、`NATIVE_ERR_INTEGER_OUT_OF_RANGE`（`11`）、`NATIVE_ERR_FIXED_WIDTH_OVERFLOW`（`12`）を足す。
wasm には、`i32` の定数 `ERR_DIVISION_BY_ZERO`（`10`）、`ERR_INTEGER_OUT_OF_RANGE`（`11`）、`ERR_FIXED_WIDTH_OVERFLOW`（`12`）を足す。

## 不変条件

- I1: 実行した正確な計算のうち、値を使うものの絶対値が `2^4096` 以上になった macOS と Linux のネイティブと wasm32-wasip1 の実行形式は、終了コード `70` で終わり、標準エラー出力に `mimoid: runtime error 6: numeric overflow\n` をちょうど 1 回書き、`main` の値を書かない。
- I2: 四つの組み込みのどれかに達した macOS と Linux のネイティブと wasm32-wasip1 の実行形式は、表の文面をちょうど 1 回書き、終了コード `70` で終わる。
- I3: 実行しない分岐とループの中と、評価しないサンクの中の、正確な計算と四つの組み込みは、プログラムを止めない。
- I4: 上限を超えず、四つの組み込みに達しないプログラムの出力と終了コードは、次の二つを除いて、この ADR の前と同じである。実行しない式の超過で止まっていたものと、`0` か `-1` での除算か範囲の外の `FloatToInt` を実行していた wasm と x86_64 のものである。
- I5: 失敗の前に書いた標準出力は失われない。
- I6: 計量が有効なネイティブのライブラリを `TrapMode::StructuredError` で作ると、計算の超過と四つの組み込みに達した呼び出しは戻り、その後の `__mimoid_last_error()` は、失敗の値を返す。計量が無効なら、どちらも呼び出しから戻らずに止まる。
- I7: エラーの値と意味の対応は、ネイティブと wasm で同じであり、二つの失敗が同じ値を使わない。
- I8: 生の `Div`、`Mod`、`UDiv`、`UMod`、`Shl`、`AShr`、`LShr`、`FloatToInt` は、全ての入力で止まらず、どのターゲットでも、定数の計算でも、同じ値を返す。
- I9: 正格に実行する計算の中で `Throw` に達すると、最適化の有無によらず、その計算の値を使わなくても例外を投げる。評価しないサンクの中の `Throw` は投げない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `(2^4096 - 1) + 0`（ちょうど収まる） | 正しい値、終了コード `0` | I4 |
| `(2^4096 - 1) + 1`（一つあふれる） | `runtime error 6`、終了コード `70` | I1 |
| `-(2^4096 - 1) - 1` | 同じ | I1 |
| `2^2047 * 2^2047` | 正しい値 | I4 |
| `2^2048 * 2^2048` | `runtime error 6`、終了コード `70` | I1 |
| `__numeric_overflow` に達する `main` | `runtime error 6`、終了コード `70` | I2 |
| `__division_by_zero` に達する `main` | `runtime error 10`、終了コード `70` | I2 |
| `__integer_out_of_range` に達する `main` | `runtime error 11`、終了コード `70` | I2 |
| `__fixed_width_overflow` に達する `main` | `runtime error 12`、終了コード `70` | I2 |
| `f 0 (2^4000)`（超過する式は取らない分岐にある） | `2^4000` | I3 |
| `f 1 (2^4000)` | `runtime error 6`、終了コード `70` | I1 |
| 反復が 0 回のループの中の `k * k` | `acc` の始めの値 | I3 |
| 評価しないサンクの中の `k * k`（`k` は `2^4000`） | サンクを使わない分岐の値 | I3 |
| フィールドから読んだ `2^4000` の、取らない分岐での 2 乗 | 選んだ分岐の値 | I3 |
| 取らない分岐の `__division_by_zero` と `__fixed_width_overflow` | 選んだ分岐の値 | I3 |
| 標準出力へ `a` を書いた後の超過（wasm32-wasip1） | 標準出力 `a`、終了コード `70` | I1, I5 |
| ネイティブのライブラリ、`StructuredError`、計量が有効、`2^4095 + 2^4095` | 呼び出しが戻り、`__mimoid_last_error()` が `6` | I6 |
| 同じ設定で `__fixed_width_overflow` | 呼び出しが `0` を返し、`__mimoid_last_error()` が `12` | I6 |
| ネイティブのライブラリ、`StructuredError`、計量が無効、`2^4095 + 2^4095` | 呼び出しから戻らず、停止命令で止まる | I6 |
| `Div` と `Mod` に `(7, 0)` | `0` と `7` | I8 |
| `Div` と `Mod` に `(最小値, -1)` | 最小値と `0` | I8 |
| `Div` と `Mod` に `(-7, 2)` | `-3` と `-1` | I8 |
| `UDiv` と `UMod` に `(7, 0)` | `0` と `0` | I8 |
| `Shl` に `(1, 64)` と `(1, -1)`、`AShr` に `(-8, 65)` | `1`、最小値、`-4` | I8 |
| `FloatToInt` に `1e30`、`-1e30`、NaN | 最大値、最小値、`0` | I8 |
| 除数が `0` なら `Throw` する除算を、`TryCatch` の中で正格に計算し、値を捨てる | 例外を捕まえた側の値 | I9 |
| 同じ除算をサンクに入れ、評価しない | 例外は起きず、`TryCatch` の本体の値 | I9 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、aarch64-apple-darwin、x86_64-unknown-linux-gnu、wasm32-wasip1 で期待のとおりになる。
- A2: 既存の試験が通る。
- A3: 正確な整数を使う既存のベンチマークと、変数で割る計算を繰り返すベンチマークの実行時間を、変更の前と後で `docs/benchmarks/` に記録する。
- A4: [仕様](../specifications.md)に、「IR の部品とフロントエンドの分担」と「除算と、小数から整数への変換の意味」の表、エラーの値の一覧、四つの組み込み、ライブラリでの知らせ方、正確な計算を動かさない決まり、上限のために言語と違う結果になることがある。

## テスト設計

- `crates/mimoid-native/tests/adr0170.rs` と `crates/mimoid-wasm/tests/adr0170.rs`
  - `adr0170_i1_overflow_reports_and_exits_70`
  - `adr0170_i2_numeric_failure_builtins_report`
  - `adr0170_i3_untaken_code_does_not_stop`
  - `adr0170_i4_values_at_the_limit_are_exact`
  - `adr0170_i5_stdout_before_failure_is_kept`（wasm だけ）
  - `adr0170_i6_library_overflow_sets_last_error`（ネイティブだけ）
  - `adr0170_i8_raw_ops_have_one_meaning`: 引数を定数で渡す形と、実行時に渡す形の両方を調べる。
  - `adr0170_i9_unused_throw_is_kept`
- `crates/mimoid-ir/tests/adr0170.rs`
  - `adr0170_i3_exact_ops_are_not_hoisted`: 分岐の変換とループの前への移動の後の mSSA を調べる。`Scalar` の仮引数だけの計算が動くことも確かめる。
  - `adr0170_i3_exact_thunks_are_not_strictified`: 評価しないサンクの正確な計算が、サンクのまま残ることを確かめる。
  - `adr0170_i7_failure_codes_are_distinct`

## トレードオフ

`Div` と `Mod` の `0` での除算を未定義とし、フロントエンドに検査を義務づける案もあった。
x86_64 と wasm で検査の命令が増えない利点がある。
しかし、検査を忘れたフロントエンドは、ターゲットごとに違う結果になる。
今の Haskell、OCaml、F#、Scala 3 の除算と、Idris 2 の `mod` がこの状態なので、採らない。
フロントエンドも除数を調べる言語では、x86_64 と wasm で検査が二重になる。
どれだけ遅くなるかは計っていないので、A3 で記録する。

`Div` と `Mod` を、どのターゲットでも `0` で止める案もあった。
値を返す Koka には検査が要り、例外の言語にも役立たない。
止まる言語は `__division_by_zero` を使えるので、採らない。

言語ごとの除算の命令や、モジュールごとの設定を IR に足す案もあった。
調べた言語の除算の挙動は、今の部品の組み合わせで作れるので、バックエンドの場合分けを増やす理由が無い。

使わない値の計算の中でも四つの組み込みを残す案もあった。
Haskell と emet では消えてよく、残すと、使わない計算を消す最適化が効かない。
失敗を残す言語は例外を使うので、採らない。

`6` を使わず、全ての失敗に新しい値を割り当てる案もあった。
`6` は、ライブラリの利用者が既に読める値で、意味も同じなので、そのまま使う。

四つの失敗を一つの組み込みにまとめ、値を引数で渡す案もあった。
[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) は名前と引数の数で組み込みを確かめるので、名前を分けると、誤った値を渡す誤りをビルドで見つけられる。

64 ビットに入らない値の受け渡しを `6` で知らせる案は、値を一つ減らせる。
しかし、`2^4096` を超えた計算と、`2^63` を超えた値の受け渡しは、直し方が違う。
利用者が区別できるように、値と文面を分ける。

固定幅のあふれを `6` で知らせる案もあった。
`6` は `2^4096` の上限の超過を指し、直すには計算の大きさを減らす。
`Int8` の `127 + 1` を直すには、広い型を使うか、折り返す関数を選ぶ。
直し方が違うので、上と同じ理由で値と文面を分ける。

計量が無効なライブラリで、計算の超過を今と同じ `0` で続ける案もあった。
同じ `6` の失敗が、計算から起きるか組み込みから起きるかで、続いたり止まったりする。
呼び出し元が結果を誤って使わないように、止めるほうにそろえる。
計量を使わずに `StructuredError` を選び、超過の後も動き続けることに頼る利用者には、互換の無い変更になる。

正確な計算を動かさないと、ループの中の変わらない計算を毎回行う。
型の決まっていない生の整数の計算も、同じく動かなくなり、サンクのまま残るものが増える。
どれだけ遅くなるかは計っていない。
値の範囲から超過しないと分かる計算だけを動かす最適化は、必要になれば別の ADR で決める。

`2^4096` の上限を、この ADR で上げるか無くす案もあった。
上限の無い整数を持つ言語の挙動に合わせるには、これが要る。
上限は、結果をまとめる関数の語数の検査（aarch64、x86_64、wasm の 3 か所）と、リテラルの検査（`crates/mimoid-ir/src/frontend_ir.rs:42`、`crates/mimoid-ir/src/mssa/lower.rs:3286`）にある。
計算に使う領域も、上限に合わせた固定の大きさである。
ネイティブは約 2 KB のスタックの枠（`aarch64.rs:4379`、`x86_64.rs:4664`）、wasm は 2560 バイトの決まった番地（`wasm_embed.rs:8-12`）を使う。
固定の上限を上げるだけなら、これらの定数と枠の大きさを直す。
上限を無くすなら、作業の領域を計算のたびに確保し、合わせて約 2000 行ある三つのターゲットの正確な整数の処理の多くを書き直すことになると見積もる（推測）。
この ADR の部品と報告のしかたは、上限を上げた後も変わらないので、分けて決める。

超過を例外として投げ、捕まえられるようにする案もあった。
[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) の失敗と扱いが分かれ、正確な計算を呼ぶ全ての場所に例外の検査が要るので、採らない。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0067](0067-uniform-value-comparisons-and-exactint-ops.md)
- [ADR 0161](0161-report-cyclic-thunk-with-frontend-origin.md)
- [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)
- [ADR 0167](0167-report-uncaught-exceptions.md)
- [ADR 0172](0172-fix-koka-exact-integer-edges.md)
- [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)
- `tett23/emet ADR 0144`
