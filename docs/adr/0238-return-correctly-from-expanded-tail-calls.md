# ADR 0238: 呼び出しとトランポリンの出口で、`Float64` と例外を正しく返す

Status: accepted-pending {"depends":["docs/adr/0218-check-the-tag-of-unwound-results.md","docs/adr/0235-return-uniform-values-from-cps-functions.md"]}

## 文脈

`Float64` を返す関数やトランポリンが、例外を投げた関数や、統一した表現を返す関数の結果を受け取ると、誤った値を返すか、落ちることがある。
統一した表現とは、どの型の値も 1 語で表す形で、`Float64` は箱のポインターになる。

見つけた誤りは、次の四つである。

1. `Float64` を返す関数が末尾で呼んだ先で例外を投げると、ネイティブでは `SIGSEGV` で落ちる。
2. `Float64` を返す関数がクロージャを末尾で呼ぶと、例外が無くても、値の代わりに箱のポインターを数として返す。
3. トランポリンの中で例外を投げると、一回ごとにヒープの値が残る。
4. トランポリンから `Float64` や大きな整数を返すと、一回ごとに箱が残る。

1 と 2 は、今あるどの言語のフロントエンドからも起きないと見られる。
mcore-ir を直接作る利用者には起き、Emet に `Double` を足す `tett23/emet ADR 0146`（採択済み）を実装すると、Emet からも起きうる。
3 は、返り値の型によらず起きるので、どの言語でも起きうる。

四つは、呼び出しから戻った所で、返り値の後始末が正しくないという、同じ種類の誤りである。
この ADR は、四つをまとめて直す。

調査では、ヒープのポインターを返すと宣言した関数が例外を投げると、aarch64 で落ちる誤りも見つけた。
この誤りは今の Emet で起きるので、[ADR 0218](0218-check-the-tag-of-unwound-results.md) に分けて先に直す。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は main の `db5027a` で、行番号もこの版のものである。
「試作」は、`db5027a` に、この ADR の「決定」と、[ADR 0218](0218-check-the-tag-of-unwound-results.md) の初めの試作を加えたものである。
0218 の初めの試作は、例外の枝の `Drop` だけを対象にし、結果を使わない呼び出しの `Drop` を含まない。
次の節の表は、初めに `e123a64` で調べた結果である。`db5027a` では、「テスト設計」の試験で同じ誤りを確かめた。
ネイティブは `aarch64-apple-darwin`、Wasm は `wasm32-unknown-unknown` を Node.js で動かした。
x86_64 の実行は確かめていない。

### 起きること

mcore-ir を直接書いて、リリースビルドの mimoid で確かめた。
どの行も、最適化の有無で結果は同じだった。

| 形 | main のネイティブ | main の Wasm | 試作（両方） |
| --- | --- | --- | --- |
| `half : Float64` が `boom : Unknown` を末尾で呼び、`boom` が 7 を投げる。外側で受けて 35 を足す | `SIGSEGV` | `42` | `42` |
| `half : Float64` が、1.5 を返すクロージャを末尾で呼ぶ。例外は無い | 1.5 と等しくない値 | 1.5 と等しくない値 | `1.5` |
| `half` が `boom` を末尾でない所で呼ぶ | `42` | `42` | `42` |

一つ目の最小の形は、次のとおりである。
`opaque` は、最適化で消えないように置いた恒等関数である。

```text
boom (d : Scalar) : Unknown = if opaque d == 3 then throw 7 else opaque 1.5
half (d : Scalar) : Float64 = boom d            -- 末尾の呼び出し
caught (d : Scalar) : Scalar =
  try (if half d == 1.5 then 1 else 0) catch e -> e + 35
```

例外を投げた後と、値を返した後に残るヒープは、次のとおりである。
ネイティブと Wasm で同じ値だった。
「一回」は、CPS に変わる再帰を一回動かすことである。

