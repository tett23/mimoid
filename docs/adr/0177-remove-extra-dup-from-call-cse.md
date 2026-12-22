# ADR 0177: 純粋な呼び出しをまとめても、参照カウントと一意性を壊さない

Status: accepted-pending {"depends":["docs/adr/0174-keep-local-constructor-fields-alive.md"]}

## 文脈

同じ引数の純粋な関数の呼び出しが一つのブロックに二つあると、最適化は一つにまとめる（[ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)）。
この処理には、二つの誤りがある。

一つ目は、メモリの漏れである。
まとめた呼び出しの結果がヒープの値のとき、その値は解放されずに残る。
原因は、参照カウントを入れる前の最適化が、自分で `Dup` を入れることにある。

二つ目は、値の誤りである。
[ADR 0091](0091-mcore-ir-records-erasure-and-uniqueness.md) は、`unique_params` の引数に、呼び出し元が参照カウント 1 の値を渡すと定める。
呼び出される関数は、その値のセルを上書きして使う。
別々に作った二つの値を一つにまとめると、一つのセルが二度上書きされる。

この ADR は、余分な `Dup` を無くし、一意な値を壊すまとめかたをやめる。

## 調査した事項

調査は 2026-12-22 に、origin/main `d1692b9` に自動 SIMD を既定で切る変更だけを足した版（`857cc5c`）で行った。
動かした対象は aarch64 macOS と wasm である。
x86_64 とマルチスレッドは動かしていない。

### 余分な `Dup`

1. `cse_ssa_impl` は、まとめた呼び出しの直後に `Dup` を入れる（`crates/mimoid-ir/src/mssa/cfg.rs:1290-1305`）。
2. この処理は Perceus より前に動く。Perceus は、値の使用と生存から必要な `Dup` と `Drop` をすべて入れる。直後の命令が値を消費するときのほかは、先にある `Dup` を数えない（`crates/mimoid-ir/src/mssa/rc.rs:455-510`）。そのため、余分な参照が一つ残る。
3. 1 の `Dup` を消しても、参照は足りなくならない。消した後の mSSA は、呼び出しの結果を変数に入れて二度使うプログラムの mSSA と同じ形になり、Perceus が同じ規則で `Dup` を入れるからである。
4. 余分な参照は、[ADR 0174](0174-keep-local-constructor-fields-alive.md) が直す解放後の読みを隠している。そのため、1 の `Dup` だけを先に消すと、漏れるだけで値は正しかったプログラムが落ちる。

結果が構築子（戻り値の型は `HeapPtr`）の同じ呼び出しを二つ書き、最適化して 1000 回動かした結果は次のとおりである。
最適化を切ると、どれも値は正しく、漏れは無い。
漏れは静的ライブラリで測った。「漏れ」とだけ書いた形は、値が正しい。

| 結果の使いかた | 今の版 | 1 の `Dup` だけを消した版 | [ADR 0174](0174-keep-local-constructor-fields-alive.md) も入れた版 |
| --- | --- | --- | --- |
| 一方を、サンクと組にして分解する | 24000 バイトの漏れ | 静的ライブラリは `SIGSEGV`、wasm は誤った値 | 正。漏れ 0 |
| 一方を捕捉するサンクと、もう一方を組にして分解する | 24000 バイトの漏れ | 静的ライブラリは `SIGSEGV`、wasm は誤った値 | 正。漏れ 0 |
| 一方を読み、もう一方を分岐の片側だけで使う | 24000 バイトの漏れ | 正。漏れ 0 | 正。漏れ 0 |
| 両方を関数に渡して読む | 24000 バイトの漏れ | 正。漏れ 0 | 正。漏れ 0 |
| 両方を、構築子を更新する関数に渡す | 48000 バイトの漏れ | 正。漏れ 0 | 正。漏れ 0 |

戻り値の型が `Unknown` の関数でも、結果を三つの構築子に入れる形で 24000 バイトが漏れ、`Dup` を消すと 0 になった。
ループの中の呼び出しは動かしていない。

### 一意な引数

`mk 6` は新しい構築子を作る純粋な呼び出し、`incu` は第 1 引数を `unique_params` とし、構築子の中の整数に第 2 引数を足す関数である。
今の版と、1 の `Dup` だけを消した版の結果は同じだった。

