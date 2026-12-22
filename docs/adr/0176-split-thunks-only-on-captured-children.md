# ADR 0176: サンクの分割を、先頭で評価する値が捕捉した値のときに限る

Status: accepted-pending

## 文脈

`mimoid-hs` が静的ライブラリをリンクして作る aarch64 macOS の実行ファイルで、Haskell の `print (toRational (0.5 :: Double))` は、`0.5` でなく `5.0e-324` を出す。
`print (1 :: Int)` の次に `print (id (0.5 :: Double))` を行うと、終了コード 139 で落ちる。

原因は、深いサンクの連鎖でスタックを使わないための、サンクの分割（[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md)）にある。
分割したサンクは、先に評価する値（子）をランタイムに渡して戻り、ランタイムが後で子を読む。
子がサンクの中で作った箱のときは、戻る前に箱が解放されるので、ランタイムは解放済みのセルを読む。

この ADR は、分割するサンクを、子の寿命が保証される形に限る。

## 調査した事項

調査は 2026-12-22 に、origin/main `d1692b9` に自動 SIMD を既定で切る変更だけを足した版（`857cc5c`）で行った。
直し方は、ソースの写しに試しに入れて確かめた。
動かした対象は aarch64 macOS と wasm である。x86_64 とマルチスレッドは動かしておらず、コードを読んだだけである。

1. `find_leading_force` は、先頭の `Force` より前の命令に、捕捉からの `LoadField` のほか、定数と `Copy` を許す（`crates/mimoid-ir/src/mssa/thunk_split.rs:3-37`）。`Force` の対象が定数でも分割する。
2. 分割は、型の推論、箱に入れる処理、Perceus より前に行う（`crates/mimoid-ir/src/mssa/mod.rs:326-353`）。浮動小数点数の定数が子になると、最後の mSSA は `BoxF64 v4; ThunkYield child: v4; Drop v4; Return` になる。
3. シングルスレッドの `ThunkYield` は、子の参照を増やさずに、子のアドレスだけを置く（`crates/mimoid-native/src/aarch64.rs:5932-5940`）。箱の参照は `Drop v4` で 0 になり、ランタイムはその後で子を読む（`aarch64.rs:2595-2607`）。x86_64 も子のアドレスだけを置き（`crates/mimoid-native/src/x86_64.rs:6178-6186`）、wasm も子を大域変数に置くだけである（`crates/mimoid-wasm/src/wasm/codegen.rs:1741-1752`）。
4. 子が捕捉した値のときは、`Drop` の後も子は生きている。サンクの捕捉を解放するのは、継続関数が戻った後である（`aarch64.rs:2694-2704`）。例外と循環の経路は、サンクを未評価に戻し、捕捉に触れない（`aarch64.rs:2782-2784`）。マルチスレッドの `ThunkYield` は `__mimoid_force` を直接呼び、子を使い終えてから戻るので、この誤りは起きない（`x86_64.rs:6143-6148`、`codegen.rs:1695-1703`）。
5. 解放は `EmitKind::Exe` では起きないので、`Exe` では正しい値が出る。`mimoid-hs` の実行ファイルは静的ライブラリをリンクしたもので、`EmitKind::Exe` の出力ではない。
6. 分割は最適化の有無によらず行う。`mcore-ir` を直接書いた再現には、最適化を切っても誤る形がある。

`mcore-ir` の再現の結果は次のとおりである。
サンクを、インライン化しない関数に渡してから評価した。

| サンクの中身 | 静的ライブラリ（最適化あり / なし） | wasm（あり / なし） | `Exe` | 直した後 |
| --- | --- | --- | --- | --- |
| 2^62 の定数の `Force` | 誤 / 誤 | 正 / 正 | 正 | 正 |
| `0.5` の `Force` と、関数の結果の和 | 正 / 誤 | 正 / 誤 | 正 | 正 |
| `0.5` の `Force` だけ | 正 / 正 | 正 / 正 | 正 | 正 |
| 小さい整数の定数の `Force` | 正 / 正 | 正 / 正 | 正 | 正 |
| 捕捉した 2^62 + 1 か `0.5` の `Force` と、関数の結果の和 | 正 / 正 | 正 / 正 | 正 | 正 |