| 形 | main | 試作 |
| --- | --- | --- |
| `Scalar` か `Unknown` を返す再帰の底で投げる | 一回ごとに 24 バイト | 0 |
| `Float64` を返す再帰の底で投げる | 一回ごとに 48 バイト | 0 |
| `Float64` を返す再帰が、値を返す | 一回ごとに 24 バイト | 0 |
| `Scalar` を返す再帰が、`2^62` を返す | 一回ごとに 24 バイト | 0 |

100 段の再帰を 1000 回動かし、毎回例外を投げると、main では 24000 バイトが残った。
[ADR 0235](0235-return-uniform-values-from-cps-functions.md) の調査で残った 48 バイトと 96 バイトは、この 24 バイトと 48 バイトが 2 回分である。

### 言語のフロントエンドから起きるか

誤りの 1 と 2 が起きるのは、返り値の型を `Float64` と宣言した関数だけである。
宣言が `Unknown` の関数は、すべての返り値が `Float64` のときに限り、`Float64` を返すと推論される（`crates/mimoid-ir/src/mssa/types.rs:936`）。
統一した表現を返す関数を末尾で呼ぶ関数は、`Unknown` のまま残る。

ソースを読むと、`Float64` を返す関数を宣言するフロントエンドは Koka だけである。
それも、まだ実装していない `extern` の代わりに置く、例外を投げるだけの関数である（`languages/koka/src/lower.rs:1239`）。
Emet は、`Int`、`Bool`、`Char` などを `Scalar` と書くが、`Float64` を返す関数は作らない（emet の `src/compiler/mcore_ir.rs` の `val_type_from_type_expr_with_opaque`）。

Haskell の `Double`、Koka の `float64`、OCaml の `float` で、末尾の呼び出し、クロージャの末尾の呼び出し、1000 段の再帰を書き、それぞれで例外を投げた。
三つの言語とも、最適化の有無によらず、正しい結果になった。
mSSA に、`Float64` を返す関数は一つも無かった。
ほかのフロントエンドは、動かして確かめていない。

### 原因

**誤り 1。**
`insert_uniform_boxing` は、返り値の表現が違う末尾の呼び出しを、`Call`、`UnboxF64`、`Return` に開く（`crates/mimoid-ir/src/mssa/boxing.rs:1107`）。
この形には、例外の検査 `ExcCheck` が無い。
例外を投げた関数は、値の代わりに 0 を返す。
統一した表現では、0 はタグの付いた `1` になる。
`UnboxF64` は、0 でない値をポインターとして読むので、番地 17 を読んで落ちる（`crates/mimoid-native/src/aarch64.rs` の `UnboxF64`）。
検査を足すと落ちなくなったので、これが原因である。
Wasm の `UnboxF64` は、値を調べずに番地 17 を読む（`crates/mimoid-wasm/src/wasm/codegen.rs:2251`）。
番地が線形メモリーの中にあるので落ちず、読んだ値は、外側の例外の検査が捨てる。
`UnboxInt` はタグを調べるので、`Scalar` では起きない。
末尾でない呼び出しは、`ExcCheck` の後で変換するので、起きない。

**誤り 2。**
参照カウントを入れる処理は、呼び出しの後に引数を解放するとき、クロージャの末尾の呼び出しを `ApplyClosure` と `Return` に開く（`crates/mimoid-ir/src/mssa/rc.rs` の `expand_non_transferring_tail_calls`）。
クロージャは箱を返すが、`Scalar` のときだけ `UnboxInt` を入れ、`Float64` のときは入れない。
結果の変数は `Float64` とされるので、箱のポインターのビットを数として返し、箱も残る。

**誤り 3。**
トランポリンの中の関数は、結果を「終わり」のセルに入れて返す。
例外のときも、代わりの 0 をセルに入れて返す。
トランポリンの例外の出口は、このセルを解放しない（`crates/mimoid-ir/src/mssa/trampoline.rs` の `bb5`）。
`Float64` では、代わりの 0 も箱に入るので、残る量が 2 倍になる。

**誤り 4。**
トランポリンのふつうの出口は、セルから箱を取り出し、生の値に変える（同じファイルの `bb3`）。
その箱を解放しない。
小さな整数は箱を使わないので、残らない。