| 形 | 最適化なし | 最適化あり（静的ライブラリ、wasm、`Exe`） |
| --- | --- | --- |
| `incu (mk 6) 1` と `incu (mk 6) 2` の和 | 正 | 誤 |
| 二つの `mk 6` を、それぞれ分岐の合流を経て `incu` に渡す | 正 | 誤 |

`incu` に直接渡る結果だけをまとめない変更では、一つ目の形は直り、二つ目の形は誤ったままだった。
下の「実装すること」の条件では、二つとも正しくなった。

`unique_params` を空でない値にするフロントエンドは、今は見つからない。
このリポジトリの言語のフロントエンドは、空の集合だけを渡す（`languages/common/src/ir.rs:497,515`）。
`tett23/emet` の `4d3ab5a` でも、下ろしの結果は空の集合である（`tests/adr0109.rs:220-230`）。
この誤りは、`mcore-ir` を直接作る利用者と、これから `unique_params` を使うフロントエンドに影響する。

### 既存の試験

[ADR 0174](0174-keep-local-constructor-fields-alive.md)、[ADR 0176](0176-split-thunks-only-on-captured-children.md) とこの ADR の変更をすべて入れた写しで、`cargo test --workspace` を動かした。
388 件が成功し、2 件が失敗した。
失敗の一つは、[ADR 0174](0174-keep-local-constructor-fields-alive.md) が期待を変える `adr0104_i2_immortal_local_and_reused_skip_duplicate_drop` である。
もう一つの `adr0010_i5_cross_elf64_link_and_cli_rejection_boundaries` は、変更の前でも失敗する。

既存の試験は、この ADR の誤りを一つも検出していなかった。

## 実装すること

### `Dup` を入れない

`cse_ssa_impl` は、呼び出しをまとめるときに `Dup` を入れない。
まとめた値の参照カウントの操作は、Perceus が決める。

### 一意な値を作りうる呼び出しをまとめない

プログラムに、空でない `unique_params` を持つ関数が一つでもあるときは、次の呼び出しだけをまとめる。

- 戻り値の型が、ヒープを指さない生の型（`is_raw_val_type` が真）の関数の呼び出し。

そのような関数が無いプログラムでは、まとめる呼び出しを変えない。
`docs/specifications.md` の CSE の説明を、同じ変更で直す。

## 実装しないこと

- 再利用の代替の経路に入る `Dup`（`crates/mimoid-ir/src/mssa/uniqueness.rs:459`）の変更。Perceus の計画の一部として入り、CSE とは関係しない。
- トランポリンの `Dup`（`crates/mimoid-ir/src/mssa/trampoline.rs:191,259`）の変更。Perceus が終わった後の mSSA に入るので、二重に数えられない。
- `pub` な関数が、自分の引数をそのまま `unique_params` の引数に渡すときの誤り。呼び出しが一つでも値を誤るので、まとめる処理とは別の原因である。別の ADR で扱う。

## 型とデータ構造

公開の型は変えない。
`SsaFuncEnv` に、次の二つを加える。

```rust
/// 空でない `unique_params` を持つ関数があるか。
has_unique_params: bool,
/// 戻り値の型が生の型である関数。
raw_ret: BitSet,
```

## 不変条件

- I1: `cse_ssa_impl` は `Dup` と `Drop` を加えない。
- I2: まとめた呼び出しの結果は、すべての使用が終わるまで生き、その後に解放される。
- I3: 空でない `unique_params` を持つ関数が無いプログラムでは、まとめる呼び出しの数は、この ADR の前と同じである。
- I4: 空でない `unique_params` を持つ関数があるプログラムでは、ヒープの値を返しうる呼び出しをまとめない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 結果が 63 ビットに収まらない整数の、同じ呼び出し二つ。戻り値の型は `SmallInt` と `Unknown` | 値が正しく、終了時のヒープの使用量が 0 | I2 |
| 結果が構築子の、同じ呼び出し二つ。結果を三つの構築子に入れる | 同上 | I2 |
| 同じ呼び出し二つ。一方をサンクと組にして分解する | 同上 | I2 |
| 同じ呼び出し二つ。一方を捕捉するサンクと、もう一方を組にして分解する | 同上 | I2 |
| 同じ呼び出し二つ。分岐の両側、または片側だけで使う | 同上 | I2 |
| 同じ呼び出し二つ。片方だけ、または両方を消費する | 同上 | I2 |
| 同じ呼び出し三つ | 呼び出しは一つになり、`Dup` は加わらない | I1, I3 |
| 結果が小さい整数の、同じ呼び出し二つ | 値が正しく、呼び出しは一つになる | I2, I3 |
| `incu (mk 6) 1` と `incu (mk 6) 2` の和 | 最適化なしと同じ値。`mk` の呼び出しは二つ残る | I4 |
| 二つの `mk 6` を、分岐の合流を経て `incu` に渡す | 同上 | I4 |
| `unique_params` を持つ関数があり、同じ呼び出し二つの戻り値の型が `Scalar` | 呼び出しは一つになる | I4 |

