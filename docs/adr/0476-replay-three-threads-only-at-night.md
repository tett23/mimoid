# ADR 0476: 3 スレッドの全ての遷移の再生を、毎晩だけ動かす

Status: accepted-pending {"depends":["docs/adr/0475-check-the-thread-model-against-the-runtime.md"]}

## 文脈

[ADR 0475](0475-check-the-thread-model-against-the-runtime.md) は、Haskell のスレッドのモデルと実装を照らす検査を決めた。
その中の二つの決定は、実装すると両立しない。

- 「モデルの全ての遷移を再生する」の節は、`threads.c`、`Conc.hs`、モデルのどれかを変えた PR で、3 スレッドの再生も動かすと決めた。
- `A6` は、PR の `formal` のジョブに足す時間を 5 分以下と決めた。

モデルを今のコードに合わせると、安全点と `MVar` の操作の分割で、3 スレッドの状態が 131,122 個から 836,421 個に増えた。
そのため、3 スレッドの検査は 5 分に収まらない。

この ADR は、PR で動かす範囲を小さくし、時間の上限は変えない。

## 調査した事項

2027-01-02 に、GitHub Actions の `ubuntu-latest` で、検査だけを動かして測った（[実行 53175226097](https://github.com/tett23/mimoid/actions/runs/53175226097)）。
一度だけの計測である。

| 動かしたもの | ビルド | 検査 | 合計 | 上限 |
| --- | --- | --- | --- | --- |
| `check-threads-model.sh --threads 2` | 17 秒 | 83 秒 | 100 秒 | PR の 300 秒 |
| `check-threads-model.sh --threads 3` | 19 秒 | 796 秒 | 815 秒 | 毎晩の 900 秒 |

3 スレッドの 796 秒のうち、状態の図を TLC が書き出す時間が 300 秒、道を作る時間が 60 秒である。
この二つだけで 300 秒を超えるので、再生を並列にしても上限に収まらない。

`--threads 2` は、2 スレッドの全ての遷移のほかに、小さくした 3 スレッドのモデル二つも使う。

| モデル | 状態 | 遷移 |
| --- | --- | --- |
| 2 スレッド | 13,423 | 20,535 |
| 3 スレッド、操作を 1 回にしたもの | 5,146 | 7,596 |
| 3 スレッド、サンクと安全点を除いたもの | 19,891 | 29,696 |
| 3 スレッド、小さくしないもの | 836,421 | 1,382,457 |

[ADR 0475](0475-check-the-thread-model-against-the-runtime.md) が誤りを入れて測った 24 個のうち、`C14` は、どの検査も見つけない。
残りの 23 個と、直す前の `takeMVar` に戻す `H10` は、手元の macOS で、小さくしない 3 スレッドを使わずに全て見つかった。
モデルに入れた三つの誤りも同じである。

## 実装すること

PR では、[ADR 0475](0475-check-the-thread-model-against-the-runtime.md) の「CI で動かす条件」のどのファイルが変わっても、`check-threads-model.sh --threads 2` を動かす。
毎晩は、`check-threads-model.sh --threads 3` を動かす。

| 検査 | PR | 毎晩 |
| --- | --- | --- |
| 2 スレッドの全ての遷移の再生 | 動かす | 動かす |
| 小さくした 3 スレッドのモデル二つ | 動かす | 動かす |
| 小さくしない 3 スレッドの全ての遷移の再生 | 動かさない | 動かす |
| 乱数の記録、試験の記録、対応の一覧 | 動かす | 動かす |
| 入れた誤りを見つけること | 6 個 | 24 個 |

PR で入れる誤りは `C1`、`C4`、`C10`、`H2`、`H5`、`H10` である。

`scripts/ci/needs-build.sh --threads-model` は、`true` か `false` を出す。

## 実装しないこと

- 時間の上限を変えること。
- 小さくしない 3 スレッドの図を、コミットするかキャッシュに置くこと。モデルを変えた PR では使えず、再生も残る。

## 不変条件

- `I1`: 「CI で動かす条件」のファイルのどれが変わっても、PR の `formal` のジョブは `--threads 2` の検査を動かす。
- `I2`: PR は `--threads 3` を動かさない。
- `I3`: 毎晩のジョブは `--threads 3` を動かす。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `threads.c` だけの変更 | `--threads-model` は `true` | I1 |
| `formal/HaskellThreads.tla` だけの変更 | `--threads-model` は `true` | I1 |
| `docs/roadmap.md` だけの変更 | `--threads-model` は `false` | I1 |
| `ci.yml` | `--threads 2` があり、`--threads 3` が無い | I2 |
| `nightly.yml` | `--threads 3` がある | I3 |

## 受けいれ条件

- `A1`: CI の Linux で、PR の `formal` のジョブに足す時間が 5 分以下、毎晩のジョブに足す時間が 15 分以下である。値は [ADR 0475](0475-check-the-thread-model-against-the-runtime.md) の `A6` と同じである。
- `A2`: 入れた 24 個の誤り（[ADR 0475](0475-check-the-thread-model-against-the-runtime.md) の表から `C14` を除き、`H10` を足したもの）を、小さくしない 3 スレッドを使わずに全て見つける。

## テスト設計

境界の表の行は、`scripts/ci/test.sh` と `languages/haskell/tests/adr0475.rs` の I9 の試験で確かめる。
A1 は、実装した PR と、マージの後の最初の毎晩の実行の記録で確かめる。
A2 は、毎晩の検査に置く。

## トレードオフ

小さくしない 3 スレッドだけで見つかる誤りは、マージの後の、その夜の検査で初めて見つかる。
今まで入れた誤りには、そのようなものは無かった。
しかし、無いことの証明ではない。

| 案 | PR に足す時間 | 判断 |
| --- | --- | --- |
| 小さくしない 3 スレッドを毎晩だけにする（この ADR） | 100 秒 | 採る |
| [ADR 0475](0475-check-the-thread-model-against-the-runtime.md) のまま、PR でも動かす | 815 秒 | 採らない。上限の 2.7 倍になる |
| 上限を 15 分に上げる | 815 秒 | 採らない。スレッドに関わる PR のたびに、待つ時間が増える |
| PR からスレッドの検査を全て外す | 0 秒 | 採らない。`MVar` の誤りのような変更が、マージの後まで見つからない |

毎晩の 815 秒は、上限まで 85 秒しか無い。
モデルに動作を足すときは、毎晩の時間も測り直す。

## [ADR 0475](0475-check-the-thread-model-against-the-runtime.md) との関係

この ADR は、[ADR 0475](0475-check-the-thread-model-against-the-runtime.md) の次の部分を置き換える。

- 「モデルの全ての遷移を再生する」の節の、`threads.c`、`Conc.hs`、モデルを変えた PR で 3 スレッドも動かすこと。

ほかの決定は変えない。

## 参考文献

- [ADR 0475](0475-check-the-thread-model-against-the-runtime.md)
- [計測した実行](https://github.com/tett23/mimoid/actions/runs/53175226097)
