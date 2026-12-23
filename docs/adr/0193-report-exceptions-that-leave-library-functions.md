# ADR 0193: ライブラリの関数から抜けた例外をホストに知らせ、次の呼び出しへ持ち越さない

Status: proposed

## 文脈

mimoid のライブラリ（`EmitKind::StaticLib` と `SharedLib`）の公開関数が例外で抜けると、ホストはそれを知る手段を持たず、さらにその後のすべての呼び出しが 0 を返す。
Haskell の `error` がこれに当たる。
照合の失敗も、[ADR 0182](0182-run-haskell-on-large-stacks.md) の試作（「調査した事項」の 9）では `error` と同じ形で戻ったので、同じ経路を通ると見込む（推測）。
ホストは `__mimoid_last_error` で失敗を読む決まりだが（[ADR 0018](0018-host-effects-metering-and-embed-abi.md)）、例外のときは 0 のままである。
`__mimoid_reset_heap` を呼んでも直らないので、ホストはプロセスを作り直すほかない。

原因は、例外の印 `DATA_OFF_EXC_ACTIVE` を消すのが `catch` だけであることにある。
例外を投げると印が 1 になり、関数を抜けても、次の呼び出しが始まっても残る。
次の呼び出しは、例外を確かめる場所のたびに印を見て、すぐ 0 を返して抜ける。
[ADR 0167](0167-report-uncaught-exceptions.md) は実行形式の入口で例外を知らせると決めたが、ライブラリは「今と同じ」として扱わなかった。
[ADR 0182](0182-run-haskell-on-large-stacks.md) も、例外の後に次の呼び出しが 0 を返す性質を「実装しないこと」で変えないとした。
この ADR は、その性質のうち例外によるものを変える。

この ADR は、ライブラリの公開関数の出口で例外を拾い、ホストへ `9 = UncaughtException` として知らせ、印を消すと決める。

## 調査した事項

1. 例外を投げると `DATA_OFF_EXC_VAL` に値を置き、`DATA_OFF_EXC_ACTIVE` に 1 を書く。aarch64 では `crates/mimoid-native/src/aarch64.rs:7062-7068`（`asm.str_base(T2, T1, DATA_OFF_EXC_ACTIVE);`）、x86_64 では `crates/mimoid-native/src/x86_64.rs:7488-7494`、Wasm では `crates/mimoid-wasm/src/wasm/codegen.rs:1759-1774` である（以下の行番号は origin/main の 4cd4380）。
2. 印を 0 に戻すのは `SsaInst::ExcTake`（`catch` の入口）だけである（`aarch64.rs:7076-7085`、`x86_64.rs:7502-7511`）。ネイティブで印に書く命令は、この二つの命令の 4 か所（`aarch64.rs:7067`、`7081`、`x86_64.rs:7493`、`7507`）だけである。`__mimoid_reset_heap` は `DATA_OFF_ERR` を 0 にするが印には触れない（`aarch64.rs:2907` と `2948`、`asm.str_base(T1, T0, DATA_OFF_ERR);`。x86_64 は `x86_64.rs:3061`、`3127`、`3141`）。`__mimoid_set_limits` も、エラーに関わる欄では `DATA_OFF_ERR` と `DATA_OFF_ERR_ORIGIN` だけを 0 にする（`aarch64.rs:2953-2968`、`x86_64.rs:3146-3162`）。Wasm の `$exc_active` を書く（`global.set`）のも、投げる命令と `catch` の命令だけである（`codegen.rs:1772-1773` と `1794-1795`）。ほかに `$exc_active` を使う場所（`codegen.rs:1707`、`1777`、`runtime_emit.rs:496`、`620`、`993`、`1685`、`entry.rs:74`）は、どれも読む（`global.get`）だけである。
3. 例外を確かめる場所で印が立っていて、囲む `catch` が無いと、関数は 0 を返す（`crates/mimoid-ir/src/mssa/lower.rs:3961-3985`、`b.emit(SsaInst::ConstInt { dst: zero, val: 0 });`）。公開関数もこの形で抜けるので、ホストには 0 の値だけが返る。
4. `__mimoid_last_error` は `DATA_OFF_ERR` を返す（`aarch64.rs:2975-2978`）。例外では `DATA_OFF_ERR` に何も書かないので、0 を返す。`9 = UncaughtException` を書くのは実行形式の入口だけである（[ADR 0167](0167-report-uncaught-exceptions.md) の「入口での報告」の表、`ライブラリ … 今と同じ`）。
5. `DATA_OFF_EXC_ACTIVE` は `crates/mimoid-native/src/lib.rs:1015` にあり、マルチスレッドの出力でもプロセスに一つである（`lib.rs:1002-1026` のデータ領域）。
6. 4cd4380 で Haskell のライブラリを作り、C から呼んで確かめた。テストは「テスト設計」の `adr0193_exception_does_not_leak_into_next_call` と同じもので、`languages/haskell/tests/adr0193.rs` に置いた。`SingleThread` と `MultiThread` のどちらでも、結果は次のとおりで、C のホストはどちらも終了コード `0` で終わった。ここで `raw` はタグの付いた値で、`raw=1` は Int の 0 を、`raw=5` は 2 を、`raw=11` は 5 を、`raw=111` は 55 を表す。

   | 呼び出し | `raw` | `__mimoid_last_error` |
   | --- | --- | --- |
   | 例外の前の `sumTo 10` | 111（55） | 0 |
   | `boom (-1)`（`error` を投げる） | 1 | 0 |
   | `addOne 1` | 1 | 0 |
   | `__mimoid_reset_heap` の後の `addOne 1` | 1 | 0 |
   | `sumTo 10` | 1 | 0 |
   | `boom 5` | 1 | 0 |

   実行は `cargo +stable test --manifest-path languages/haskell/Cargo.toml --test adr0193 -- --nocapture` で、テストは失敗した（`exit=101`）。
   2026-12-23 に、aarch64 の macOS 27.0、rustc 1.100.1、Apple clang 21.0.0 で計り直し、表のすべての行が同じ値になった。
   [ADR 0182](0182-run-haskell-on-large-stacks.md) の試作（切り替えの関数を公開関数に置く 4cd4380 への差分）を当て、`MIMOID_PROTO_RUN_STACK` を 1 GiB と 0 にした二つの版でも、表と同じ値になった。
   したがって、例外の後に 0 が続く性質は、大きなスタックへの切り替えの有無によらない。

