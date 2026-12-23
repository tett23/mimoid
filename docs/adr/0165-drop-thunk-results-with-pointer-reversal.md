# ADR 0165: 評価済みサンクの結果を落とすことと、ポインタ反転による有界スタックの回収

Status: superseded [{"part":"実行形式の `__mimoid_drop` を変えないこと","by":["docs/adr/0239-reclaim-values-in-native-executables.md"],"kind":"replace"}]

## 文脈

本 ADR では、値への参照を `__mimoid_drop` で手放して参照カウントを `1` 減らすことを「落とす」と書く。
参照カウントが `0` になったセルの子を落とし、そのセルのメモリをアロケータへ返す処理を「回収」と書き、セルのメモリをアロケータへ返すことだけを「解放」と書く。
また、参照カウントが `0` になり、子をまだ処理し終えていないセルを「回収中のセル」と呼ぶ。

Wasm バックエンドの `__mimoid_drop` は、`result_traced` のサンクを回収するときに、評価済みの結果 `[ptr + 24]` を落とさない。
このため、ヒープ上の値（`TAG_CON` など）を結果に持つサンクを回収するたびに、その結果のセルが残る。
[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) はこの不具合を「調査した事項」の 7 に記録し、「実装しないこと」で範囲外とした。
そのため、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の Wasm の I5 のテストは、ヒープ上の結果ではなく即値の結果で確かめている。

しかし、判定を直すだけでは足りない。
結果を落とすようにすると、長い連鎖の回収で `__mimoid_drop` が自分自身を再帰して呼び、Wasm のコールスタックが溢れる。
ネイティブの `__mimoid_drop` も同じ形の再帰を持ち、連鎖がさらに長いときにスタックが溢れる。

そこで本 ADR（ベースコミット `24c4433b0929e6e5a19493b4dae9b2e96886861d`）は、Wasm の判定を直してリークを止め、あわせて Wasm とネイティブの `__mimoid_drop` を、回収の途中経過を回収中のセル自身に書くポインタ反転の反復に置き換える。
これにより、回収のコールスタック消費は、値の形と深さによらない定数になる。

## 調査した事項

`tett23/mimoid` `24c4433b0929e6e5a19493b4dae9b2e96886861d` を調査して確かめた事実は次のとおりである。
実行して確かめた結果（1、6、7、8、9）は、`aarch64-apple-darwin` で、Node.js を Wasm の実行に使って得た。
ここでいう「素直な修正」は、`runtime_emit.rs:740` の `i32.and` の前に、`meta & 0x8000_0000` の値を `0` か `1` に直す `i32.const 0; i32.ne` の 2 命令（3 バイト）を足したものである。

### 1. Wasm で評価済みサンクの結果が残る

`crates/mimoid-wasm/src/wasm/runtime_emit.rs` の `emit_rc_zero_reclaim` は、評価済みのサンクの結果 `[ptr + 24]` を落とす条件を `(meta & 0x8000_0000) & (block_sz == 0 || block_sz >= 32)` として `i32.and` で計算する（`runtime_emit.rs:722-741`、`i32.and` は `740` 行）。
左の項は `0` か `0x8000_0000` で、右の項は `0` か `1` なので、積は常に `0` になる。

この不具合は、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の I2 と I5 のプログラム（深さ `400` の `yield` 連鎖、先頭を 2 回、中間を 1 回強制する）で、継続関数の戻り値を即値から `TAG_CON` のセル `Con1(v)`（`24` バイト）に変えたもので再現した。
ライブラリモード（`EmitKind::StaticLib`）で全ルートを落とした後の出力（`main()` の値と `__mimoid_heap_in_use()`）は、Wasm で `400201400,9600` だった。
残った `9600` バイトは、`400` 個の `Con1` の大きさ（`400 * 24`）に等しい。
同じプログラムのネイティブ（`aarch64`）の出力は `400201400,0` だった。

### 2. ネイティブの判定は正しい

ネイティブの `__mimoid_drop` は、`result_traced` のビットを `and` で取り出した後、`0` かどうかで分岐する（`crates/mimoid-native/src/aarch64.rs:1663-1672` の `cbz_label`、`crates/mimoid-native/src/x86_64.rs:1721-1731` の `test_rr` と `jcc_label(Cc::E, ...)`）。
したがって、結果を落とさない不具合は Wasm だけにある。
なお、ネイティブの実行形式モードでは、`__mimoid_drop` は回収の分岐を持たない（`aarch64.rs:1620` の `if !as_exe`）。

### 3. 今の `__mimoid_drop` は最後の子だけを反復で落とす

Wasm の `__mimoid_drop`（`build_rt_rc_adjust`）は、外側のループを持つ（シングルスレッドは `runtime_emit.rs:183-190`、`373-387`、マルチスレッドは `293-309`）。
子を落とすときは `emit_schedule_drop_child`（`runtime_emit.rs:393-414`）を通し、直前に予約した子を `call drop_fn_idx` で再帰して落としてから、今の子を `local 8` に予約する。
最後に予約した子だけが、外側のループで反復して落とされる。
ネイティブも同じ形で、直前の子を再帰して落とし（`aarch64.rs:1718-1724`、`1787-1793` の `bl_sym("__mimoid_drop")`、`x86_64.rs:1784`、`1855` の `rt_call_sym("__mimoid_drop", is_win)`）、最後の子 `tail_child` を末尾ジャンプで落とす（`aarch64.rs:1799-1810`、`x86_64.rs:1877`）。

