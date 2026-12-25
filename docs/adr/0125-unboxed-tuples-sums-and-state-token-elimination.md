# ADR 0125: State# 幽霊トークン消去と UnboxedTuples / UnboxedSums の非ボックス化

Status: superseded [{"part":"「型とデータ構造」の `effective_arity == 1` のときの決まりのうち、値が一つの組について","by":["docs/adr/0292-return-single-results-unevaluated.md"],"kind":"replace"}]

## 文脈

[ADR 0120](0120-peghs-0136-parser-compilation.md) は `peg-hs` の生成パーサーをコンパイルするため、`UnboxedTuples`（`(# ... #)`）、`UnboxedSums`（`(# ... | ... #)`）、および `GHC.ST`（`State# s -> (# State# s, a #)`）を `mimoid` へ導入した。しかし、現在の実装はこれらをヒープ上のボックス化コンストラクタとクロージャとして表現しており、パーサーの規則評価 1 回ごとに大量のヒープ確保と即時解放（`__mimoid_alloc` と `__mimoid_drop`）を引き起こしている。

とくに `Peg.Runtime.Internal` の `evalBody#` は 1 回の規則評価で複数回の `runST` や `readArray#` / `writeArray#` を呼び出す。そのたびに `State# s` トークンを伴う `(# State# s, a #)` がヒープ上に確保されるため、GHC `-O2` がレジスタ渡しで行うゼロアロケーション実行と大きな性能差が生じている。

本 ADR は、幽霊トークン `State# s` のコンパイル時消去と、`UnboxedTuples` / `UnboxedSums` のヒープ非依存表現（非ボックス化・スカラー化）を定める。

## 調査した事項

`languages/haskell/src/lower.rs:639-657` において、`utuple_ctor(n)` は `_UTuple{n}`（`arity: n`）を、`usum_ctor(k, i)` は `_USum{k}_{i}`（`arity: 1`）をそれぞれ通常のヒープコンストラクタ `Ctor::Data` として生成している。これにより、すべての非ボックス化タプルと非ボックス化直和がヒープセルとして確保される。

`languages/haskell/lib/GHC/ST.hs:12-26` では `newtype ST s a = ST (State# s -> (# State# s, a #))` と定義され、`Functor`、`Applicative`、`Monad` の各インスタンスと `runST`（`GHC.ST.hs:25-26`）が毎回ラムダクロージャと `(# s', a #)` を構築・分解する。また、`languages/haskell/lib/GHC/Exts.hs:120` の `realWorld# = prim'unsafeCoerce ()` や、`newArray#`（125-128 行）、`readArray#`（130-131 行）、`writeArray#`（133-134 行）、`readWord32Array#`（182-190 行）がすべて `State# s` を値として受け渡し、`(# s, v #)` を返す。

なお、`ST` の状態順序は `prim'runIO` や `prim'seq` などの副作用順序に依存するため、`State# s` トークン自体を実行時データとして保持しなくても、操作の順次実行順序（`Let` によるデータ依存または `MutOrHostEffect` 純度）を保てば意味論を維持できる。

## 実装すること

1. **`State# s` 幽霊トークンの消去と `(# State# s, a #)` の単値化**:
   - `languages/haskell/src/lower.rs` において、型情報から `State# s` 型の値・引数・パターン束縛をゼロコストのユニット表現（消去対象）として識別する。
   - `(# State# s, a #)` のように `State# s` と単一の値 `a` から成る非ボックス化タプルは、構築側・パターン分解側の双方で `_UTuple2` を生成せず、副作用順序を保ったうえで `a` そのものとして扱う。
   - `(# #)`（0 要素非ボックス化タプル）および `State# s` 単体の戻り値は `UnitLit` とし、ヒープ確保を行わない。
   - `languages/haskell/lib/GHC/ST.hs` の `ST` 操作について、インライン展開（[ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)）と組み合わせて `State# s` 引数と `(# State# s, a #)` の仲介を消滅させる。
2. **`UnboxedTuples` / `UnboxedSums` の最適化**:
   - インライン展開や単一消費者（構築直後の `case` 分解）が確定する `(# ... #)` および `(# ... | ... #)` は、`lower.rs` または `mcore.rs` のコンストラクタ・ケース融合（case-of-known-constructor）によりヒープ確保を完全に消去する。
   - 関数境界を越える小規模な `UnboxedTuples` / `UnboxedSums` については、MCOR のスカラー展開（SRoA）または複数戻り値表現（または専用アンボックスド呼び出し規約）によりヒープ確保を回避する経路を導入する。

## 実装しないこと

- 任意の巨大な直積・直和（たとえば要素数 8 を超えるボックス化データ型）のレジスタ多値化。
- `IO` アクション全体の非正格化や評価順序の変更（`State#` 消去時も副作用の実行順序は `Let` の `Purity::MutOrHostEffect` で必ず保存する）。

## 型とデータ構造

