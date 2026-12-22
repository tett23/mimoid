# ADR 0067: 一様な値の比較は中身のビット列で行い、ExactInt の表現操作を SmallInt に揃える

Status: superseded [{"part":"正確な計算で、コード生成器が `__mimoid_exact_*` を呼ぶこと（表現と `ExactIsSmall` などの三つの命令は変えない）","by":["docs/adr/0185-remove-the-4096-bit-limit-of-exact-integers.md"],"kind":"replace"}]

## 文脈

[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) は、型の分からない位置（一様な位置）の値を、ポインタか印を付けた即値で表すと決めた。
その「箱入れと箱出しを挿入する」の節は、生の値を一様な位置へ渡すときに `BoxInt` か `BoxF64` を挿入し、一様な値を `PrimOp` などの生の位置へ渡すときに `UnboxInt` か `UnboxF64` を挿入すると定めた。
ところが、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の実装着手前の調査と、[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) の実装後のコード確認によって、この規則には二つの仕様衝突があることが分かった。

第一の衝突は、整数の比較演算（`PrimOp::Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge`、`ULt`、`ULe`、`UGt`、`UGe`）に関するものである。
Emet と 6 つの言語のフロントエンドは、利用者が書いた `==` や `<` を、オペランドが浮動小数点数と分かるとき以外は型を見ずに `PrimOp::Eq` などに下ろすため、ポインタや文字列や `null` や多相値も整数の比較演算に渡る。
これらに `UnboxInt` を挿入すると、ポインタを `TAG_BOXED_I64` と誤認してオフセット 16 を読み、今はポインタのアドレス比較として動いている結果が壊れるほか、欄の無い構築子など 16 バイトの確保領域では領域外を読む。

第二の衝突は、[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) が導入した Koka の `ExactInt` に関するものである。
Koka のフロントエンドは `ExactInt`（即値 `(n << 1) | 1` または `TAG_BIGINT` ヒープポインタ）を `ValType::Unknown` の仮引数、戻り値、構築子の欄に通し、その値に対して直接 `PrimOp::BitAnd`、`PrimOp::AShr`、`PrimOp::Eq` でタグ検査や展開を行うほか、63 ビットに収まるリテラルと高速パスの結果を `ValType::Scalar` として生成する。
このまま [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) を適用すると、`Unknown` 境界での `BoxInt` による二重タグ付け、`BitAnd` と `AShr` の前の `UnboxInt` による `SmallInt` の二重シフトと `TAG_BIGINT` の誤読、および `Eq` での `DecodeBits` による定数比較の破綻が起きる。

この ADR は、通常の整数の比較演算に `DecodeBits` を導入して比較の意味を保つことと、`ExactInt` のリテラルと表現操作を `ValType::SmallInt` の型規律に揃えることで両方の衝突を解消し、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の該当箇所を置き換える。

## 調査した事項

ワークスペースの `d6c9a7a` で、各フロントエンド、`src/mcore.rs`、`src/mssa.rs`、`src/builtins.rs`、`src/frontend_ir.rs`、およびコード生成器を直接確認した。

### 整数の比較演算に一様な値が渡る箇所

- OCaml のフロントエンドは、`=`、`==`、`<>`、`!=`、`<`、`<=`、`>`、`>=` を、どちらかが浮動小数点数でなければ `PrimOp::Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge` に下ろす（`languages/ocaml/src/lower.rs:1269-1284`）。
  OCaml の `==` は、すべての型で使える物理的な等しさ（ポインタの同一性）である。
- Scala 3、Koka、Haskell、Idris 2、F# のフロントエンドも同じ形で比較を下ろす（`languages/scala3/src/lower.rs:3166-3185`、`languages/koka/src/lower.rs:2674-2694`、`languages/haskell/src/lower.rs:1067-1086`、`languages/idris2/src/lower.rs:1587-1607`、`languages/fsharp/src/lower.rs:1437-1452`）。
  Scala 3 の文字列どうしの `==` も `PrimOp::Eq` になり、`null` は `int(0)` に下ろされる（`languages/scala3/src/lower.rs:3206-3208`）。
  Emet も `==` などの比較や `Pat::Num` と `Pat::Char` と真偽値のパターンで `PrimOp::Eq` などを使う（`src/emet/lower.rs:1100-1159`、`1383-1388`）。