したがって、最後でない子を通って深くなる値では、深さに比例して `__mimoid_drop` のフレームが積まれる。
リストの `Cons` のように深さが最後の子に偏る値だけが、定数のスタックで回収される。
回収待ちのリストや作業スタックといった、ほかの反復の仕組みは、Wasm にもネイティブにもない。

### 4. セルの種類ごとの子の決め方

今の回収は、セルの種類ごとに、子のスロットの先頭と数と、各スロットを落とすかどうかを次のように決める。

- `TAG_CLOSURE`、`TAG_TRAMP_MORE`、`TAG_MUTARRAY` は、`+8` の数（`cap_count` か `len`）だけのスロットを、それぞれ `+32`、`+24`、`+16` から見る（`runtime_emit.rs:526-600`、`aarch64.rs:1674-1684`）。
  `TAG_TRAMP_MORE` は、`+12` の `non_ptr_mask` のビットが立ったスロットを飛ばす（`runtime_emit.rs:544-564`、`638-652`）。
- 未評価のサンクは `meta & 0x7FFF_FFFF`（`cap_count`）個のスロットを `+24` から、評価済みのサンクは `[+24]` の 1 個を見る（`runtime_emit.rs:702-838`）。
  それ以外の状態（`THUNK_STATE_EVALUATING`、`= THUNK_STATE_BLACKHOLE`、`crates/mimoid-ir/src/mssa/mod.rs:76-77`）のサンクは、子を落とさない。
- そのほかのタグは、`+8` の `arity` が `32` を超え、かつタグが `TAG_BYTEARRAY`、`TAG_STRING`、`TAG_BIGINT`、`TAG_BOXED_I64`、`TAG_BOXED_F64`、`TAG_HOST_OPAQUE`、`TAG_TRAMP_DONE` のどれでもないとき、`arity` 個のスロットを `+16` から見る（`runtime_emit.rs:840-866`）。
  このとき、番号 `32` 以上のスロットはすべて落とし、`32` 未満は `+12` の `ptr_mask` のビットで決める（`runtime_emit.rs:917-928`）。
  ネイティブの除外のタグの一覧は、Wasm の一覧に `TAG_THUNK` を足したものである（`aarch64.rs:1737-1750`）。
- それ以外のそのほかのタグは、`+12` の `ptr_mask` が `0` になるまでスロットを `+16` から見て、ビットが立ったものを落とす（`runtime_emit.rs:969-1058`、`aarch64.rs:1756-1797`）。
  `TAG_MUTREF` はこの経路を通り、作るときに `ptr_mask = 1` を書く（`runtime_emit.rs:3340-3357`）。
- Wasm は、どの経路でも、ブロックの大きさを超えるスロットを読まない（`runtime_emit.rs:615-637`、`897-916`、`993-1012`）。

### 5. 値を落とす前の検査は、バックエンドで違う

Wasm の `__mimoid_drop` は、値が `2^32` 以上か、`heap_init + 8` より小さいか、`8` の倍数でないときに何もしない（`runtime_emit.rs:192-224`）。
ネイティブの `__mimoid_drop` は、値が `0xFFF` 以下か、`8` の倍数でないときに何もしない（`aarch64.rs:1587-1591`）。
どちらも、参照カウントが `0` 以下か `i32::MAX`（不死）のときは減らさない（`runtime_emit.rs:314-337`、`aarch64.rs:1608-1613`）。
`__mimoid_dup` と `DropReuse` にも、参照カウントが `0` 以下のセルに触れない検査がある（`runtime_emit.rs:53-70`、`236-241`、`323-327`、`aarch64.rs:1561-1562`、`1596-1597`、`1609-1610`）。

### 6. 最後でない子を通る長い連鎖の回収

最後でない子を通る連鎖として、`t_k` が `Pair(t_{k-1}, Leaf(7))` に評価される `result_traced` のサンクの連鎖を作った。
各 `t_k` は作った直後に強制し、最後に `t_n` だけを落とす。
この連鎖を回収すると、`Pair` の 1 番目の子 `t_{k-1}` が最後でない子になる。
1 段あたりの大きさは `88` バイト（`Pair` が `32`、`Leaf` が `24`、サンクが `32`）である。

ベースコミットのままの結果は次のとおりである。
「MT」は `ConcurrencyMode::MultiThread` で、そのほかはシングルスレッドである。

| 長さ `n` | Wasm | ネイティブ（`aarch64`） |
| --- | --- | --- |
| `1` | `42,56` | `42,0` |
| `400` | `42,35168` | `42,0` |
| `100,000` | `42,8799968` | `42,0`（MT も `42,0`） |
| `200,000` | 未計測 | `SIGSEGV`（シグナル `11`、MT も同じ） |
| `1,000,000` | `42,87999968` | `SIGSEGV`（シグナル `11`） |

Wasm は結果を落とさないため、`88 * n - 32` バイトを残す。
ネイティブは `n = 200,000` 以上で落ちる。
最後の `Drop` を除いた同じプログラムは、ネイティブで `n = 200,000`（シングルスレッドと MT）、`500,000`、`1,000,000` のどれも終了コード `0` で終わり、`__mimoid_heap_in_use()` は `88 * n` を返した（`n = 200,000` で `17600000`）。
したがって、ネイティブが落ちる場所は回収である。