`languages/haskell/src/lower.rs` のローワリング環境で、型が幽霊状態トークンであるかを判定するヘルパを追加する。

- `is_state_token_ty(ty: &Ty) -> bool`: `Ty::Con("State#", _)`（および `GHC.Exts.State#`）を真とする。
- `UTuple` の構築・分解時、`State#` 要素を除外した実効要素数 `effective_arity` を計算し、`effective_arity == 0` なら `UnitLit`、`effective_arity == 1` ならその要素式を直接返す（ただし `State#` 側の式に副作用がある場合は `let_strict` で評価順序を保持する）。

## 不変条件

- I1: `GHC.Exts.readArray#`、`readWord32Array#`、`newArray#`、`newByteArray#` などのプリミティブ呼び出しが直ちに `case ... of (# s', x #) -> ...` で消費される式をローワリング・最適化したとき、最終的な `CoreProgram` に `_UTuple2` の `MakeCon` が残らない。
- I2: `State# s -> (# State# s, a #)` 型の `ST` 計算を `runST` で実行したとき、副作用（`writeArray#`、`writeWord32Array#`、`writeSTRef`）の実行順序がソースコード上のモナド束縛順と一致する。
- I3: `(# State# s, a #)` 以外の 2 要素以上を含む `UnboxedTuples`（例: `(# Int#, Int# #)`）および `UnboxedSums`（例: `(# Int# | (# #) #)`）を `case` で即座に分解する式では、構築と分解が融合されて元の値と等価な結果を返す。
- I4: `(# #)`（空の非ボックス化タプル）の構築とパターンマッチはヒープ確保を行わず、`()` として扱われる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `case readWord32Array# ba 0# s of (# s', w #) -> w` | `_UTuple2` を確保せず `w` を返す | I1 |
| `runST (newSTRef 0 >>= \r -> writeSTRef r 1 >> readSTRef r)` | 書き込み後に読み取りが実行され `1` を返す | I2 |
| `case (# 1#, 2# #) of (# a, b #) -> a +# b` | ヒープ確保なしで `3#` を返す | I3 |
| `case (# 1# \| #) of (# x \| #) -> x; (# \| () #) -> 0#` | 非ボックス化直和の分岐が正しく `1#` を返す | I3 |
| `case (# #) of (# #) -> 42` | ヒープ確保なしで `42` を返す | I4 |

## 受けいれ条件

- A1: `mimoid-hs` の全既存テストおよび `peg-hs` パーサーテスト（`Emet` 等のフィクスチャ一致）がパスする。
- A2: `Emet` パーサーのコンパイル後 IR（`CoreProgram` / `SsaProgram`）において、`_UTuple2` の確保回数が変更前と比べて大幅に減少し、4 KB 入力での `parse` 段実行時間が短縮される。
- A3: `I1` から `I4` を検証する単体テストが追加され、すべてパスする。

## テスト設計

`languages/haskell/tests/` および `crates/mimoid-ir/tests/` に以下のテストを追加する。

- `adr0125_i1_state_token_utuple2_eliminated`: `ST` モナドと `readArray#` / `writeArray#` を含む関数をコンパイルし、最適化後の `CoreProgram` に `_UTuple2` の `MakeCon` が残らないことを検査する。
- `adr0125_i2_st_effect_ordering_preserved`: `State#` 消去後も `writeByteArray#` と `readByteArray#` の順序が逆転・脱落しないことを実行結果で検証する。
- `adr0125_i3_unboxed_tuple_and_sum_fusion`: 複数要素の `UnboxedTuples` と `UnboxedSums`（3 分岐含む）の構築・分解と関数戻り値が正しい値を返すことを検証する。
- `adr0125_i4_empty_unboxed_tuple_zero_alloc`: `(# #)` を使う関数でヒープ確保が増えないことを検証する。

## トレードオフ

`State# s` をローワリング段階で消去する方式は、全バックエンドの ABI を直ちに変更せずに既存の `Let` 順序制御だけで大部分の `_UTuple2` 確保を消せる利点がある。一方で、非ボックス化タプルがクロージャや未知関数境界を越えて返される場合は、ケース融合だけでは消えないため、MCOR の SRoA / 多値展開と組み合わせて段階的にカバーする。

また、`State#` 消去時に副作用の依存辺を誤って落とすと、`writeArray#` と `readArray#` の順序が入れ替わる危険がある。そのため、`State#` を消費するプリミティブは必ず `MutOrHostEffect` の `let_strict` 連鎖に載せる規則を徹底する。

## 参考文献

- `languages/haskell/src/lower.rs`（639-657 行）
- `languages/haskell/lib/GHC/ST.hs`（12-26 行）
- `languages/haskell/lib/GHC/Exts.hs`（120-209 行）
- [ADR 0120](0120-peghs-0136-parser-compilation.md)
- [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)
- `peg-hs` `docs/research/2026-12-18-mimoid-parser-bottleneck.md`（優先度 3）