## 実装すること

### 公開関数の包み

この ADR の「公開関数の包み」は、`StaticLib` と `SharedLib` の公開関数（[ADR 0182](0182-run-haskell-on-large-stacks.md) の「実装すること」の 4 と同じく、`is_pub` か名前が `main` の関数）の大域のシンボルに置き、本体を呼ぶ前と後に処理を足す関数である。
[ADR 0182](0182-run-haskell-on-large-stacks.md) が切り替えの関数を作る出力（Darwin と Linux のネイティブで、`run_stack_bytes` が 0 でないもの）では、切り替えの関数を包みとし、本体から戻って元のスタックに戻った後に出口の処理を置く。
ほかの出力（Wasm、Windows のネイティブ、`run_stack_bytes` が 0 のもの）では、この ADR が同じ形の包みを作る。
本体は内部の名前のシンボルにし、mimoid の中の呼び出しは本体を直接呼ぶ。
例外を使わないプログラム（`program_has_exceptions` が偽、`crates/mimoid-ir/src/mssa/mod.rs:442`）では、この ADR のための包みも処理も出さない。

### 公開関数の出口

公開関数の包みは、いちばん外側の呼び出しから戻る前に印を確かめる。
印が立っていれば、次の順に処理して、0 を返す。

1. `DATA_OFF_EXC_VAL` の値を `__mimoid_drop` で解放し、0 を書く。
2. `DATA_OFF_EXC_ACTIVE` に 0 を書く。
3. `DATA_OFF_ERR` が 0 なら、`9`（`NATIVE_ERR_UNCAUGHT_EXCEPTION`）を書く。0 でなければ、先に起きた失敗を残す。

いちばん外側かどうかは、包みが数える呼び出しの深さで決める。
包みは、本体を呼ぶ前にデータ領域の `DATA_OFF_LIB_CALL_DEPTH`（Wasm では大域変数 `$lib_call_depth`）を 1 増やし、本体から戻ったら 1 減らす。
減らした後が 0 なら、いちばん外側の呼び出しである。
ネイティブのマルチスレッドの出力では、この増減を原子的な加算で行う。
[ADR 0182](0182-run-haskell-on-large-stacks.md) の `nest` は使わない。
`nest` は切り替えの関数がある出力にしか無く、予約に失敗して切り替えずに本体を呼ぶ経路では増えないからである（[ADR 0182](0182-run-haskell-on-large-stacks.md) の「実装すること」の 2 の手順 2）。

ホストの関数から公開関数をもう一度呼んだ内側の呼び出しでは、印を消さずに、本体が返した 0 をそのまま返す。
内側で印を消すと、外側の Haskell の計算が、例外を知らずに 0 を使って続くからである。
Wasm のライブラリでは、`DATA_OFF_EXC_ACTIVE`、`DATA_OFF_EXC_VAL`、`DATA_OFF_ERR` の代わりに、大域変数 `$exc_active`、`$exc_val`、`$error`（`GL_ERROR`）に同じ処理をする。
Wasm の例外の値は線形メモリのセルなので、同じく `__mimoid_drop` で解放する。