### 7. Wasm のメモリの上限

Wasm のメモリの上限のページ数は、`limits.heap_limit_bytes` から決まり、指定がなければ `1024` ページ（`64 MiB`）、少なくとも `256` ページである（`crates/mimoid-wasm/src/wasm/mod.rs:733-738`）。
ただし、上限をメモリの節に書くのはマルチスレッドの共有メモリのときだけで、シングルスレッドのメモリは下限だけを書く（`mod.rs:991-999`）。

実際、シングルスレッドの Wasm は、`heap_limit_bytes` を指定しないまま `n = 1,000,000` の連鎖を作り、`42,87999968`（`64 MiB` を超える）を出力した。
これに対し MT の Wasm は、指定しないと `n = 700,000` と `1,000,000` で `RuntimeError: unreachable` で落ち、`heap_limit_bytes = 268435456`（`256 MiB`）を指定すると `n = 1,000,000` で `42,87999968` を出力した。

### 8. 素直な修正で Wasm のスタックが溢れる

素直な修正を入れると、1 の再現は Wasm で `400201400,0` を返し、リークは止まる。
6 の連鎖は、シングルスレッドの Wasm で `n = 1`、`400`、`1,000`、`2,000`、`3,000`、`5,000` が `42,0` を返したが、`n = 7,000`、`10,000`、`100,000` は `RangeError: Maximum call stack size exceeded` で落ちた。
MT の Wasm では、`n = 3,000` と `5,000` が `42,0` を返し、`n = 10,000` が同じ `RangeError` で落ちた。
シングルスレッドの `n = 10,000` のスタックトレースは、`wasm-function[10]` が同じ位置（`0xc46`）から自分自身を呼ぶフレームの繰り返しだった。
出力した Wasm はインポートの節を持たず、エクスポートの `__mimoid_drop` は関数 `10` を指していた。
これは、`mod.rs:93` の `drop: base + 10` と、`mod.rs:325` の `RtFns::with_base(import_func_count)` に合う。

同じ修正で、`languages/haskell/tests/adr0121.rs` の `adr0121_i2_builder_to_lazy_bytestring_100k_chunks_no_stack_overflow`（`foldl'` で `100,000` 個の `B.word8` を `<>` でつなぐ `Builder`）は、Wasm で `RangeError: Maximum call stack size exceeded` になって落ちた。
そのスタックトレースは、`wasm-function[11]` が自分自身を呼ぶフレームの繰り返しだった。
`languages/haskell/tests/e2e.rs` の `adr0101_i2_bytestring_builder_ten_thousand_chunks`（`10,000` 個の `Builder` をつなぐ）も、同じ `RangeError` で落ちた（`wasm-function[11]`）。
呼び出し位置とフレームの先頭の差は、この 2 個のテスト（`0x8201 - 0x7eed`、`0x9425 - 0x9111`）と 6 の連鎖（`0xc46 - 0x932`）のどれも `0x314` であり、同じ `__mimoid_drop` の再帰と見られる（推測）。
この 2 個のテストの検査は Wasm の成功を確かめてからネイティブを確かめる（`languages/common/src/harness.rs:73-77`）ため、ネイティブはこの実行では確かめられていない。

### 9. 素直な修正で変わるほかのテスト

素直な修正で、`tests/symbol_interning_speed_adr0031.rs` の 2 個のテストが、Wasm の出力の大きさとハッシュの変化で落ちた。
`adr0031_i1_adr0046_i4_wasm_only_golden_changes` は `empty` の Wasm が `3434` バイトから `3440` バイトに、`adr0044_i2_i3_modes_and_abi` は `opt` の Wasm が `8024` バイトから `8030` バイトに変わった。
6 バイトの増加は、`emit_rc_zero_reclaim` が `__mimoid_drop_reuse` と `__mimoid_drop` の 2 か所（`runtime_emit.rs:141`、`365`）に展開され、それぞれに 3 バイトが足されるためである。

同じ修正で、`tests/bounded_native_stack_adr0101.rs` の 2 個のテストは通り、`crates/mimoid-wasm` のテストはすべて通った。
`languages/haskell` のテストのうち、8 の 2 個のほかに落ちたのは `adr0124_a2_emet_parser_benchmark`（`compile+opt took too long: 42778ms`）だけだった。
これはコンパイルにかかった時間の上限による失敗で、計測した間のマシンの CPU の空きは `0%` だった（`top -l 2 -n 0`）。
ランタイムの命令の修正とは関係しないと見られる（推測）。

### 10. `DropReuse` の回収には届かない

`__mimoid_drop_reuse`（`build_rt_drop_reuse`）のシングルスレッドの経路は、参照カウントが `1` ならそのセルを返して終わる（`runtime_emit.rs:96-112`）。
それ以外は、参照カウントが `0` より大きく `i32::MAX` でないときだけ `1` 減らす（`runtime_emit.rs:114-139`）。
このとき参照カウントは `2` 以上なので、減らした後は `0` にならず、続く `emit_rc_zero_reclaim`（`runtime_emit.rs:141-148`）の回収には届かない。
マルチスレッドの経路（`runtime_emit.rs:30-94`）は、`emit_rc_zero_reclaim` を呼ばない。
なお、`docs/specifications.md:77` は「`build_rt_drop_reuse` における `rc == 0` 時の `freelist_base` 回収」と書いている。