- Haskell と Idris 2 の組み込みの Map は、多相のキーを `PrimOp::Lt` と `PrimOp::Gt` で比べる（`languages/haskell/src/lower.rs:4072-4086`、`languages/idris2/src/lower.rs:3096`、`3108`）。
- 共通のパターンコンパイラは、`Pat::Int` と `Pat::Bool` を `PrimOp::Eq` に、文字列パターン `Pat::Str` を `PrimOp::StrEq` に下ろす（`languages/common/src/ast_kit.rs:290-303`）。
  `src/mcore.rs:6348-6358` も、効果ハンドラの操作番号の比較に `PrimOp::Eq` を使う。
- 欄の無い構築子（フィールド数 0）もヒープに確保されるが、確保サイズは `16` バイトであり、オフセット 4 にタグを持つもののオフセット 16 を持たない（`src/mssa.rs:1770-1794`、`src/wasm.rs:5071-5085`）。
  静的データとヒープのポインタはすべてオフセット 4 にタグを持つ（`src/wasm.rs:494-550`、`src/native/mod.rs:910-960`）。

### Koka の `ExactInt` とビット演算の衝突

- Koka のフロントエンドは、組み込み置換、`extern` ラッパー、トップレベル関数、ローカル関数、カリー化ラッパー、ラムダのすべてを `simple_fn`（`languages/common/src/ir.rs:358-375`）で生成し、`param_types` と `ret_type` をすべて `ValType::Unknown` にする（`languages/koka/src/lower.rs:893`、`971`、`1130`、`1318`、`2252`、`2617`）。
  構築子の欄（`languages/common/src/ir.rs:95`）および `RefGet` と `ArrayGet` の結果（`src/mssa.rs:4869`、`4920`）も `ValType::Unknown` である。
- `lower_koka_literal` は Koka の `int` リテラルを `exact::lit` と `exact::lit_words` に下ろす（`languages/koka/src/lower.rs:2717-2725`）。
  `exact::lit`（`languages/koka/src/exact.rs:25-37`）は、63 ビットに収まる整数に `FrontendExpr::IntLit(((v as i64) << 1) | 1)` を、収まらない整数に `FrontendExpr::BigIntLit` を返す。
  mSSA の型推論は `IntLit` を `ValType::Scalar` に、`BigIntLit` を `ValType::SmallInt` に推論する（`src/mssa.rs:1129-1133`、`4962-4964`）。
  そのため、63 ビットに収まるリテラルが `Unknown` の仮引数や構築子の欄へ渡ると、`Scalar` から一様な位置への引き渡しとみなされ、`BoxInt` で二重に印を付けられる。
- `languages/koka/src/exact.rs:69-84` の `is_small`、`both_small`、`raw` と、`languages/koka/src/exact.rs:421` の `is_odd` の小整数分岐は、`Unknown` の位置を通ってきた `ExactInt` に対して直接 `PrimOp::BitAnd` と `PrimOp::AShr` を使う。
  ここに `UnboxInt` を挿入すると、即値 `(n << 1) | 1` は `n` へシフトされてから `BitAnd` や `AShr` に渡るため、`is_small` は偶数で偽になり、`raw` は二重シフトになる。
  また、`TAG_BIGINT` ポインタ（最下位ビット 0）には `UnboxInt` が `TAG_BOXED_I64` の読み出しを行い、多倍長表現の第 0 ワード（オフセット 16、`src/wasm_embed.rs:895`）を誤読する。
- 一方、OCaml（`land` と `asr`、`languages/ocaml/src/lower.rs:1374`、`1411`）、Haskell（`.&.` と `shiftR`、`languages/haskell/src/lower.rs:1062`、`1066`）、Idris 2（`.&.` と `shiftR`、`languages/idris2/src/lower.rs:1582`、`1586`）、Scala 3（`&` と `>>`、`languages/scala3/src/lower.rs:3187`、`3191`）、および Koka の `std/num/int64` と `std/num/int32`（`languages/koka/src/externs.rs:1278`、`1285`、`1290`）は、生の 64 ビット整数のビット演算として `PrimOp::BitAnd` と `PrimOp::AShr` を使うため、これらが `Unknown` を通った場合は `UnboxInt` が必須である。
- `languages/koka/src/exact.rs:87-89` の `tag_fit` は `BitOr(Shl(n, 1), 1)` を返し、`src/mssa.rs:4926-4946` により結果型は `ValType::Scalar` となる。
  そのため、`add_sub`（`languages/koka/src/exact.rs:145-152`）と `mul`（`languages/koka/src/exact.rs:162-173`）で `ex`（`ValType::SmallInt`）と合流すると、`join_val_type(Scalar, SmallInt)`（`src/mssa.rs:4808-4820`）が `ValType::Unknown` を返し、入る辺の上で `Scalar` 側に `BoxInt` が挿入される。