三つ目の形も、mSSA は 2 の誤った形である。
解放したセルがまだ再利用されていないので、正しい値が出た。

`mimoid-hs` が静的ライブラリをリンクして作る、aarch64 macOS の実行ファイルの結果は次のとおりである。

| プログラム | 既定の最適化 | 直した後 |
| --- | --- | --- |
| `print (toRational (0.5 :: Double))` | `5.0e-324` | `0.5` |
| `print (1 :: Int)`、`print (id (0.5 :: Double))` | 1 行目の後に 139 | 正 |
| `print (0.1 :: Rational)`、`print (toRational (0.5 :: Double))` | 1 行目の後に 139 | 正 |

試しの変更だけを入れた写しで、`mimoid-ir`、`mimoid-native`、`mimoid-wasm` の既存の試験を動かした。
146 件が成功し、失敗と skip は 0 件だった。

定数の `Force` の次に捕捉の `Force` を行うサンクは、最適化を切ると、今は定数の側で分割される。
この ADR の後は分割されない。
二つ目の `Force` は今も継続関数の中の再帰なので、分割を無くしてもスタックの使用量のオーダーは変わらない。
この形の連鎖を動かした結果は、変更の前と後で同じだった。

| 連鎖 | 深さ | 静的ライブラリと `Exe` | wasm（最適化あり） | wasm（最適化なし） |
| --- | --- | --- | --- | --- |
| 定数、捕捉の順に `Force` | 1,000 | 正 | 正 | 正 |
| 定数、捕捉の順に `Force` | 20,000 | 正 | 正 | 前も後も終了コード 134 |
| 捕捉を先頭で `Force` | 20,000 | 正 | 正 | 正 |

## 実装すること

`find_leading_force` は、`Force` の対象が、サンク自身の捕捉を読んだ `LoadField` の結果のときだけ、分割の位置を返す。
`Copy` を挟むときは、元の値までたどる。
ほかの値のときは分割せず、サンクの関数の中で `Force` を行う。
定数は評価済みなので、その `Force` は深い再帰にならない。
これは、[ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) が定めた分割の条件のうち、「自身でない値への `Force(child)`」を「捕捉から読んだ値への `Force(child)`」に狭める。

先頭の `Force` より前に、子でない定数があることは、今と同じく許す。

`docs/specifications.md` のサンクの分割の説明を、同じ変更で直す。

## 実装しないこと

- `ThunkYield` の意味と、ランタイムの継続スタックの変更。
- 二つ目以降の `Force` での分割。定数の次に捕捉を `Force` する深い連鎖が、最適化を切った wasm で落ちることは、この ADR の前と変わらない。
- `Exe` でのヒープの解放の追加。

## 型とデータ構造

公開の型と mSSA の命令は変えない。
`thunk_split.rs` に次の関数を加える。

```rust
/// `vreg` が、サンク自身の捕捉から読んだ値かを返す。
fn is_captured_value(prefix: &[SsaInst], self_vreg: VReg, vreg: VReg) -> bool;
```

## 不変条件

- I1: `ThunkYield` の子は、サンク自身の捕捉から読んだ値である。
- I2: 調査した事項の表の形のサンクの値は、分割の有無によって変わらない。最適化の有無と、静的ライブラリ、wasm、`Exe` のどれでも、期待する値になる。
- I3: 先頭で捕捉を `Force` するサンクは、この ADR の前と同じく分割される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 2^62 の定数を `Force` するサンク | 2^62。`ThunkYield` が無い | I1, I2 |
| `0.5` の `Force` と関数の結果 `0.25` の和 | `0.75` | I2 |
| 小さい整数の定数を `Force` するサンク | 定数と同じ値。`ThunkYield` が無い | I1, I2 |
| 捕捉を `Copy` してから `Force` するサンク | `ThunkYield` がある | I3 |
| 捕捉を `Force` し、小さい整数の定数を足すサンク | `ThunkYield` がある | I3 |
| 捕捉を先頭で `Force` するサンクの、深さ 20,000 の連鎖 | 期待する値。終了コード 0 | I3 |
| 定数、捕捉の順に `Force` するサンクの、深さ 1,000 の連鎖 | 期待する値。終了コード 0 | I2 |
| 捕捉の無いサンク | `ThunkYield` が無い | I1 |