### 11. ポインタ反転による回収

Perceus で参照カウントを挿入する Koka（`koka-lang/koka` `a73c1c107e6371bcc7afa1167e0c50a75bc1df40` の `readme.md:34`）のランタイムは、参照カウントが `0` になったブロックとその子を、追加のスタックを使わずに回収する（`kklib/src/refcount.c:314-320`）。
その `kk_block_drop_free_recx`（`refcount.c:370-456`）は、最後でない子へ降りるときに、親へのポインタをブロックのフィールド `0` に書き、次に処理するフィールドの番号をヘッダの 8 ビットの `_field_idx` に書いてから降りる（`refcount.c:318-319`、`425-426`、`kklib/include/kklib.h:138`）。
最後の子へ降りるときは、親を書かずに今のブロックを解放してから降りる。
子を処理し終えたブロックを解放したら、書いておいた親へ戻って、書いておいた番号から続ける。

ただし、Koka の方法には、本 ADR と違う点が三つある。
第一に、子の参照カウントが `0` になったとき、子がフィールドを持たないか 1 個だけなら、降りずにその場で解放する（`refcount.c:325-331` から `kk_block_fast_drop_free`、`refcount.c:43-87`）。
第二に、フィールドの数が `255`（`KK_SCAN_FSIZE_MAX`、`kklib.h:145`）を超えるブロックは、`kk_block_drop_free_large_rec` で要素ごとに再帰するため、そのブロックの入れ子の深さだけスタックを使う（`refcount.c:347-367`、`406-408`）。
第三に、親を書く場所は常にフィールド `0` で、番号はヘッダの専用の 8 ビットに書く。
mimoid のセルのヘッダには番号を書く専用の場所がないため、本 ADR は番号を `rc` のワードに、親を降りた子のスロットに書く（「型とデータ構造」の節）。

## 実装すること

### 1. Wasm の結果の判定を直す

Wasm の `__mimoid_drop` の評価済みサンクの判定を、`(meta & 0x8000_0000) != 0 && (block_sz == 0 || block_sz >= 32)` とする。
これにより、`result_traced` のサンクの結果 `[ptr + 24]` を、ネイティブと同じ条件で落とす。
この判定は、2 の反復の `shape(b)` に入れる。

### 2. `__mimoid_drop` をポインタ反転の反復にする

Wasm の `build_rt_rc_adjust`（`is_dup == false`）、ネイティブの `aarch64.rs` と `x86_64.rs` のライブラリモードの `__mimoid_drop` を、「アルゴリズム」の節の反復に置き換える。
シングルスレッドとマルチスレッドの両方を置き換える。
参照カウントが `0` になったセルは、ほかのどこからも参照されないため、マルチスレッドでもそのセルを書き換えるのは減らしたスレッドだけである。

子の参照カウントを減らす処理は、回収をしない `dec_to_zero(v)`（補助関数か、反復の中に展開した命令列）にまとめる。
`dec_to_zero(v)` は、値を落とす前の今の検査をバックエンドごとにそのまま行う（「調査した事項」の 5）。
すなわち、Wasm は `2^32` 以上、`heap_init + 8` 未満、`8` の倍数でない値を、ネイティブは `0xFFF` 以下と `8` の倍数でない値を除き、どちらも参照カウントが `0` 以下か `i32::MAX` のセルを除く。
残ったセルの参照カウントを `1` 減らし、`0` になったときだけそのセルのアドレスを、それ以外は `0` を返す。
マルチスレッドでは、今と同じ CAS のループで減らす（Wasm は `runtime_emit.rs:226-268`、`aarch64` は `ldaxrw` と `stlxrw`、`aarch64.rs:1592-1606`）。
`dec_to_zero(v)` はほかの関数を呼ばない。

セルの解放（`heap_in_use` の減算とフリーリストへの追加、ネイティブの `__mimoid_free_cell`）は、今の処理をそのまま使う。
ネイティブの `__mimoid_free_cell` は、大きなブロックでは `munmap` か `free` を 1 段だけ呼ぶ（`aarch64.rs:1801`、`1894-1934`）。
`emit_schedule_drop_child` と、外側のループの `local 8`、ネイティブの `tail_child` は使わなくなるので消す。

### 3. `DropReuse` の届かない回収を消す

`build_rt_drop_reuse` の `emit_rc_zero_reclaim` の呼び出し（`runtime_emit.rs:141-148`）は、「調査した事項」の 10 のとおり届かないため消す。
これで `emit_rc_zero_reclaim` を使う箇所がなくなるので、関数ごと消す。
`DropReuse` の振る舞い（参照カウントが `1` ならトークンとして返し、それ以外は `1` 減らす）は変えない。

### 4. テストと文書を直す

「テスト設計」の節のテストを足す。
`tests/symbol_interning_speed_adr0031.rs` の黄金値（Wasm、`aarch64`、`x86_64` の出力の大きさと SHA-256）のうち、本 ADR で変わるものを、実装した後の値に更新する。
黄金値を変える理由として、各テストの近くの注釈に本 ADR を書く。

`crates/mimoid-wasm/tests/adr0160.rs` の `adr0160_i2_i5_memoized_reforce_and_zero_heap_in_use` の注釈は、リークが本 ADR で直ったことを示すように直す。
このテストの検査の中身と名前は変えない。