デバッグビルドでは、`Float64` の再帰と例外を組み合わせると、コンパイルが `invalid BoxF64 types` の検査で止まる。
例外の代わりの 0 を、整数の定数として作るためである（`crates/mimoid-ir/src/mssa/lower.rs` の `Throw` と `emit_exc_unwind_check`）。
ビットは同じなので、リリースビルドの値は変わらない。

### 試作の費用

実行した命令の数は、`aarch64-apple-darwin` の実行ファイルを 5 回測った最小の値である。
単位は百万である。
「この ADR」の列は、[ADR 0218](0218-check-the-tag-of-unwound-results.md) も入れた形である。

| プログラム | main | この ADR だけ | 0235 だけ | 0235 とこの ADR | 0235 に足したときの比 |
| --- | --- | --- | --- | --- | --- |
| `fib 35`（`Scalar`） | 821.5 | 820.0 | 790.4 | 790.6 | 1.00 |
| 底が 1.0 の `fib 32`（`Float64`） | 218.3 | 218.3 | 212.2 | 211.1 | 1.00 |
| 二回呼ぶ再帰の 100 万段 | 903.2 | 922.7 | 676.6 | 681.2 | 1.01 |
| 100 段の再帰から 30 万回例外を投げる | 1281.3 | 1296.2 | 1286.1 | 1291.5 | 1.00 |
| `2^62` を返す 100 段の再帰、30 万回 | 7202.4 | 7180.6 | 7164.6 | 7176.0 | 1.00 |
| `Float64` の関数が `Unknown` の関数を末尾で呼ぶ、1000 万回。例外を使うプログラムの中 | 1340.0 | 1400.6 | 1333.5 | 1398.7 | 1.05 |

最後の行は、呼び出しごとに例外の検査が一つ増えた分である。
この 1.05 倍は、正しく動かすために要る費用なので、受けいれ条件 A3 の対象にしない。

出力の大きさは、二つの入力で比べた。
`workloads_50x` は、`tests/symbol_interning_speed_adr0031.rs` の入力である。
「例外を使う入力」は、[ADR 0218](0218-check-the-tag-of-unwound-results.md) の文脈に書いた、Emet と Haskell のプログラムである。

| 入力と出力（バイト） | main | この ADR だけ | 0235 だけ | 0235 とこの ADR |
| --- | --- | --- | --- | --- |
| `workloads_50x`、Wasm | 450882 | 452832 | 442932 | 442932 |
| `workloads_50x`、aarch64 | 895585 | 906985 | 890916 | 890916 |
| `workloads_50x`、x86_64 | 960440 | 963592 | 948824 | 948824 |
| 例外を使う入力、Wasm | 39601 | 39676 | 39601 | 39676 |
| 例外を使う入力、aarch64 | 75070 | 69542 | 75070 | 69542 |
| 例外を使う入力、x86_64 | 75872 | 75984 | 75872 | 75984 |

出力は、次の二つの所で変わる。

- 生の値を返すトランポリンのふつうの出口に、箱の解放が入る。`workloads_50x` では、[ADR 0235](0235-return-uniform-values-from-cps-functions.md) を入れると、CPS に変えた関数がこの出口を使わなくなり、増えなくなる。クロージャを末尾で呼ぶためにトランポリンに載る関数では、[ADR 0235](0235-return-uniform-values-from-cps-functions.md) の後も増える。
- 例外の命令を持つプログラムでは、すべてのトランポリンの例外の出口に、セルと値の解放が入る。返り値の型によらない。

例外を使う入力の aarch64 が減るのは、[ADR 0218](0218-check-the-tag-of-unwound-results.md) による。
0218 の初めの試作だけを入れた形は 69134 バイトで、この ADR はそこから 408 バイト（0.6%）増やす。

本体の既存の試験は、[ADR 0235](0235-return-uniform-values-from-cps-functions.md) とこの ADR を両方入れた試作では、出力の期待値を更新すると、デバッグビルドで 513 個すべて通った（`cargo test --workspace`）。
この ADR だけを入れると、[ADR 0032](0032-cps-trampoline-frame-consolidation.md) の試験が一つ失敗する。
トランポリンの関数の大きさが 8464 バイトになり、上限の 8260 バイトを超えるためである（`tests/cps_trampoline_consolidation_adr0032.rs:587`）。