## 受けいれ条件

- A1: I1 から I4 の試験が通る。
- A2: [ADR 0174](0174-keep-local-constructor-fields-alive.md) が期待を変える一件のほかの、既存の試験が通る。

## テスト設計

- `adr0177_i1_call_cse_adds_no_rc_operations`: `cse_ssa` の前後で `Dup` と `Drop` の数を比べる。
- `adr0177_i2_merged_call_results_are_released`: 表の I2 の形を、静的ライブラリと wasm で動かし、期待する値と比べる。静的ライブラリではヒープの使用量も確かめる。関数の戻り値の型は、`HeapPtr`、`Unknown`、`SmallInt` のそれぞれで動かす。
- `adr0177_i3_merged_call_count_is_kept`: `cse_eliminated` を確かめる。
- `adr0177_i4_unique_arguments_are_not_merged`: 表の I4 の形を、最適化の有無のそれぞれで、静的ライブラリ、wasm、`Exe` で動かす。mSSA の呼び出しの数も確かめる。

値の試験は、[ADR 0174](0174-keep-local-constructor-fields-alive.md) の差分試験の、モジュールを作って動かす部分を使う。

## 実装の順序

この ADR は、[ADR 0174](0174-keep-local-constructor-fields-alive.md) の後か、同時にだけ実装できる。
先に実装すると、調査した事項の 4 のとおり、正しい値を出していたプログラムが落ちる。
三つは一つの PR で、[ADR 0174](0174-keep-local-constructor-fields-alive.md)、[ADR 0176](0176-split-thunks-only-on-captured-children.md)、この ADR の順に実装する。

## トレードオフ

- 選んだ案は、CSE の `Dup` を無くし、一意性の判定を、プログラム全体の一つの条件にする。`unique_params` を使うプログラムでは、ヒープの値を返す純粋な呼び出しの計算が、重複したまま残る。
- `unique_params` の引数に直接渡る結果だけをまとめない案は、まとめられる呼び出しを多く残せる。分岐の合流を経た値を見逃すことを確かめたので選ばない。
- 値の流れをブロック、構築子、関数をまたいで追う案は、正確にできる。使うフロントエンドがまだ無い機能のために解析を増やすので選ばない。
- Perceus が先にある `Dup` をすべて数える案は、離れた `Dup` を使用ごとに割り当てる処理が要るので選ばない。
- 結果がヒープの値の呼び出しを、いつもまとめない案は、`unique_params` を使わないプログラムでも計算が増えるので選ばない。

## 参考文献

- [ADR 0008: 小関数インライン展開、条件付きサンク沈降、および純粋性に基づく投機的 LICM と CSE](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- [ADR 0091: `mcore-ir` における行多相レコード表現、QTT 消去契約、および線形一意性注釈の追加](0091-mcore-ir-records-erasure-and-uniqueness.md)
- [ADR 0146: Perceus 所有権と借用解析の単一化と再利用条件および _hcon 偽装の撤廃](0146-perceus-ownership-unification-reuse-and-remove-hcon.md)
- [ADR 0174: 局所の構築子を分解した後も、そのフィールドを使い終わるまで解放しない](0174-keep-local-constructor-fields-alive.md)
- [ADR 0176: サンクの分割を、先頭で評価する値が捕捉した値のときに限る](0176-split-thunks-only-on-captured-children.md)