`docs/specifications.md:77` は、次の 2 点を本 ADR へのリンクつきで直す。
`__mimoid_drop` の「再帰解放」の記述には、回収をポインタ反転の反復で行い、コールスタック消費が値の深さによらないことを書き足す。
「`build_rt_drop_reuse` における `rc == 0` 時の `freelist_base` 回収」は、3 で消すので削る。

## 実装しないこと

- ネイティブの実行形式モードの `__mimoid_drop` は、今も回収をしないため変えない（「調査した事項」の 2）。
- コンパイラが挿入する `Dup`、`Drop`、`DropReuse` の位置と、呼び出し側に展開する高速パス（`docs/specifications.md:76`）は変えない。
  本 ADR が変えるのは、参照カウントが `0` になった後のランタイムの回収だけである。
- セルのレイアウトと、`meta` と `ptr_mask` のビットの割り当ては変えない。
  回収中のセルの `rc` のワードと 1 個のスロットを一時的に書き換えるが、そのセルはほかから参照されず、回収の後に解放される。
- Koka のように 1 個だけの子を持つ子もその場で回収する最適化は入れない。
  1 個の子は「最後の子」の経路で親を書かずに降りるため、スタックにも速さにも差がないためである。
- 循環した値は参照カウントでは回収できず、本 ADR でも扱わない。

## 型とデータ構造

回収中のセルは、次のように 2 か所を書き換える。
ほかのオフセット（`tag`、`+8`、`+12`、ほかのスロット）は書き換えない。

```text
回収中のセル（rc == 0 になった後）:
  +0                    scan_word: u32   // 0x8000_0000 | i。i は降りた子のスロットの番号（元は rc）
  slot_base(b) + i*8    parent:    u64   // 1 つ上の回収中のセル（無いときは 0）。元は子 i への参照
```

`scan_word` は最上位ビットを立てて書き、`i32` として負の値にする。
これにより、回収中のセルに `__mimoid_dup`、`__mimoid_drop`、`DropReuse` が誤って触れても、参照カウントが `0` 以下のセルとして今の検査（「調査した事項」の 5）で何もしない。
番号 `i` は `2^31` 未満でなければならない。

Wasm は `parent` に 32 ビットのアドレスを `i64` で書き、ネイティブは 64 ビットのアドレスを書く。

## アルゴリズム

`shape(b)` は、セル `b` の種類と状態から、スロットの先頭 `slot_base`、スロットの数 `n`、および番号 `i` のスロットを落とすかどうか `is_ptr(i)` を次の表のとおりに返す。
表は「調査した事項」の 4 の今の判定をそのまま並べたもので、1 の判定の修正だけが違う。
`excluded` は、`TAG_BYTEARRAY`、`TAG_STRING`、`TAG_BIGINT`、`TAG_BOXED_I64`、`TAG_BOXED_F64`、`TAG_HOST_OPAQUE`、`TAG_TRAMP_DONE`（ネイティブはこれに `TAG_THUNK`）の集合である。

| 種類 | 条件 | `slot_base` | `n` | `is_ptr(i)` |
| --- | --- | --- | --- | --- |
| `TAG_CLOSURE` | なし | `32` | `[+8]`（`cap_count`） | 真 |
| `TAG_TRAMP_MORE` | なし | `24` | `[+8]`（`cap_count`） | `i >= 32` または `[+12]` の `non_ptr_mask` のビット `i` が `0` |
| `TAG_MUTARRAY` | なし | `16` | `[+8]`（`len`） | 真 |
| `TAG_THUNK` | 未評価 | `24` | `[+12] & 0x7FFF_FFFF` | 真 |
| `TAG_THUNK` | 評価済み | `24` | `(meta & 0x8000_0000) != 0` かつ（`block_sz == 0` または `block_sz >= 32`）なら `1`、それ以外は `0` | 真 |
| `TAG_THUNK` | `THUNK_STATE_EVALUATING` | `24` | `0` | なし |
| そのほか | `[+8] > 32` かつタグが `excluded` にない | `16` | `[+8]`（`arity`） | `i >= 32` または `ptr_mask` のビット `i` が `1` |
| そのほか（`TAG_MUTREF` を含む） | 上の行に当たらない | `16` | `ptr_mask == 0` なら `0`、それ以外は `32 - clz(ptr_mask)` | `ptr_mask` のビット `i` が `1` |

`ptr_mask` は `[+12]` の 32 ビットの値である。
Wasm では、どの行も、ブロックの大きさ `block_sz` が `0` でなく、スロットの終わり（`slot_base + i * 8 + 8`）が `block_sz` を超えるスロットを読まない（「調査した事項」の 4）。
`is_ptr(i)` が真でも、`dec_to_zero` はヒープポインタでない値を除く。

`__mimoid_drop(v)` は、次の反復で値を落とし、参照カウントが `0` になったセルを回収する。

```text
__mimoid_drop(v):
  b = dec_to_zero(v)
  if b == 0: return
  parent = 0
move_down:
  i = 0
scan:
  (base, n, is_ptr) = shape(b)
  while i < n:
    if is_ptr(i):
      c = dec_to_zero(load64(b + base + i*8))
      if c != 0:
        if shape(c).n == 0:                 // 子を持たない子: 降りずに解放する
          free(c)
        else if i + 1 < n:                  // 最後でない子: 親を書いて降りる
          store32(b + 0, 0x8000_0000 | i)
          store64(b + base + i*8, parent)
          parent = b
          b = c
          goto move_down
        else:                               // 最後の子: b を解放してから降りる
          free(b)
          b = c
          goto move_down
    i = i + 1
  free(b)
  if parent != 0:                           // 親へ戻る
    b = parent
    i = load32(b + 0) & 0x7FFF_FFFF
    parent = load64(b + slot_base(b) + i*8)
    i = i + 1
    goto scan
```