## 決定

末尾の呼び出しを開く所、トランポリンの出口、例外のときに代わりの値を返す所を、次の四つの規則にそろえる。

1. `Float64` を返す関数で、統一した表現を返す呼び出しを開くときは、呼び出しの直後に結果を変換する。例外の命令を持つプログラムでは、変換の前に `ExcCheck` を入れ、例外のときは `0.0` を返す。直接の呼び出しと、クロージャの呼び出しの両方に当てはめる。
2. トランポリンの例外の出口は、「終わり」のセルと、その中の値を解放する。
   セルを解放しても中の値は解放されないので、値をセルから取り出し、別に解放する。
   値はタグの付いた 0 のことがあるので、型を `Unknown` とし、タグを調べてから解放する。
   セルは、例外のときもいつも作られるので、`HeapPtr` のまま解放してよい。
3. トランポリンのふつうの出口は、箱を生の値に変えた後、箱を解放する。
4. 例外のときに返す代わりの 0 は、`Float64` と宣言した関数では `0.0`、ほかの型の関数では今と同じ整数の 0 とする。統一した表現では、整数の 0 はタグの付いた 0 になる。

`Scalar` を返す関数には、`ExcCheck` を足さない。
`UnboxInt` が、タグの付いた 0 を正しく読むためである。

### ほかの ADR との順序

| ADR | 順序 |
| --- | --- |
| [ADR 0235](0235-return-uniform-values-from-cps-functions.md)（実装済み） | 先に実装する。この ADR だけを先に入れると、[ADR 0032](0032-cps-trampoline-frame-consolidation.md) の試験の大きさの上限を超える。両方を入れた試作では、二つの ADR の試験がすべて通った |
| [ADR 0218](0218-check-the-tag-of-unwound-results.md)（実装済み） | 先に実装する。この ADR の境界の入力には、例外を投げた呼び出しの結果の解放が正しくないと落ちるものがある。この ADR の規則 1 で足す `ExcCheck` の前後にも、0218 の決定がそのまま当てはまる |
| ADR 0237（起案中） | 0237 より先に実装する。0237 は、トランポリンに載る関数を増やすので、この ADR が無いと、輪の底で投げた例外がセルを残す所が増える |
| [ADR 0224](0224-skip-reference-counts-of-known-immediates.md)（採択済み） | どの順でもよい。0224 は、`ExactFromSmall` の結果などの即値と分かる値の `Dup` と `Drop` を消す。この ADR が足す `Drop` の値は、その条件に当てはまらない。重なるのは出力の期待値だけで、後に実装する側が更新する |
| [ADR 0190](0190-check-the-type-of-haskell-exceptions.md)（採択済み） | どの順でもよい。0190 は Haskell の例外の値と型を変え、中間表現とランタイムは変えないので、この ADR の誤りを扱わない。例外を多く使うプログラムでは、誤り 3 を先に直すのが望ましい |
| [ADR 0173](0173-make-haskell-fixed-width-integers-distinct-types.md)（採択済み） | どの順でもよい。Haskell の整数の型を変えるもので、`Float64` を返す関数を作らない |

## 実装すること

1. `crates/mimoid-ir/src/mssa/boxing.rs` に、`Float64` への変換と例外の検査を入れる関数 `return_unboxed_float` を足し、末尾の呼び出しを開く所で使う。
2. `crates/mimoid-ir/src/mssa/rc.rs` の `expand_non_transferring_tail_calls` で、`Float64` のクロージャの呼び出しに同じ関数を使う。
3. `crates/mimoid-ir/src/mssa/trampoline.rs` の二つの出口に、解放を足す。例外の命令の有無は、今ある `program_has_exceptions` で調べる。
4. `crates/mimoid-ir/src/mssa/lower.rs` で、代わりの 0 を返す所を一つの関数にまとめ、宣言した型が `Float64` なら `ConstFloat` を使う。
5. 「テスト設計」の試験を、`tests/exceptions_leave_calls_adr0238.rs` に足す。試験は、今ある `tests/rc_support/` を使う。
6. `tests/symbol_interning_speed_adr0031.rs` の、変わった出力の期待値を更新する。
7. `docs/specifications.md` の、例外の検査とトランポリンの説明に、「決定」の 1 から 4 を書く。