- `languages/koka/src/exact.rs:205-208` の `is_zero` は `p2(P::Eq, x, int(1))` を使う。
  `languages/koka/src/lower.rs:2549-2556` のパターンも `IntLit(n)` を `Pat::Int(*n)`（64 ビット超は `Pat::Wild`）にし、`Eq(var(sv), int(*n))` に下ろす。
  `x` や `sv` が `Unknown` のときに `DecodeBits` が挿入されると、左辺だけが `>> 1` され、右辺の `Scalar` 定数と一致しなくなる。
- `languages/koka/src/fshow.rs:211` の `BitAnd(var(m), 1)` は `exact::tag` の前の 64 ビット仮数部 `m`（`Scalar`）に対する演算である。

### `SmallInt` の型判定と投機実行パス

- `languages/koka/src/exact.rs:59-67` の `exact` と `ex` は、`Add(x, big0())` で結果を `ValType::SmallInt` にし、そのうえで `Add`、`Sub`、`Mul`、`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge` を呼ぶ。
  コード生成器は、`lhs`、`rhs`、`dst`（単項 `Neg` では `arg` と `dst`）のいずれかが `ValType::SmallInt` のとき `is_exact` として `__mimoid_exact_*` を呼ぶ（`src/wasm.rs:4607-4608`、`4869-4883`、`src/native/aarch64.rs:3741-3742`、`src/native/x86_64.rs:3530-3531`、`3696-3710`、`src/native/mod.rs:40-43`、`71-73`）。
  また、既存テスト `tests/host_effects_metering_and_embed_abi_adr0018.rs:1252-1299` は、`Cons` の欄（`ValType::Unknown`）から取り出した値を `BigIntLit` と `PrimOp::Eq` で比べる。
  そのため、`is_exact` と判定される演算では、`Unknown` の引数に `UnboxInt` も `DecodeBits` も挿入してはならない。
- `src/mssa.rs:2186-2261` の `if_convert_diamonds` は、箱入れと箱出しの挿入前に、2 命令以下の純粋な `BinOp` と `UnOp` の分岐を分岐前へ移して `Select` に変える。
  そのため、`is_small` の分岐の内側に `UnboxInt` を伴う命令を置くと、`TAG_BIGINT` に対しても投機的に `UnboxInt` が実行される危険がある。
- `BigIntLit` は、値が 63 ビットに収まれば Wasm でもネイティブでも静的データ（`.rodata`）を確保せず即値 `(n << 1) | 1` を生成する（`src/wasm.rs:507-528`、`1128-1147`、`src/native/mod.rs:871-890`、`924-945`）。
- `src/frontend_ir.rs:2306-2439` の `PrimOp` タグは `0..=58` まで使われており、`src/frontend_ir.rs:1294-1319` と `2128-2142` が `MCORE_IR_SCHEMA_VERSION_V2` のフラグを制御する。

## 実装すること

### 通常の比較演算への `DecodeBits` の挿入

`SmallInt` 演算ではない整数の比較演算（`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge`、`ULt`、`ULe`、`UGt`、`UGe`）に一様な位置の値（`Unknown`、`HeapPtr`、`SmallInt`、`HostOpaque`）が渡るときは、`UnboxInt` と `UnboxF64` を挿入せず、新しい mSSA 命令 `DecodeBits { dst, src }` を挿入する。
生の位置の値（`Scalar` と `Float64`）が渡るときは、これまでどおりそのまま比べる。
`DecodeBits` の結果の型は `Scalar` とし、次の規則で 64 ビットのビット列へ戻す。

- 印を付けた即値（最下位ビットが 1）は、1 ビットの算術右シフトで整数に戻す。
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の「ポインタかどうかの判定」と同じ基準でポインタと判定される値（8 の倍数、native では符号つきで `0xFFF` 超、wasm では符号なしで `heap_init + 8` 以上かつ `2^32` 未満）のうち、ヘッダタグ（オフセット 4）が `TAG_BOXED_I64` か `TAG_BOXED_F64` の値は、オフセット 16 の生の 64 ビット値を読み出して返す。
- その他の値（別のタグを持つポインタ、および下限より下の値）は、ビット列をそのまま返す。