### ホストへの知らせかた

ホストは、公開関数の値を使う前に `__mimoid_last_error` を読む。
`9` なら例外で抜けたことを表し、返った値は使わない。
`DATA_OFF_ERR` は、今の制限の失敗と同じく、`__mimoid_reset_heap` か `__mimoid_set_limits` を呼ぶまで残る。
エラーが残っている間に呼んだ関数の値は使わない、という決まりも、今の制限の失敗と同じである。

### 後始末

`__mimoid_reset_heap` は、`DATA_OFF_ERR` に加えて `DATA_OFF_EXC_ACTIVE` と `DATA_OFF_EXC_VAL`（Wasm では `$exc_active` と `$exc_val`）も 0 にする。
出口の処理が正しければ、ここで印が立っていることは無い。
それでも、ホストが処理の途中のプロセスを捨てずに使い直すときの最後の守りにする。
アリーナを巻き戻すので、例外の値はここでは解放せず、0 を書くだけにする。

### 文書

`docs/specifications.md` の捕まえられなかった例外の段落（4cd4380 の 259 行目、「ライブラリ、`Obj` には報告の処理を入れない」の文）を直し、ライブラリの公開関数の出口で例外を `9` として知らせて印を消すことと、ホストが値の前に `__mimoid_last_error` を読むことを、この ADR へのリンクつきで書く。
README の捕まえられなかった例外の段落（4cd4380 の 62 行目）にも、ライブラリでは `__mimoid_last_error` が `9` を返すことを一文で書く。

## 実装しないこと

- 例外の値（`error` に渡した文字列など）をホストに渡すこと。値は遅延したリストで、読むにはサンクを評価する必要がある。[ADR 0167](0167-report-uncaught-exceptions.md) が文面に入れないのと同じ理由である。
- 公開関数の入口で `DATA_OFF_ERR` を 0 にすること。今の制限の失敗は、ホストが巻き戻すまで残る決まりなので、例外だけを別の扱いにしない。
- マルチスレッドの出力で、例外の印をスレッドごとに分けること。今は、あるスレッドが投げた例外の印を、同時に動いている別のスレッドが見て抜けうる。呼び出しの深さもプロセスに一つなので、同時に動く別のスレッドがいれば、出口は印を消さない。
直すには、データ領域のうち、例外と制限の状態をスレッドごとに持つ必要がある。これは別の ADR で扱う。
- 言語のフロントエンドが作る実行形式。`mimoid_entry` が例外を捕まえる（[ADR 0167](0167-report-uncaught-exceptions.md) の調査の 5）。
- ネイティブの `Obj`。`Obj` は、ほかのオブジェクトや C のドライバとリンクするための出力で（[ADR 0010](0010-mold-native-link-boundary.md) の 8 行目、`scripts/run-benchmarks.sh:56-58`）、[ADR 0182](0182-run-haskell-on-large-stacks.md) の「実装すること」の 4 により切り替えの関数も持つので、包みを置く場所はある。
  それでも外すのは、`Obj` では、ホストが失敗を読む `__mimoid_last_error` も、後始末の `__mimoid_reset_heap` も公開されていないからである。
  ランタイムの補助関数を大域のシンボルにするのは、`is_library`（`StaticLib` と `SharedLib`、`crates/mimoid-ir/src/options.rs:136-138`）のときだけである（`aarch64.rs:1001-1028`、`x86_64.rs:1057-1078`）。
  `Obj` の `__mimoid_last_error` と `__mimoid_reset_heap` は、計量があるときに作られても（`aarch64.rs:2876`）、内部のシンボルにとどまる。
  このため、`Obj` で `9` を書いても読む手段が無い。
  出口で印だけを消すと、例外で抜けた呼び出しの 0 を正しい値と見分けられないまま、次の呼び出しが続く。
  `Obj` で失敗を知らせるには、まず補助関数を公開するかを決める必要があり、それは [ADR 0018](0018-host-effects-metering-and-embed-abi.md) の書き出しの範囲を変えるので、別の ADR で扱う。

## 型とデータ構造

新しい型と新しいエラーの値は足さない。
データ領域に呼び出しの深さの欄を一つ、Wasm に大域変数を一つ足す。

```rust
// crates/mimoid-native/src/lib.rs
/// Nesting depth of library public-function calls (ADR 0193).
pub(crate) const DATA_OFF_LIB_CALL_DEPTH: usize = /* ADR 0182 が足す欄の後の空き */;
// crates/mimoid-native/src/lib.rs（ADR 0167 が足したもの）
pub(crate) const NATIVE_ERR_UNCAUGHT_EXCEPTION: u64 = 9;
// crates/mimoid-wasm/src/wasm_embed.rs（ADR 0167 が足したもの）
pub(crate) const ERR_UNCAUGHT_EXCEPTION: i32 = 9;
```