子を持たない子をその場で解放するのは、`Leaf` のような葉へ降りるときの、親を書いて戻る書き込みと読み込みを省くためである。
Koka も同じ最適化を持つ（「調査した事項」の 11）。
「調査した事項」の 4 のとおり、子を持たない子は今の実装でも再帰の呼び出しの先で子を見ずに解放されるため、この最適化で回収の結果は変わらない。

最後の子かどうかは、ポインタかどうかによらず、スロットの位置で決める。
後ろのスロットがすべて即値のときも親を書いて降りるが、その親へ戻った後は即値を読み飛ばして解放するだけなので、結果は変わらない。

親へ戻るときは、`is_ptr` を番号 `i` から計算し直す。
`ptr_mask` と `non_ptr_mask` を `i` だけ右へずらすとき、`i >= 32` では `0` とみなす。
これは、今の実装がマスクを 1 ずつ 32 回ずらした後の値と同じである。
Wasm の `i32.shr_u` はずらす量を `32` で割った余りとして扱うため、この場合分けを明示する。

## 不変条件

- I1: ライブラリモード（Wasm とネイティブ）で、循環しない値の最後の参照を `__mimoid_drop` で落とすと、その値から参照カウントでたどれるセルのうち、ほかから参照されないものがすべて解放され、`__mimoid_heap_in_use()` は値を作る前の値に戻る。
  値は、「アルゴリズム」の節の表のどの種類のセルを組み合わせたものでもよい。
- I2: `__mimoid_drop` が使うコールスタックの深さは、値の形と深さによらない定数である。
  この定数は、`__mimoid_drop` 自身のフレームと、解放の 1 段の呼び出し（ネイティブの `__mimoid_free_cell` から `munmap` か `free`）を含む。
- I3: `result_traced` が `0` の評価済みのサンクを回収しても、`[ptr + 24]` の値の参照カウントは変わらない。
- I4: 二つ以上の親から参照されるセルは、最後の親を回収したときにだけ、一度だけ解放される。
- I5: 不死のセル（`rc == i32::MAX`）とヒープポインタでない値は、`__mimoid_drop` で変わらない。

境界の入力は次のとおりである。
「期待」の `heap_in_use` は `__mimoid_heap_in_use()` の値である。