`TAG_BOXED_I64` と `TAG_BOXED_F64` は常にヒープに動的確保されるため、下限とタグの検査を先に行うことで、16 バイトの構築子や `TAG_BIGINT` などのオフセット 16 を誤読しない。
これにより、一様な位置にある整数同士、浮動小数点数同士、ポインタ同士、および生の位置の値との比較が、すべて [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の前と同じ意味になる。

### `SmallInt` 演算の境界規則

`UnOp(Neg)`、および `BinOp` の `Add`、`Sub`、`Mul`、`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge` のうち、`arg`、`lhs`、`rhs`、`dst` のいずれかが `ValType::SmallInt` であるもの（および `ret_type == ValType::SmallInt` の `UnOp(Neg)`）は、`SmallInt` 演算とする。
`SmallInt` 演算の引数は一様な位置（`SmallInt` または `Unknown`）の受け渡しとみなし、`BoxInt`、`BoxF64`、`UnboxInt`、`UnboxF64`、`DecodeBits` のいずれも挿入しない。
`SmallInt` 演算に `Scalar` か `Float64` の仮想レジスタが直接渡ることは許さず、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の `I3` を拡張した mSSA 検証で拒否する。

### `ExactInt` の表現プリミティブとリテラルの統一

`mcore-ir v2` の `PrimOp` に、タグ `59` から `61` として `ExactIsSmall`、`ExactSmallVal`、`ExactFromSmall` を追加する。
`src/frontend_ir.rs` は、これらのいずれかを含む式でも `MCORE_BIN_FLAG_BIGINT_LITS` を立ててスキーマ版 `2` として書き出し、既存のタグ `0..=58` の符号化は変えない。

| 命令 | 引数の位置と型 | 結果の型 | 振る舞い |
| --- | --- | --- | --- |
| `ExactIsSmall` | 一様（`SmallInt` または `Unknown`） | `Scalar` | `(arg & 1) != 0` の真偽値を返す |
| `ExactSmallVal` | 一様（`SmallInt` または `Unknown`） | `Scalar` | `arg >> 1`（1 ビットの算術右シフト）を返す |
| `ExactFromSmall` | 生（`Scalar`） | `SmallInt` | `(arg << 1) | 1` を返す |

`ExactIsSmall` と `ExactSmallVal` の引数には `UnboxInt`、`UnboxF64`、`DecodeBits` を挿入しない。
`ExactSmallVal` はメモリアクセスを伴わない純粋なシフト命令であるため、`if_convert_diamonds` や `licm_ssa` で投機実行されても `TAG_BIGINT` に対して安全である。
`ExactFromSmall` の引数は生の位置であるため、`Unknown` などの一様な値が渡れば `UnboxInt` が入り、結果は `ValType::SmallInt` となるため、`if_else` での合流や `Unknown` への引き渡しで `BoxInt` が入らない。

Koka のフロントエンド（`languages/koka/src/exact.rs` と `languages/koka/src/lower.rs`）と共通のパターンコンパイラ（`languages/common/src/ast_kit.rs`）は次のように直す。

- `exact::lit` は 63 ビットに収まる値でも `FrontendExpr::BigIntLit` を返し、すべての Koka `int` リテラルの型を `ValType::SmallInt` に揃える。
- `exact::is_small` は `ExactIsSmall`、`exact::both_small` は `BitAnd(ExactIsSmall(x), ExactIsSmall(y))`、`exact::raw` は `ExactSmallVal`、`exact::tag_fit` は `ExactFromSmall` に置き換える。
- `exact::is_zero` は `Fresh` を受け取り、`bind` のうえで `if_else(ExactIsSmall(var(x)), Eq(ExactSmallVal(var(x)), 0), false)` に置き換える。
- `exact::is_odd` の小整数分岐は `Ne(BitAnd(ExactSmallVal(var(x)), 1), 0)` に置き換える。
- `Pat` に `Pat::BigInt { neg: bool, words: Vec<u64> }` を追加し、`compile_single_pat` は `prim(PrimOp::Eq, vec![var(sv), FrontendExpr::BigIntLit { neg, words }])` を生成する。
- Koka の `lower_pattern` は `BigIntLit` を `Pat::BigInt` に下ろし、`CharLit` のパターンは引き続き `IntLit` と `Pat::Int` を使う。

### 前の ADR と仕様書の更新

この ADR は、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の以下の箇所を置き換える。

- 「箱入れと箱出しを挿入する」のうち、「MCore とそのバイナリの形式は変えない」と、`PrimOp` の引数へ一律に `UnboxInt` か `UnboxF64` を挿入する決定。
- 「型とデータ構造」への `DecodeBits` と `PrimOp` 3 種の追加。
- 「不変条件」の `I3`（`SmallInt` 演算および `ExactIsSmall` と `ExactSmallVal` を一様な入力位置として含め、通常比較に `DecodeBits` を用いる点）と `I5`（既存の `v1` および `v2` バイナリの互換性は保つが、`v2` に `PrimOp` タグ `59..=61` を追加する点）。
- 「テスト設計」の実装前調査による差し戻し条件と、「トレードオフ」の比較演算に関する記述。

採択時には [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) のステータスの行に `superseded-pending` で置き換えた部分を記録し、`docs/specifications.md` に `DecodeBits` と `SmallInt` 表現プリミティブの仕様を書く。

## 実装しないこと

- 文字列どうしの `==` と Map のキー比較を、ポインタアドレスの比較から構造的な比較へ変えること。
  これらは [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) より前からポインタ比較であり、各言語のフロントエンドの ADR で扱う。
- Koka のすべての関数の `param_types` と `ret_type` に `ValType::SmallInt` を宣言すること。
  多相関数や構築子では依然として `Unknown` を通るため単独では解決せず、型注釈の付与は [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) と同じく別の ADR で扱う。
- `ExactInt` の加算や乗算のインライン高速パスを Wasm やネイティブのコード生成器へ移すこと。
  3 つの表現プリミティブにより `exact.rs` の高速パスがそのまま保てるため、コード生成器に二重の実装を持たない。

## 型とデータ構造

```rust
// src/frontend_ir.rs および src/mcore.rs
pub enum PrimOp {
    // ... 既存のタグ 0..=58 ...
    ExactIsSmall,   // タグ 59 (v2): 一様 -> Scalar (bool)
    ExactSmallVal,  // タグ 60 (v2): 一様 -> Scalar (i64)
    ExactFromSmall, // タグ 61 (v2): Scalar -> SmallInt
}

// src/mssa.rs
enum SsaInst {
    // ...
    DecodeBits { dst: VReg, src: VReg }, // 一様から比較用の 64 ビット値 (Scalar) へ
}

// languages/common/src/ast_kit.rs
pub enum Pat {
    // ...
    BigInt { neg: bool, words: Vec<u64> },
}
```

## 不変条件

- `I1`: `SmallInt` 演算ではない整数の比較演算の結果は、オペランドが同じ整数値、同じ浮動小数点数のビット列、または同じオブジェクトへのポインタである限り、オペランドが生の位置にあるか一様な位置にあるかによらず同じである。
- `I2`: 二つのポインタの通常の `Eq` は同じオブジェクトを指すときだけ真であり、`DecodeBits` は `TAG_BOXED_I64` と `TAG_BOXED_F64` 以外のポインタおよび下限より下の値からオフセット 16 を読まない。
- `I3`: `SmallInt` 演算ではない整数の比較演算の引数には `UnboxInt` と `UnboxF64` を挿入せず、`SmallInt` 演算と `ExactIsSmall` と `ExactSmallVal` の引数には `UnboxInt`、`UnboxF64`、`DecodeBits` のいずれも挿入しない。
- `I4`: 箱入れと箱出しの挿入後のどの段の mSSA でも、一様な位置（`SmallInt` 演算と `ExactIsSmall` と `ExactSmallVal` の引数を含む）に `Scalar` か `Float64` の仮想レジスタが渡ることはなく、生の位置（`ExactFromSmall` の引数と `DecodeBits` で変換済みの比較演算の引数を含む）に `Scalar` でも `Float64` でもない仮想レジスタが渡ることもない。
- `I5`: Koka の `int` 値（63 ビットに収まる値と `TAG_BIGINT` の値の両方）を `Unknown` 位置の仮引数、戻り値、構築子の欄、可変セルに通した後に `exact.rs` の演算（四則、比較、`is-zero`、`is-odd`、パターンマッチ、`show`、配列添字の `untag`）へ渡した結果は、生の表現で計算した期待値と一致する。
- `I6`: 他 5 言語および Koka の `int64` で `Unknown` の位置を通った 64 ビット整数の `BitAnd` と `AShr` は、`UnboxInt` を通じて元の 64 ビット整数のビット演算と同じ結果を返す。
- `I7`: `PrimOp` タグ `0..=13` の `mcore-ir v1` およびタグ `14..=58` の `mcore-ir v2` の既存バイナリ入力は、変更前と同じく復号してコンパイルできる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 一様な位置の整数 `2^62` と生の位置の整数 `2^62` の `Eq` | 真 | I1 |
| 一様な位置の浮動小数点数 `1.5` と `1.5` の `Eq` | 真 | I1 |
| OCaml の `a == a` と `a == b`（中身が同じ別々のリスト） | `true` と `false` | I2 |
| 別々に作った欄の無い構築子（16 バイト）どうしの `Eq` | 偽（領域外を読まない） | I2 |
| 整数の通常比較と `SmallInt` 演算を含む mSSA | 禁止された箱出し命令が無い | I3, I4 |
| Koka で `Unknown` を通した `0`、`1`、`2`、`-2^62`、`2^62`、`2^64` の `add`、`is-zero`、`is-odd`、`match` | 各演算の正しい値 | I4, I5 |
| OCaml の `Unknown` 引数 `x`（値 `2^62` と `2`）に対する `x land 1` と `x asr 1` | `0` と `1` | I6 |
| `0..=58` のタグのみを使う既存の `v1` および `v2` の `MCOR` バイナリ | 正常に復号して実行できる | I7 |

## 受けいれ条件

- `A1`: [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) とこの ADR を合わせた実装で、Emet と 6 つの言語の既存の e2e テスト（[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md) のテストを含む）がすべて通る。
- `A2`: 境界の表の各行に対応するテスト（OCaml の `a == a` と `a == b`、欄の無い構築子、Koka の `Unknown` を通る `ExactInt` の各種演算とパターンマッチ、OCaml の `Unknown` を通る `land` と `asr`、および `v1`/`v2` バイナリ互換）が Wasm とホストのネイティブの両方で通る。
- `A3`: [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の `A3` のベンチマーク比較条件を、この ADR を合わせた実装で満たす。

## テスト設計

- `I1` から `I7` と `A2` のテストを先に書き、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) 単独の規則では失敗することを確かめてから実装する。
- `I1`、`I2`、`I7` は、MCore や `MCOR` バイナリを直接組むコアのテスト（名前は `adr0067_i1_...`、`adr0067_i2_...`、`adr0067_i7_...`）として Wasm とネイティブで確かめる。
- `I3` と `I4` は、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の `I3` が導入する mSSA 検証関数を拡張して確かめる。
- `I5` と `I6` と `A2` は、Koka と OCaml の e2e テストに `adr0067_i5_...`、`adr0067_i6_...`、`adr0067_a2_...` として追加する。
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の実装と同じブランチで実装し、`A3` は同じブランチで計測する。

## トレードオフ

- `DecodeBits` は一様な値の比較ごとに印とポインタとタグの検査を挟むため比較の命令数が増えるが、フロントエンドに比較の意味ごとの演算分けを強いる案は 6 つの言語すべての型推論改修を要するため採らない。
  性能への影響は [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の `A3` で合わせて計測する。
- `mcore-ir v2` に 3 つの `PrimOp` を追加するため、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md) の「MCore とそのバイナリ形式を変えない」という前提を一部緩める。
  Koka の仮引数と戻り値に `ValType::SmallInt` を宣言するだけの案は多相関数や構築子を通る `Unknown` 位置を救えず、また `PrimOp::BitAnd` と `AShr` から `UnboxInt` を外す案は他 5 言語の 64 ビット整数のビット演算を壊す。
  既存タグ `0..=58` の互換性を保ったまま 3 つのプリミティブを分離するほうが、型境界の検証に例外を残さず単純に保てる。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0020](0020-float64-bitwise-and-string-primops.md)
- [ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md)
- [ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md)
- 調べた版: `tett23/mimoid` コミット `d6c9a7a`