## 受けいれ条件

- A1: I1 から I3 の試験が通る。
- A2: [ADR 0160](0160-iterative-non-tail-force-continuation-stack.md) の試験を含む、既存の試験が通る。
- A3: 調査した事項の二つの表の誤りが、すべて無くなる。

## テスト設計

- `adr0176_i1_constant_child_is_not_split`: 定数の種類ごとに、mSSA に `ThunkYield` が無いことを確かめる。
- `adr0176_i1_yield_children_are_captured`: 分割の直後の mSSA で、すべての `ThunkYield` の子を捕捉までたどる。Perceus の後の最後の mSSA でも同じことを確かめ、子が `BoxF64` や `BoxInt` の結果でないことも確かめる。型が `Float64` と `Scalar` の引数を捕捉するサンクを含める。
- `adr0176_i2_boxed_constants_keep_values`: `mcore-ir` の表の形を、最適化の有無のそれぞれで、静的ライブラリと wasm で動かす。
- `adr0176_i2_haskell_double_constants_print`: Haskell の表の 3 本を動かす。
- `adr0176_i3_captured_child_is_still_split`: `Copy` と定数を挟む形で `ThunkYield` があることを確かめる。
- `adr0176_i3_deep_chains_keep_values`: 表の二つの深い連鎖を、最適化の有無のそれぞれで、静的ライブラリと wasm で動かす。

値の試験は、[ADR 0174](0174-keep-local-constructor-fields-alive.md) の差分試験と、モジュールを作って動かす部分を共有できる。
共有するときは、最適化の有無の比較に加えて、期待する値とも比べる。
2^62 の形は、最適化の有無の両方で誤るので、有無の比較だけでは見つからない。

## 実装の順序と、ほかの修正との関係

二つの誤りは、どちらも解放したセルを読むが、原因の場所が違う。
[ADR 0174](0174-keep-local-constructor-fields-alive.md) は局所の構築子の `Drop` を、この ADR はサンクの分割を直す。
片方だけを直した写しでは、もう片方の誤りは残った。
[ADR 0177](0177-remove-extra-dup-from-call-cse.md) は、純粋な呼び出しをまとめるときの誤りを直す。
三つは一つの PR で、[ADR 0174](0174-keep-local-constructor-fields-alive.md)、この ADR、[ADR 0177](0177-remove-extra-dup-from-call-cse.md) の順に実装する。
この ADR の変更は、ほかの二つと変える箇所が重ならず、値も互いに依存しない。
差分試験は [ADR 0174](0174-keep-local-constructor-fields-alive.md) の実装で作り、この ADR の実装で形を足す。

## トレードオフ

- 選んだ案は、実行時の費用を増やさず、定数を子とする無駄な分割も無くす。
- `ThunkYield` で子の参照を増やし、ランタイムが読んだ後に減らす案は、どの子にも効く。すべての分割したサンクに参照カウントの操作が加わり、aarch64、x86_64、wasm のランタイムと例外の経路を変える必要があるので選ばない。
- `Drop` を継続関数に移す案は、子を継続関数まで運ぶ場所が要るので選ばない。
- 定数の `Force` を最適化で消す案は、最適化を切ったときの誤りを残すので選ばない。

## 参考文献

- [ADR 0160: 非末尾 `Force` を含む深いサンク連鎖の反復継続スタック](0160-iterative-non-tail-force-continuation-stack.md)
- [ADR 0174: 局所の構築子を分解した後も、そのフィールドを使い終わるまで解放しない](0174-keep-local-constructor-fields-alive.md)
- [ADR 0177: 純粋な呼び出しをまとめても、参照カウントと一意性を壊さない](0177-remove-extra-dup-from-call-cse.md)