| 入力 | 期待 | 不変条件 | テスト |
| --- | --- | --- | --- |
| 子を持たないセル（`Leaf(7)`） | 解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_leaf_and_con1` |
| 子が 1 個のセル（`Con1(Leaf(7))`） | 両方が解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_leaf_and_con1` |
| `ptr_mask` の途中に即値がある `TAG_CON`（`Con3(Leaf, 7, Leaf)`、`ptr_mask = 0b101`） | 2 個の `Leaf` が解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_con_mask_with_immediate_gap` |
| `arity` が `32` と `33` の `TAG_CON`（全フィールドがヒープ上の値） | 全フィールドが解放される | I1 | `adr0165_i1_wide_con_and_mutarray` |
| `len` が `0`、`1`、`3` の `TAG_MUTARRAY`（`len = 3` は 3 要素とも `Pair` の連鎖の先頭） | 解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_wide_con_and_mutarray` |
| 捕捉が `0`、`1`、`3` 個の `TAG_CLOSURE`（`3` 個は先頭が `Pair` の連鎖） | 解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_closure_and_unforced_thunk` |
| 捕捉が `3` 個の未評価のサンク（先頭が `Pair` の連鎖） | 解放され、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_closure_and_unforced_thunk` |
| 捕捉が `3` 個で `non_ptr_mask = 0b010` の `TAG_TRAMP_MORE`（先頭が `Pair` の連鎖） | 番号 `1` の即値を飛ばし、`heap_in_use` が `0` に戻る | I1 | `adr0165_i1_tramp_more_non_ptr_mask_resume` |
| 6 の `Pair` の連鎖、`n = 1` | `42,0` | I1, I2 | `adr0165_i1_i2_a2_pair_chain` |
| 6 の `Pair` の連鎖、Wasm は `n = 1,000,000`（`heap_limit_bytes = 268435456`）、ネイティブは `n = 1,000,000` | 既定のスタックで `42,0` | I1, I2 | `adr0165_i1_i2_a2_pair_chain` |
| `Cons` が最後の子に連なるリスト、長さ `1,000,000` | 既定のスタックで回収され、`heap_in_use` が `0` に戻る | I1, I2 | `adr0165_i1_i2_cons_list_1000000` |
| [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の I5 のプログラムで、結果が `Con1(v)` | Wasm とネイティブで `400201400,0` | I1 | `adr0165_i1_a1_memoized_con_results_zero_heap_in_use` |
| `result_traced = false` の評価済みサンクの結果に、ほかにも参照を持つ `Leaf` を置く | サンクを落とした直後の `heap_in_use` が `Leaf` の大きさ（`24`）に等しく、その `Leaf` を落とすと `0` | I3 | `adr0165_i3_untraced_result_is_not_dropped` |
| 二つの `Pair` が同じ `Leaf` を参照する（`rc = 2`） | 1 つめを落とした後の `heap_in_use` が残りの `Pair` と `Leaf` の大きさに等しく、2 つめで `0` | I4 | `adr0165_i4_shared_leaf_freed_once` |
| 不死化したセルと、タグつき即値 | 落とす前と後で `heap_in_use` が変わらず、値を読める | I5 | `adr0165_i5_immortal_and_immediate_unchanged` |

## 受けいれ条件

- A1: Wasm とネイティブで、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の I2 と I5 のプログラムの結果を `Con1(v)` に変えたものが、ライブラリモードで `400201400,0` を出力する。
- A2: 「調査した事項」の 6 の `Pair` の連鎖を `n = 1,000,000` で作って落としたプログラムが、終了コード `0` で `42,0` を出力する。
  対象は、シングルスレッドと MT の Wasm（Node.js の既定のスタック、`heap_limit_bytes = 268435456`）と、シングルスレッドと MT のネイティブ（CI の `ubuntu-latest`、`macos-15`、`windows-latest` の既定のスタック）である。
- A3: `languages/haskell/tests/adr0121.rs` の `adr0121_i2_builder_to_lazy_bytestring_100k_chunks_no_stack_overflow` と、`languages/haskell/tests/e2e.rs` の `adr0101_i2_bytestring_builder_ten_thousand_chunks` が、Wasm とネイティブの両方で通る。
- A4: 既存のテストがすべて通る。
  `tests/symbol_interning_speed_adr0031.rs` の黄金値は、実装した後の値に更新したもので通る。
- A5: `bench-compare.yml` を、`base` をベースコミット、`head` を実装のコミット、`max_ratio` を既定の `1.10` として動かし、各ベンチマークの `head / base` が `1.10` 以下である。
  上回ったときは、このワークフローが記録する issue で追う。

A1 から A4 は CI の既存のテストのジョブで、A5 は `bench-compare.yml` で確かめる。

## テスト設計

- `crates/mimoid-wasm/tests/adr0165.rs` と `crates/mimoid-native/tests/adr0165.rs`（ライブラリモード、シングルスレッド）:
  - `adr0165_i1_a1_memoized_con_results_zero_heap_in_use`: [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の I2 と I5 のプログラムで、継続関数が `Con1(v)` を返し、`Force` の戻り値も落とすものを実行し、`400201400,0` を確かめる。
  - `adr0165_i1_leaf_and_con1`: `Leaf(7)` と `Con1(Leaf(7))` を作って落とし、それぞれ `heap_in_use` が `0` に戻ることを確かめる。
  - `adr0165_i1_con_mask_with_immediate_gap`: `Con3(Leaf, 7, Leaf)` を落とし、`heap_in_use` が `0` に戻ることを確かめる。
  - `adr0165_i1_wide_con_and_mutarray`: `arity` が `32` と `33` の `TAG_CON`、`len` が `0`、`1`、`3` の `TAG_MUTARRAY` を落とし、`heap_in_use` が `0` に戻ることを確かめる。
  - `adr0165_i1_closure_and_unforced_thunk`: 捕捉が `0`、`1`、`3` 個の `TAG_CLOSURE` と、捕捉が `3` 個の未評価のサンクを落とし、`heap_in_use` が `0` に戻ることを確かめる。
    捕捉の先頭には長さ `1,000` の `Pair` の連鎖を置き、番号 `0` の子へ降りてから戻る経路を通す。
  - `adr0165_i1_tramp_more_non_ptr_mask_resume`: 捕捉が `3` 個で `non_ptr_mask = 0b010` の `TAG_TRAMP_MORE` を同じように落とし、`heap_in_use` が `0` に戻ることを確かめる。
  - `adr0165_i1_i2_a2_pair_chain`: `Pair` の連鎖を `n = 1` と `n = 1,000,000` で作って落とし、どちらも `42,0` を確かめる（Wasm は `heap_limit_bytes = 268435456`）。
  - `adr0165_i1_i2_cons_list_1000000`: 最後の子に連なる長さ `1,000,000` のリストを落とし、`heap_in_use` が `0` に戻ることを確かめる。
  - `adr0165_i3_untraced_result_is_not_dropped`: `result_traced = false` の評価済みサンクを落とした直後に `heap_in_use` が `24` であることを確かめ、続けて結果の `Leaf` を落とすと `0` に戻ることを確かめる。
  - `adr0165_i4_shared_leaf_freed_once`: 二つの `Pair` が共有する `Leaf` を、片方ずつ落として、各段の `heap_in_use` を確かめる。
  - `adr0165_i5_immortal_and_immediate_unchanged`: 不死化したセルとタグつき即値を落とす前と後で `heap_in_use` が等しく、値を読めることを確かめる。
- `crates/mimoid-wasm/tests/adr0165.rs` と `crates/mimoid-native/tests/adr0165.rs`（ライブラリモード、MT）:
  - `adr0165_i1_i2_a2_mt_pair_chain`: `ConcurrencyMode::MultiThread` で `Pair` の連鎖を `n = 1,000,000` で作って落とし、`42,0` を確かめる（Wasm は `heap_limit_bytes = 268435456`）。
    ネイティブの MT の回し方は、`crates/mimoid-native/tests/adr0145.rs:256` の `ConcurrencyMode` を回す書き方にならう。
- `languages/haskell/tests/adr0121.rs` と `languages/haskell/tests/e2e.rs`:
  - 既存の `adr0121_i2_builder_to_lazy_bytestring_100k_chunks_no_stack_overflow` と `adr0101_i2_bytestring_builder_ten_thousand_chunks` で A3 を確かめる。

テストの名前の番号は、それぞれが確かめる不変条件と受けいれ条件を示す。

足すテストの所要時間は、ベースコミットで同じ長さの連鎖を作って動かした時間から見積もる。
`n = 1,000,000` の `Pair` の連鎖の 1 回は、Wasm で `547` から `756` ミリ秒、ネイティブで `770` から `826` ミリ秒（C のコンパイルとリンクを含む）だった。
`n = 1,000,000` を使うテストは Wasm とネイティブで 3 個ずつなので、足す時間は直列で約 `5` 秒と見積もる（推測）。
CI の時間の予算は 5 系統の合計で `300` 秒である（`docs/budgets.md:5`）。

## トレードオフ

第一の代替案である、Wasm の判定だけを直す案は採らない。
リークは止まるが、「調査した事項」の 8 のとおり、最後でない子を通る長さ `7,000` の連鎖と、`adr0121` と `e2e` の `adr0101_i2` の `Builder` で Wasm のスタックが溢れるためである。
ネイティブも、回収の深さが `200,000` を超える連鎖で落ちたまま残る。

第二の代替案である、回収待ちのセルを積む明示的な作業スタックを、ヒープ上のチャンク（[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の `ForceContChunk` と同じ形）に持つ案は採らない。
回収の途中でチャンクを確保するため、確保に失敗したときの扱いが要り、チャンク自身も `heap_in_use` に数えて解放し直す必要がある。
深さに比例する追加のメモリも要る。

第三の代替案である、回収待ちのセルを、そのセル自身に書いたリンクでつなぐ遅延回収のリストは採らない。
リンクを書く場所として `rc` のワード（32 ビット）しか空かないため、64 ビットのアドレスを持つネイティブでは収まらない。
リンクを `tag` や `+8` に書くと、そのセルの子を処理するために要る情報が消える。

第四の代替案である、確保のときに回収待ちのセルの子を減らす遅延の参照カウント（lazy decrement）は採らない。
落とした直後の `__mimoid_heap_in_use()` が `0` に戻らず、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の I5 などのリークの検査が意味を失うためである。

第五の代替案である、Wasm のスタックの上限を引き上げる案や、ネイティブで大きなスタックのスレッドを作る案は採らない。
深さに比例するスタック消費が残り、より長い連鎖で再び落ちる。
ブラウザなどの Wasm のホストでは、スタックの上限を mimoid の側から決められない。

本 ADR が採るポインタ反転は、回収中のセルの `rc` のワードと、処理済みの子のスロット（8 バイト）を使うため、追加の確保もメモリも要らず、Wasm とネイティブで同じ形で書ける。
「調査した事項」の 11 のとおり、Perceus を使う Koka のランタイムも同じ方法を使うが、本 ADR は Koka と違って大きなブロックも再帰せずに扱う。
一方で、Wasm のバイトコードと 2 つのアセンブラの 3 か所に同じ反復を書く必要があり、`shape(b)` をセルの種類ごとに正しく計算し直すことが要る。
この誤りは、境界の表の各行のテストで捕まえる。

回収の速さへの影響は、まだ計測していない。
反復は、最後でない子へ降りるたびに 2 回の書き込みと 2 回の読み込みを足す一方で、今の再帰の呼び出しとレジスタの退避を省く。
子を持たない子は降りずに解放するため、葉の多い値では足す処理が少ない。
前後の差は A5 で確かめる。

## 参考文献

- [ADR 0157: 深いサンク強制連鎖と標準ライブラリ文字列連結のスタック消費削減](0157-reduce-deep-thunk-force-stack-depth.md)
- [ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック](0160-iterative-non-tail-force-continuation-stack.md)
- `tett23/mimoid` `24c4433b0929e6e5a19493b4dae9b2e96886861d`: `crates/mimoid-wasm/src/wasm/runtime_emit.rs:30-148,183-190,192-224,226-268,293-309,314-337,373-387,393-414,526-1058,3340-3357`、`crates/mimoid-wasm/src/wasm/mod.rs:93,325,733-738,991-999`、`crates/mimoid-ir/src/mssa/mod.rs:76-77`、`crates/mimoid-native/src/aarch64.rs:1561-1562,1587-1613,1620,1663-1810,1894-1934`、`crates/mimoid-native/src/x86_64.rs:1721-1731,1784,1855,1877`、`crates/mimoid-native/tests/adr0145.rs:256`、`languages/common/src/harness.rs:73-77`、`languages/haskell/tests/adr0121.rs`、`languages/haskell/tests/e2e.rs`、`tests/symbol_interning_speed_adr0031.rs`、`docs/specifications.md:76-77`、`docs/budgets.md:5`、`.github/workflows/bench-compare.yml`
- `koka-lang/koka` `a73c1c107e6371bcc7afa1167e0c50a75bc1df40`: `readme.md:34`、`kklib/include/kklib.h:138,145`、`kklib/src/refcount.c:43-87,314-367,370-456`（<https://github.com/koka-lang/koka/blob/a73c1c107e6371bcc7afa1167e0c50a75bc1df40/kklib/src/refcount.c>）