## 不変条件

- I1: ライブラリの公開関数のいちばん外側の呼び出しが例外で抜けたとき、戻った後の `__mimoid_last_error` は、それまで 0 なら `9` であり、0 でなければその値のままである。
- I2: いちばん外側の呼び出しから戻った後、`DATA_OFF_EXC_ACTIVE` と `DATA_OFF_EXC_VAL`（Wasm では `$exc_active` と `$exc_val`）と、呼び出しの深さは 0 である。
- I3: 例外で抜けた呼び出しの後に `__mimoid_reset_heap` を呼べば、次の呼び出しは、例外を一度も投げていないプロセスと同じ値を返す。
- I4: 内側の呼び出し（ホストの関数から呼んだ公開関数）が例外で抜けても、印は残り、外側の呼び出しも例外として抜ける。
- I5: 例外を投げなかった呼び出しの値と `__mimoid_last_error` は、今と変わらない。

## 受けいれ条件

| 条件 | 期待 | 不変条件 |
| --- | --- | --- |
| `boom (-1)` を呼んだ直後の `__mimoid_last_error` | `9` | I1 |
| 例外の後に `__mimoid_reset_heap` を呼び、`addOne 1`、`sumTo 10`、`boom 5` を呼ぶ | 値は 2、55、5 で、`__mimoid_last_error` は 0 | I2、I3 |
| 制限の失敗（`1 = StepLimitExceeded`）の後に例外を投げる | `__mimoid_last_error` は `1` のまま | I1 |
| ホストの関数から呼んだ公開関数が例外で抜ける | 外側の呼び出しも 0 を返し、`__mimoid_last_error` は `9` | I4 |
| 既存の全テスト | 通る | I5 |

## テスト設計

- `languages/haskell/tests/adr0193.rs`
  - `adr0193_exception_does_not_leak_into_next_call`: Haskell の `Lib`（`boom`、`addOne`、`sumTo`）を `StaticLib` にし、C のホストとリンクして、受けいれ条件の 1 行目と 2 行目を `SingleThread` と `MultiThread` の両方で、`run_stack_bytes` が既定と 0 の両方で確かめる。調査の 6 で、4cd4380 では失敗することを確かめた。
  - `adr0193_earlier_limit_error_is_kept`: `__mimoid_set_limits` で燃料を小さくして `sumTo` を止め、その後に `boom (-1)` を呼んで `__mimoid_last_error` が `1` のままであることを確かめる。
  - `adr0193_nested_exception_reaches_outer_call`: ホストの関数を引数に取る公開関数から、ホストの関数の中で `boom (-1)` を呼び、外側が 0 を返して `__mimoid_last_error` が `9` になることを確かめる。
- `crates/mimoid-wasm/tests/adr0193.rs`
  - `adr0193_wasm_library_clears_exception`: Wasm のライブラリで、受けいれ条件の 1 行目と 2 行目を確かめる。

## トレードオフ

公開関数の呼び出しごとに、深さの増減と、印を読む命令と分岐が一組増える。
[ADR 0182](0182-run-haskell-on-large-stacks.md) の切り替えの関数が無い出力では、包みを通る関数呼び出しも一つ増える。
例外を使わないプログラム（`program_has_exceptions` が偽）では印が立たないので、包みも処理も出さない。
一方、ホストが返った値を使う前に `__mimoid_last_error` を読むという手間が、例外にも及ぶ。
これは今の制限の失敗と同じ決まりなので、ホストのコードは一つの確かめで両方を扱える。

内側の呼び出しで印を消さないので、ホストの関数は、内側の失敗を内側の値だけからは知れない。
内側の呼び出しの後に `__mimoid_last_error` を読めば知れる。
印を内側で消して外側を続ける案は、外側が例外を知らずに誤った値を返すので採らない。

## 参考文献

- [ADR 0010](0010-mold-native-link-boundary.md): `Obj` をほかの入力とリンクする経路
- [ADR 0018](0018-host-effects-metering-and-embed-abi.md): ライブラリの書き出しとエラーの値
- [ADR 0167](0167-report-uncaught-exceptions.md): 捕まえられなかった例外の実行形式での知らせかた
- [ADR 0182](0182-run-haskell-on-large-stacks.md): 公開関数の包みと入れ子の深さ
- `crates/mimoid-native/src/aarch64.rs`（4cd4380）
- `crates/mimoid-ir/src/mssa/lower.rs`（4cd4380）