## 実装しないこと

- 例外を投げた呼び出しの結果を、例外の枝か、呼び出しと `ExcCheck` の間で解放する所。[ADR 0218](0218-check-the-tag-of-unwound-results.md) で直す。
- 例外の命令を持たないモジュールから、例外を投げる別のモジュールの関数を呼ぶ形。このモジュールには、末尾でない呼び出しにも例外の検査が無い。
- [ADR 0190](0190-check-the-type-of-haskell-exceptions.md) が扱う、例外の値の型と文面。
- `Float64` の末尾の呼び出しの輪で、スタックを使わないようにすること。今も、表現の違う末尾の呼び出しは普通の呼び出しに開かれる。

## CLI の呼び出しとヘルプ

CLI の呼び出しとヘルプは変えない。

## 型とデータ構造

型は変えない。

## 不変条件

- I1: `Float64` を返す関数が末尾で呼んだ先で投げた例外は、最適化の有無と対象によらず、外側の `TryCatch` に届く。
- I2: トランポリンを通る呼び出しは、値を返しても例外を投げても、ヒープの値を残さない。
- I3: `Float64` を返す関数がクロージャを末尾で呼んだ結果は、同じクロージャを末尾でない所で呼んだ結果と等しい。

境界の入力は、次のとおりである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 直接の末尾の呼び出し。投げない、投げる、投げない、投げるの順 | `1`、`42`、`1`、`42` | I1、I2 |
| `Float64` の関数が二つ続く末尾の呼び出し。同じ順 | 同上 | I1、I2 |
| クロージャの末尾の呼び出し。同じ順 | 同上 | I1、I2、I3 |
| クロージャの末尾の呼び出し。例外の命令が無いプログラム | 1.5 | I2、I3 |
| 末尾でない呼び出し。同じ順 | `1`、`42`、`1`、`42` | I1 |
| 1000 段の再帰の底で投げる。`Scalar`、`Unknown`、`Float64` | `42`、ヒープの残りは 0 | I2 |
| 1000 段の再帰が 1.5 を返す | 1.5、ヒープの残りは 0 | I2 |
| 1000 段の再帰と、クロージャの末尾の呼び出しが、`2^62` を返す。投げる場合と投げない場合 | `2^62` か `42`、ヒープの残りは 0 | I2 |
| 1000 段の再帰の、500 段目の継続で投げる。`Scalar`、`Unknown`、`Float64` | `42`、ヒープの残りは 0 | I2 |
| `Float64` の関数が投げ、`Unknown` の関数かクロージャを通って戻る | 同上 | I1、I2 |
| `HeapPtr` を返す 1000 段の再帰が、セルを持ったまま投げる | 同上 | I2 |
| 箱に入る値を捕まえたクロージャを、末尾で 3 回、末尾でない所で 1 回呼ぶ。`Scalar` は `2^62`、`Float64` は 1.5 | 4 回とも捕まえた値、ヒープの残りは 0 | I2、I3 |
| 再帰の各段に `TryCatch` があり、底で投げる。`Scalar` と `Float64` | 最後に受けた段の値 `8`、ヒープの残りは 0 | I1、I2 |

## 受けいれ条件

- A1: 「テスト設計」の試験が、Wasm と、試験を動かす計算機のネイティブで、最適化の有無によらず通る。CI は `ubuntu-latest` と `macos-15` で本体の試験を動かすので（`.github/workflows/ci.yml:110`、`:166`）、x86_64 と aarch64 の両方を確かめる。
- A2: 本体の既存の試験が、出力の期待値の更新のほかは変えずに通る。
- A3: `aarch64-apple-darwin` で、`fib 35` と、底が 1.0 の `Float64` の `fib 32` が実行する命令の数が、[ADR 0235](0235-return-uniform-values-from-cps-functions.md) と [ADR 0218](0218-check-the-tag-of-unwound-results.md) を実装した後の版の 1.02 倍以下である。実装のときに手で測る。

