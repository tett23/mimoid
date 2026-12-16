# ADR 0053: 型の分からない位置の値を一様な表現にして、整数をポインタと取り違えない

Status: superseded [{"part":"比較演算での箱出し、ExactInt の表現操作とリテラル表現、およびテスト設計の実装前調査による差し戻し条件","by":["docs/adr/0067-uniform-value-comparisons-and-exactint-ops.md"],"kind":"replace"}]

## 文脈

mimoid のバックエンドは、型の分からない値がポインタかどうかを、ビット列の値だけで決めている。
参照カウントの増減（`Dup`、`Drop`）とサンクの評価（`Force`）は、`ValType` が `Unknown` の値も受け取る。
そのため、ビット列がヒープのアドレスの範囲にあり、8 の倍数である整数は、ポインタとして扱われる。
[ADR 0019](0019-general-letrec-and-updatable-thunks.md) は、wasm では線形メモリの範囲と 8 バイト境界の検査で、native では確保した最小と最大のアドレスで、この取り違えを防げるとした。
この前提は成り立たない。

取り違えは、Haskell のフロントエンドの作業で表に出た。
[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の型に従う下ろしは、`Int` と `Double` をサンク、構築子の欄、多相の関数の引数に、生の 64 ビット値のまま通す。
その結果、wasm では `sum (map (*8) [10000..10400])` が誤った値になり、native では 2^32 以上 2^39 未満の 8 の倍数の整数を評価すると SIGBUS で落ちた。
同じことは OCaml の `ref` でも起きるので、Haskell に限った問題ではない。

mimoid の rc1 は、6 つの言語のフロントエンドがライブラリを通すことを条件にしている。
Scala の `Long`、Haskell の `Int`、F# の `int64` は 64 ビットの整数なので、値を 64 ビットのまま正確に保たなくてはならない。
この ADR は、型の分からない位置に置く値の表現を決める。
64 ビットの整数と浮動小数点数を正確に保ったまま、ポインタかどうかを値の印で決められるようにする。

## 調査した事項

`main` の `13e3d67` と、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の作業ブランチの `5d2b534` と `c5af2b2` で調べた。

### ポインタかどうかの判定

- `ValType`（`src/builtins.rs:4-11`）は `Scalar`、`HeapPtr`、`SmallInt`、`HostOpaque`、`Float64`、`Unknown` の 6 つである。
  `may_be_heap_ptr` は `Unknown` を含み（`src/builtins.rs:16-21`）、`trace_in_ptr_mask` は含まない（`src/builtins.rs:25-27`）。
  構築子の `ptr_mask` は、欄の型が `trace_in_ptr_mask` を満たすときだけビットを立てる（`src/wasm.rs:5763-5775`、`src/native/aarch64.rs:4704-4716`）。
  そのため、`Unknown` の欄にあるポインタは、構築子の再帰的な解放で辿られない。
- 整数（`Scalar`）は、印の無い生の 64 ビット値である。
  `Float64` も `f64::to_bits()` をそのまま置き、箱に入れない（[ADR 0020](0020-float64-bitwise-and-string-primops.md)）。
  このため、`Unknown` の位置では、整数と浮動小数点数とポインタをビット列で見分けられない。
- wasm の `build_rt_rc_adjust`（`src/wasm.rs:1285-`）は、2^32 以上の値、`heap_init + 8` より下の値、`$heap_ptr` 以上の値、8 の倍数でない値を即値として素通りさせ、残りをポインタとして rc を読み書きする。
  wasm の `build_rt_force`（`src/wasm.rs:1468-`）は、`DATA_BASE` より下の値、8 の倍数でない値、線形メモリの大きさを超える値を素通りさせ、残りの `[ptr + 4]` が `TAG_THUNK` かを読む（`src/wasm.rs:1505-1535`）。
  wasm は `Scalar` の値だけで `Dup`、`Drop`、`Force` を省き（`src/wasm.rs:5153-5168`、`5463-5470`）、`Float64` と `Unknown` の値はこれらを通る。
- native の `__mimoid_dup` と `__mimoid_drop`（`src/native/aarch64.rs:956-1003`、`src/native/x86_64.rs:927-`）は、符号つきで比べて `0xFFF` 以下の値と、8 の倍数でない値を素通りさせる。
  ヒープの範囲 `[HEAP_MIN, HEAP_MAX]` は、サンクか可変のセルを使うプログラムでだけ確かめる。
  この範囲は確保のたびに最小と最大を広げるだけで（`src/native/aarch64.rs:2081-2100`）、mmap した区画のあいだの、割り当てていないアドレスも含む。
  範囲の中で割り当てていないアドレスの整数を読むと、SIGBUS で落ちる。
- 型の分からない位置で取り違えを避けている前例が二つある。
  `ExactInt` は `SmallInt` として、最下位ビットが 1 の 63 ビットの即値 `(n << 1) | 1` か、最下位ビットが 0 の `TAG_BIGINT` のヒープの値で表す（`docs/specifications.md:65`）。
  `HostOpaque` は、24 バイトの `TAG_HOST_OPAQUE` に箱入れする。
  [ADR 0018](0018-host-effects-metering-and-embed-abi.md) は、箱入れの理由を、`Unknown` の多相のコンテナに置いた `u64` のハンドルをヒープポインタと誤認しないためとしている。

### 型の情報の出どころ

- `CoreExpr`（`src/mcore.rs:103-208`）は型の注釈を持たない。
  型を持つのは、`CoreFunc` の `param_types` と `ret_type`、構築子ごとの `CtorInfo.field_types`、HostCall の宣言だけである。
  Case の選択肢（`CoreAlt`、`src/mcore.rs:218-223`）は構築子のタグで分け、数のパターンを持たない。
- mSSA は、仮引数の型を `param_types` から、Case の欄の型を `field_types` から取る（`src/mssa.rs:560-584`、`906-913`）。
  `Force` の結果は、引数が `Scalar` のときは `Scalar`、ほかは結果の仮想レジスタに付けた初期の型で、それが無ければ `Unknown` である（`src/mssa.rs:4976-4986`）。
  `RefGet` と `ArrayGet` の結果は `Unknown` である（`src/mssa.rs:1146`）。
  違う型が合流すると `Unknown` になる（`join_val_type`、`src/mssa.rs:4808-4820`）。
- 言語のフロントエンドが共通に使う `simple_fn` と `into_frontend_ctors` は、`param_types`、`ret_type`、`field_types` をすべて `Unknown` にする（`languages/common/src/ir.rs:95`、`358-359`）。
  fsharp、idris2、scala3、koka、ocaml は `simple_fn` を使い、`Scalar` と `Float64` を自分で書いていない。
  そのため、これらの言語では多くの整数が `Unknown` の位置を通る。
- ランタイムの組み込みも、生の整数を `Unknown` の欄に書く。
  wasm の `$rt_list_range` は、`Cons` の頭（`Unknown` の欄）に生の整数を書く（`src/wasm.rs:4130-4168`）。

### 再現

次の結果は、`languages/ocaml` と `languages/haskell` をビルドして、この Mac（aarch64）で動かしたものである。
Haskell の行は、生の値を通していた `5d2b534` の下ろしで動かした。

| プログラム | ターゲット | 結果 | 正しい値 |
| --- | --- | --- | --- |
| Haskell `sum (map (*8) [10000..10400 :: Int])` | wasm | `2486408` | `32721600` |
| 同じもの | native | `32721600` | `32721600` |
| Haskell `sum (map (\x -> x * 8 + k) [1..100])`、`k` は 2^32 と 2^35 | native | 終了状態 138（SIGBUS） | 計算した和 |
| 同じもので `k` は 2^39 と 2^40 | native | 正しい値 | 計算した和 |
| OCaml `let r = ref (n * 8 + 2^35) in !r - !r` を 1000 回 | native | 終了状態 138（SIGBUS） | `1000` |
| 同じもので 2^35 を 2^39 にしたもの | native | `1000` | `1000` |

OCaml の例が落ちるのは、`__mimoid_ref_get` が読んだ値を `Dup` するためである（`src/native/aarch64.rs:1863-1879`）。
[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の作業は、この問題を避けるために、`c5af2b2` で Haskell の `Int`、`Double`、`Char` を 1 欄の構築子に箱入れした（`languages/haskell/src/lower.rs:259-281`）。

## 実装すること

### 生の位置と一様な位置

値を置く位置を、生の位置と一様な位置の二つに分ける。
生の位置は、型が `Scalar` か `Float64` と決まっている位置である。
宣言した `param_types`、`ret_type`、`field_types`、HostCall と組み込みの引数と戻り値の型が `Scalar` か `Float64` の位置と、mSSA が `Scalar` か `Float64` と推論した仮想レジスタがこれにあたる。
生の位置には、今と同じく生の 64 ビット値を置く。

ほかの位置は、すべて一様な位置である。
一様な位置は次のとおりである。

- `Unknown`、`HeapPtr`、`SmallInt`、`HostOpaque` の仮想レジスタ
- 宣言した型が `Scalar` でも `Float64` でもない、構築子の欄、仮引数、戻り値、組み込みの引数と戻り値
- サンクの結果
- クロージャの引数と戻り値と、クロージャが捕まえた値
- 参照の中身と、配列の要素
- 例外の値

一様な位置には、ポインタか、印を付けた即値だけを置く。
整数は、63 ビットに収まれば `(n << 1) | 1` の即値にし、収まらなければ新しい `TAG_BOXED_I64` のヒープの値に入れる。
浮動小数点数は、新しい `TAG_BOXED_F64` のヒープの値に入れる。
どちらのヒープの値も、`TAG_HOST_OPAQUE` と同じく 24 バイトで、`ptr_mask` は 0、オフセット 16 に生の 64 ビット値を持つ。
`Char` や `Bool` のように `Scalar` で表す値も、一様な位置では整数と同じく印を付ける。
`SmallInt` と `HostOpaque` は、今の表現がこの決まりをすでに満たすので、変えない。

整数の即値の印は、`SmallInt` の即値の印と同じ形にする。
ただし、収まらない値の扱いが違う。
`SmallInt` は収まらない値を多倍長の `TAG_BIGINT` に入れ、一様な整数は 64 ビットで折り返す値を `TAG_BOXED_I64` に入れる。
どちらとして読むかは、値を受け取る演算の型で決まる。

### 箱入れと箱出しを挿入する

箱入れと箱出しは、mSSA の値種別の推論の後に、mSSA の上で挿入する。
MCore とそのバイナリの形式は変えない。
挿入の規則は、生の値を一様な位置に渡すときに箱入れ（`BoxInt` か `BoxF64`）を、一様な値を生の位置に渡すときに箱出し（`UnboxInt` か `UnboxF64`）を挿入する、の一つである。
規則が当てはまる受け渡しは、次のとおりである。

- 構築子の構築（`MakeCon`）と、欄の後からの書き込み（`StoreField`）
- サンクの結果の書き込み
- 関数の呼び出し（直接の呼び出し、末尾呼び出し）の引数と戻り値
- クロージャの呼び出し（`ApplyClosure`、`TailApplyClosure`）の引数と戻り値と、クロージャの作成での捕獲
- `RefNew`、`RefSet`、`ArrayNew` の初期値、`ArraySet`、`RefGet`、`ArrayGet`
- 例外の送出と受け取り
- 組み込みの関数と HostCall の引数と戻り値
- 整数と浮動小数点数の演算（`PrimOp`）の引数
- 分岐（`If` と `While`）の条件
- ブロックの合流と `Select`。
  `Unknown` になる合流では、生の入力に対してだけ、入る辺の上で箱入れする。

`Scalar` か `Float64` の仮引数か戻り値を持つ名前のある関数を、クロージャとして作るときは、包みの関数を作る。
包みの関数は、一様な引数を箱出しして元の関数を呼び、生の戻り値を箱入れして返す。
トランポリンの引数パック（`TAG_TRAMP_PACK`）とバウンスのクロージャは、呼ばれる関数の仮引数の表現のまま値を運び、箱入れも箱出しもしない。
パックの中身は、作った側から呼ばれる側へ持ち主ごと移るからである。

ランタイムの組み込みが一様な位置に書く値も、一様な表現にする。
`$rt_list_range` が `Cons` の頭に書く整数と、配列の初期値がこれにあたる。
一様な値を受け取る組み込みの関数（等しさの比較、文字列への変換など）は、即値と `TAG_BOXED_I64` と `TAG_BOXED_F64` を受け取れるようにする。

`UnboxInt` は、最下位ビットが 1 なら 1 ビットの算術右シフトを、0 なら `TAG_BOXED_I64` のオフセット 16 の読み出しを行う。
`BoxInt` は、`(n << 1) >> 1 == n` のときに即値を作り、そうでなければ `TAG_BOXED_I64` を確保する。
`UnboxF64` と `BoxF64` は、`TAG_BOXED_F64` のオフセット 16 を読み書きする。

### ポインタかどうかの判定

`Dup`、`Drop`、`DropReuse`、`Force` とランタイムの再帰的な解放は、値がポインタかどうかを次の条件で決める。

- 8 の倍数でない値は即値である。
  印を付けた即値は最下位ビットが 1 なので、ここで除かれる。
  この検査は、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) と [ADR 0018](0018-host-effects-metering-and-embed-abi.md) が決めたとおりに残す。
- 下限より下の値は即値である。
  下限と比べ方は、関数ごとに今と同じにする。
  native の `__mimoid_dup`、`__mimoid_drop`、`__mimoid_force` は符号つきで `0xFFF` 以下を、wasm の `rc_adjust` は符号なしで `heap_init + 8` 未満を、wasm の `force` は符号なしで `DATA_BASE` 未満を即値とする。
- wasm では、2^32 以上の値を即値とする。
- 残りは、ポインタである。

native の `[HEAP_MIN, HEAP_MAX]` の範囲の検査と、wasm の `$heap_ptr` と線形メモリの大きさとの比較と、確保の目印（`MIMO`）の検査は、ポインタかどうかの判定から外す。
一様な位置には印の無い整数が来ないので、これらは要らない。
`__mimoid_is_string` など、ほかの目的での範囲の使用は変えない。

生の位置の値には、`Dup`、`Drop`、`Force` を出さない。
wasm でも、`Scalar` に加えて `Float64` の値でこれらを省く。
[ADR 0020](0020-float64-bitwise-and-string-primops.md) は `Float64` を参照カウントの対象外と決めており、wasm の実装をこれに合わせる。

構築子の `Unknown` の欄にも `ptr_mask` のビットを立てる。
一様な値なら、即値は判定で素通りし、箱とポインタは再帰的な解放で辿られる。
サンクの評価後の `ptr_mask` は、常に `2` にする。
評価後の値は一様な位置に置くので、即値なら判定で素通りする。

### 埋め込みの ABI

[ADR 0018](0018-host-effects-metering-and-embed-abi.md) と [ADR 0050](0050-call-haskell-functions-from-a-host-with-byte-strings.md) の公開の関数の境界で、型が `Scalar` と `Float64` の引数と戻り値は、生の値のまま受け渡す。
型が `Unknown` の引数と戻り値は、一様な表現のまま受け渡す。
ホストが `Unknown` の位置に整数を渡すときは、印を付けた即値か、mimoid から受け取った値を渡す。
ホストに公開した `__mimoid_dup` と `__mimoid_drop` は、上の判定に従う。

### 仕様書と前の ADR

`docs/specifications.md` に、生の位置と一様な位置、二つの新しいタグ、箱入れと箱出しの規則、ポインタかどうかの判定を書く。
この ADR は、前の ADR の次の部分を置き換える。
それぞれの ADR のステータスの行に、置き換えた部分を記録する。

- [ADR 0019](0019-general-letrec-and-updatable-thunks.md) の「ネイティブおよび Wasm でのポインタ範囲安全とブラックホール停止」のうち、範囲の検査で整数の誤読みを防ぐ決定
- [ADR 0019](0019-general-letrec-and-updatable-thunks.md) の `TAG_THUNK` のレイアウトのうち、評価後の `ptr_mask` を結果の型で決める決定
- [ADR 0019](0019-general-letrec-and-updatable-thunks.md) の I6 のうち、整数を `Unknown` 経由で `Force` してもクラッシュしないという部分と、境界の表の該当する行のうち即値整数の場合。
  非サンクの `MakeCon` と `TAG_CLOSURE` の場合は残す。
  この部分は、この ADR の I1 が受け持つ。
- [ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md) の I2 のうち、一般の構築子の `ptr_mask` は `HeapPtr` の欄だけにビットを立てるという部分。
  トランポリンの三つのタグの `ptr_mask` が 0 であることは残す。

既存のテストのうち、ホストから `Unknown` の仮引数に印の無い整数を渡すもの（`tests/general_letrec_and_thunks_adr0019.rs` の `adr0019_i6_i7_force_integers_safety_and_empty_deps`）は、印を付けた即値を渡すように直し、名前をこの ADR の番号に付け直す。

## 実装しないこと

- 関数の特殊化と、呼び出し元から仮引数の型を推論すること。
  多相の関数の中の整数は、一様な表現のまま残る。
  性能を取り戻すために、後で別の ADR で扱う。
- MCore への型の注釈の追加。
  フロントエンドが `param_types`、`ret_type`、`field_types` に型を書けば、その位置は生のままになる。
  フロントエンドがこれらを書くようにする変更は、各言語の ADR で扱う。
- 整数の算術の意味の変更。
  生の位置の整数は 64 ビットのままで、63 ビットにしない。
- Haskell のフロントエンドが `c5af2b2` で入れた `Int`、`Double`、`Char` の箱入れを外すこと。
  この ADR の実装の後に、[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の実装で外す。
- NaN-boxing。
  浮動小数点数のビット列には、8 の倍数でポインタの範囲に入るものがあるので、印だけでは見分けられない。

## 型とデータ構造

```rust
// src/mssa.rs
enum SsaInst {
    // ...
    BoxInt { dst: VReg, src: VReg },   // Scalar から一様へ
    BoxF64 { dst: VReg, src: VReg },   // Float64 から一様へ
    UnboxInt { dst: VReg, src: VReg }, // 一様から Scalar へ
    UnboxF64 { dst: VReg, src: VReg }, // 一様から Float64 へ
}
```

```text
TAG_BOXED_I64 = 0x4249_3634 ("BI64")
TAG_BOXED_F64 = 0x4246_3634 ("BF64")
レイアウト: [0: rc (i32), 4: tag (u32), 8: 1 (u32), 12: ptr_mask = 0 (u32), 16: 生の 64 ビット値]
```

`BoxInt` と `BoxF64` の結果は `Unknown`、`UnboxInt` の結果は `Scalar`、`UnboxF64` の結果は `Float64` とする。
`trace_in_ptr_mask` は `Unknown` も真にする。

## 不変条件

- `I1`: 64 ビットの整数を、「生の位置と一様な位置」の節に挙げた一様な位置のどれかに通して読み戻した値は、wasm と native のどちらでも、元の値と等しい。
- `I2`: 浮動小数点数を一様な位置に通して読み戻した値は、ビット列が元の値と等しい。
- `I3`: 箱入れと箱出しを挿入した後のどの段の mSSA でも、一様な位置に `Scalar` か `Float64` の仮想レジスタが渡ることはなく、生の位置に `Scalar` でも `Float64` でもない仮想レジスタが渡ることもない。
- `I4`: 関数の仮引数と戻り値と構築子の欄の型をすべて `Scalar` か `Float64` と宣言し、クロージャ、サンク、参照、配列、例外を使わないプログラムの mSSA には、`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64` が無い。
- `I5`: MCore のバイナリの形式と、埋め込みの ABI の `Scalar` と `Float64` の位置の表現は変わらない。
- `I6`: Emet と 6 つの言語の既存の e2e の出力は、`adr0019_i6_i7` を直したことのほかは変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 整数 `0`、`1`、`-1` | 同じ値 | I1 |
| 整数 `2^62 - 1` と `-2^62`（即値に収まる端） | 同じ値 | I1 |
| 整数 `2^62` と `-2^62 - 1`（即値からあふれる最初の値） | 同じ値 | I1 |
| 整数 `2^63 - 1` と `-2^63` | 同じ値 | I1 |
| 整数 `4096`、`2^32`、`2^35 + 8`、`2^39`、`2^50` | 同じ値、SIGBUS で落ちない | I1 |
| wasm のヒープの範囲の 8 の倍数（`80256` など、`map (*8) [10000..10040]` の値） | 同じ値 | I1 |
| `Unknown` の値を条件にした `If`（偽と真） | それぞれの分岐に進む | I1 |
| 浮動小数点数 `0.0`、`-0.0`、`+Inf`、ペイロード付きの NaN | ビット列が同じ | I2 |
| ビット列が 8 の倍数でヒープの範囲に入る非正規化数（ビット列 `0x0000_0000_0001_3980`）を、生の位置と一様な位置に置く | ビット列が同じ、rc を壊さない | I2 |
| `Scalar` の仮引数を持つ名前のある関数をクロージャにして呼ぶ | 直接呼んだときと同じ値 | I1, I3 |
| I4 の条件を満たすプログラム | 箱入れと箱出しの命令が無い | I4 |
| Emet の e2e と `languages/` の 6 つの言語の e2e | 前と同じ出力 | I6 |

## 受けいれ条件

- `A1`: 調査の表の OCaml の `ref` のプログラム（2^35 の版）が、native で `1000` を出して終了状態 0 で終わる。
- `A2`: Scala の `Long.MaxValue`、`Long.MinValue`、`2^35 + 8` を `List` に入れて取り出した値と、`Map` の値に入れて取り出した値が、wasm と native で元の値と等しい。
  同じことを、Haskell、F#、OCaml、Idris2、Koka と Emet でも、それぞれの言語の 64 ビットの整数の型（OCaml は `Int64`）で確かめる。
- `A3`: `sh scripts/run-benchmarks.sh` の 6 つのワークロード（`sum_loop`、`licm_loop`、`tree_fbip`、`non_tail`、`lazy_unused`、`list_fbip`）の実行時間を、wasm（Node.js）とホストの native で、それぞれ 5 回測った中央値が、同じマシンで測った `main` の中央値の 1.10 倍以下である。
  超えたときは実装を止め、この ADR に戻る。

## テスト設計

- テストを先に書き、`main` で I1、I2、A1、A2 のテストが失敗することを確かめてから実装する。
- I1 と I2 は、MCore を直接組む core のテストで確かめる。
  境界の表の各値を、一様な位置の各種類に通し、wasm と、CI で実行できる native のターゲットで動かして比べる。
  テストの名前は `adr0053_i1_...`、`adr0053_i2_...` とする。
- I3 は、mSSA の検証の関数を足し、テストのビルドで、箱入れと箱出しの挿入の後の各段で呼ぶ。
  「箱入れと箱出しを挿入する」の節の受け渡しのそれぞれについて、渡す値と受ける位置の表現が合うかを調べ、合わなければ失敗にする。
- I4 は、I4 の条件を満たす MCore を mSSA に下ろし、四つの命令が無いことを確かめる。
- I5 と I6 は、既存のバイナリの MCore のテスト、埋め込みの ABI のテスト、Emet と 6 つの言語の e2e がそのまま通ることで確かめる。
- A1 と A2 は、各言語の e2e に `adr0053_a1_...`、`adr0053_a2_...` のテストとして足す。
- A3 は、実装の前に `main` で、実装の後にブランチで測り、`docs/benchmarks/` に記録する。
- 実装の前に、フロントエンドが整数の比較（`PrimOp::Eq` など）を整数でない値の比較に使っていないかを、`languages/` と `src/mcore.rs` で調べる。
  使っていれば、箱出しを入れる前にこの ADR に戻る。

## トレードオフ

- 型の分からない位置を通る整数は、箱入れと箱出しのたびにシフトと分岐が増える。
  `simple_fn` を使う言語では、多くの関数の仮引数と戻り値が `Unknown` なので、ここが遅くなる可能性がある（推測）。
  A3 でこれを測る。
- 浮動小数点数と、63 ビットに収まらない整数は、一様な位置を通るたびに 24 バイトを確保する。
  浮動小数点数を多相のコンテナに多く入れるプログラムは、確保が増える。
- 整数に印を付けて 63 ビットにする案（OCaml の表現）は、箱入れが要らず速いが、Scala、Haskell、F# の 64 ビットの整数の意味を変えるので採らない。
- MCore に型の注釈を足すだけの案は、多相の関数の中に `Unknown` が残り、取り違えを防げないので、単独では採らない。
- 各言語のフロントエンドで箱入れする案（[ADR 0049](0049-haskell-base-library-for-peg-runtime.md) の作業の回避策）は、core を変えずに済む。
  しかし、言語ごとに同じ仕組みを書くことになり、OCaml の `ref` のような既存の不具合も残るので採らない。
- 整数の比較（`PrimOp::Eq` など）の引数を箱出しするので、これをポインタの同一性の比較に使うフロントエンドがあれば壊れる。
  テスト設計の調べで確かめる。
- ホストが `Unknown` の位置に印の無い整数を渡す使い方は、この ADR から使えない。

## 参考文献

- Xavier Leroy, "The ZINC experiment: an economical implementation of the ML language", INRIA Technical Report 117, 1990. 整数に印を付ける一様な表現。
- Simon Peyton Jones and John Launchbury, "Unboxed values as first class citizens in a non-strict functional language", FPCA 1991. 生の値と箱に入れた値の区別。
