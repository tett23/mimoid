# 予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| GitHub Actions CI | 実行した `ci.yml` の 5 系統（`changes`、`rust`、`languages`、`haskell-e2e`、`language-tests`）の最初のステップから予算検査までの経過時間の合計（秒） | <= | 300 | `bin/ci-elapsed-seconds` | [ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md), [ADR 0005 A3](adr/0005-golem-style-docs-ci-skip.md) |
| テストの skip 件数 | ワークスペースおよび各言語クレートの Rust テストにおける `#[ignore]` 属性件数（件） | <= | 0 | `bin/skipped-tests-count` | [ADR 0113 A1](adr/0113-zero-skipped-tests-budget.md) |

## 手元で測る予算

次の予算は aarch64 の macOS でだけ測れる。
CI の `budget-check` は最初の表だけを読むので、次の表は測らない。
正確な整数の計算を変えるときに、手元で `bin/exact-int-insns` を動かして確かめる。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| Koka の即値のループ | 1 回の命令数 | <= | 57 | `bin/exact-int-insns koka_loop` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |
| 1 語の箱どうしの積と解放 | 1 回の命令数 | <= | 570 | `bin/exact-int-insns mul_1_word` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |
| 2 語の箱どうしの積と解放 | 1 回の命令数 | <= | 750 | `bin/exact-int-insns mul_2_words` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |
| 31 語の値の積と解放 | 1 回の命令数 | <= | 45000 | `bin/exact-int-insns mul_31_words` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |
| 1966 ビットの値を 983 ビットの値で割る計算 | 1 回の命令数 | <= | 60000 | `bin/exact-int-insns quot_1966_by_983_bits` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |
| 1966 ビットの値の 10 進の表示 | 1 回の命令数 | <= | 1000000 | `bin/exact-int-insns show_1966_bits` | [ADR 0185 A3](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) |

`bin/exact-int-insns` を引数なしで動かすと、1024 語と 2048 語の計算の命令数も出る。
2048 語の値は、1024 語の値に比べて、積で 3.3 倍以下、商と 10 進の表示で 3.7 倍以下とする（[ADR 0185 A4](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md)）。

証明の検査は、コード生成と並行に進む。
`bin/proof-key-cost` は検査だけの時間を出すので、値は、`--proofs` がビルド時間を増やす量の上限である。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| 証明の控えがそろったビルド | 届く関数が 1,000 個、定理が 100 個の入力で、`--proofs` が増やすビルド時間（秒、CI の Linux） | <= | 0.2 | `bin/proof-key-cost` | [ADR 0471 A5](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) |

次の予算は、CI の `formal` のジョブで `scripts/ci/check-threads-model.sh` が掛かった時間である。
2027-01-02 に一度測った値は、PR が 100 秒、毎晩が 815 秒である（[ADR 0476](adr/0476-replay-three-threads-only-at-night.md)）。

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| スレッドのモデルと実装の照合（PR） | PR の `formal` のジョブに足す時間（秒、CI の Linux） | <= | 300 | `scripts/ci/check-threads-model.sh` | [ADR 0475 A6](adr/0475-check-the-thread-model-against-the-runtime.md), [ADR 0476 A1](adr/0476-replay-three-threads-only-at-night.md) |
| スレッドのモデルと実装の照合（毎晩） | 毎晩のジョブに足す時間（秒、CI の Linux） | <= | 900 | `scripts/ci/check-threads-model.sh` | [ADR 0475 A6](adr/0475-check-the-thread-model-against-the-runtime.md), [ADR 0476 A1](adr/0476-replay-three-threads-only-at-night.md) |