## テスト設計

試験は mcore-ir を直接書き、境界の入力の表の行を一つずつ確かめる。
それぞれの呼び出しを 11 回繰り返し、値と、ヒープの残りが 0 であることを見る。
試験は、次の 14 個である。

- `adr0238_i1_float_function_tail_calls_a_uniform_functio`
- `adr0238_i1_exception_passes_two_float_function`
- `adr0238_i1_float_function_tail_calls_a_closur`
- `adr0238_i1_ordinary_call_is_still_checke`
- `adr0238_i2_exception_leaves_no_cells_behin`
- `adr0238_i2_exception_leaves_no_boxed_float_behin`
- `adr0238_i3_closure_result_is_unboxed_without_exception`
- `adr0238_i2_trampoline_result_leaves_no_box_behin`
- `adr0238_i2_recursion_that_builds_cells_throw`
- `adr0238_i1_boxed_zero_of_a_float_function_is_release`
- `adr0238_i2_large_integer_leaves_no_box_behin`
- `adr0238_i2_exception_in_a_continuatio`
- `adr0238_i3_closure_returns_a_captured_bo`
- `adr0238_i1_recursion_with_a_handler_at_each_leve`

main の `16a2f07` のリリースビルドでは、12 個が失敗した。
[ADR 0218](0218-check-the-tag-of-unwound-results.md)、[ADR 0235](0235-return-uniform-values-from-cps-functions.md)、この ADR を入れた試作では、aarch64 と Wasm のデバッグビルドで 14 個とも通った。
[ADR 0218](0218-check-the-tag-of-unwound-results.md) の実装（結果を使わない呼び出しの `Drop` を含む）を載せた main の `e31e9b2` に、0235 とこの ADR の試作を足しても、aarch64 と Wasm のデバッグビルドで 14 個とも通り、0218 と 0235 の試験も通った。
x86_64 では、まだ動かしていない。

`Float64` の再帰の試験は、デバッグビルドで動かすと、「決定」の 4 も確かめる。

## トレードオフ

`Float64` を返す関数の、表現の違う末尾の呼び出しは、例外を使うプログラムで検査が一つ増える。
測った形では、命令の数が 5% 増えた。

ほかに三つの案を考えた。

- **例外のときの代わりの値を、いつも 0 のビットにする。** ネイティブの `UnboxF64` は 0 を正しく読むので、検査が要らない。しかし、Wasm の `UnboxF64` は 0 でも番地 16 を読むので、検査を足す必要がある。また、代わりの 0 は整数の定数として作られ、返り値の型の推論にも使われる。区別する印を中間表現に足す必要があり、誤り 2 から 4 には効かない。
- **例外を投げうる末尾の呼び出しを、mSSA を作るときに普通の呼び出しにする。** 検査は今の仕組みで入る。しかし、このときは呼ぶ先の返り値の型がまだ推論されていないので、表現がそろう末尾の呼び出しまで普通の呼び出しになり、スタックを使う。
- **`UnboxF64` が、タグの付いた値を 0 として読む。** 落ちなくなるが、すべての `UnboxF64` に検査が増える。

## 参考文献

- [ADR 0032](0032-cps-trampoline-frame-consolidation.md): トランポリンの関数の大きさの上限
- [ADR 0101](0101-bound-native-stack-usage-for-generated-parsers.md): 生の値を返す関数の、クロージャの末尾の呼び出し
- [ADR 0147](0147-interprocedural-may-throw-exception-analysis.md): 例外の検査を入れる所の解析
- [ADR 0235](0235-return-uniform-values-from-cps-functions.md): この誤りを見つけた調査
- [ADR 0218](0218-check-the-tag-of-unwound-results.md): 例外を投げた呼び出しの結果を、タグを調べて解放する決定
