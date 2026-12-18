# ADR 0133: 6 言語の人気ライブラリ 20 種拡張と通常 10 種抽出・夜間全件ビルドの分離

Status: accepted-pending

## 文脈

[6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)では、Haskell、Scala 3、OCaml、F#、Koka、Idris 2 の 6 言語について各 10 種（計 60 種）のライブラリを選定した。しかし、ライブラリ数が 10 種に留まっており、より広い実コードの構文・型・ビルド網羅性を継続的に検査するためには母数を拡大する必要がある。

一方で、全 6 言語×20 種（計 120 ライブラリ）を毎回のローカル実行や通常 PR の CI（[予算一覧](../budgets.md)の 300 秒上限）で毎回すべてビルドすると、取得とコンパイル時間が過大になる。そのため、ライブラリ母数を 1 言語あたり 20 種へ増やしつつ、ローカルの既定実行および通常 CI ではランダムに 10 種だけを抽出し、夜間 CI のみ全 20 種をビルドする運用を定める。

## 調査した事項

既存の選定基準（`docs/research/six-language-popular-library-compilation-trial.md:L33-L53`）では、GitHub Search API（`sort=stars&order=desc`）からアーカイブされていない直近 2 年以内更新のライブラリを対象とし、テスト・ベンチマーク・例示ディレクトリを除いたソース行数が 1,000〜150,000 行（Koka は 400 行以上）であることを条件としている。同じ基準で 2026-12-18 に再調査し、6 言語それぞれ既存 10 種を含む各 20 種（計 120 種）の固定コミットと行数を確定した。

また、既存の公式テスト基盤（[ADR 0097](0097-six-language-official-test-integration.md) の `scripts/fetch-lang-tests.sh`、`scripts/run-official-tests.sh`、`.github/workflows/ci.yml`）および夜間検証基盤（[ADR 0122](0122-windows-target-ci-release-and-nightly.md) の `.github/workflows/nightly.yml`）では、`languages/<lang>/.official-tests` を `.gitignore` 対象としつつ、CI の変更判定（`scripts/ci/needs-build.sh`）と連携させている。

## 実装すること

1. **言語別 20 種マニフェストの配置**:
   - `languages/<lang>/popular-libs.tsv`（`lang` は `haskell`、`scala3`、`ocaml`、`fsharp`、`koka`、`idris2`）に各 20 種（`repo\tcommit\tstars\tpushed_at\tfiles\tlines`）を保存する。
   - ライブラリのソース実体はリポジトリに含めず、`.gitignore` に `languages/*/.popular-libs` を追加する。
2. **取得およびビルド・検査スクリプトの整備**:
   - `scripts/fetch-popular-libs.sh` を新設し、既定モード（`--mode sample`）では各言語 20 種からランダムに 10 種（`--seed` または `MIMOID_LIB_SEED` 指定時は決定論的抽出）を `languages/<lang>/.popular-libs/` へ浅いクローンで取得し、`--mode full`（または `--all`）指定時のみ全 20 種を取得する。
   - `scripts/run-popular-libs.sh` を新設し、既定モード（`--mode sample`）では選択された 10 種だけを `mimoid-<lang>` でビルド（`--emit mcor`）・集計し、`--mode full` 指定時のみ全 20 種をビルド・集計する。
3. **通常 CI と夜間 CI の分離および CI フィルタリング**:
   - `.github/workflows/ci.yml` の `languages` ジョブでは、`--mode sample --seed "${{ github.run_id }}"` により各言語 10 種のみを取得・ビルドし、300 秒予算内に収める。
   - `.github/workflows/nightly.yml` に `popular-libs-nightly` ジョブを追加し、`--mode full` で 6 言語×全 20 種（計 120 種）をすべて取得・ビルドする。
   - `scripts/ci/needs-build.sh` と `scripts/ci/test.sh` に `languages/<lang>/popular-libs.tsv` および `scripts/{fetch,run}-popular-libs.sh` の変更判定規則を追加する。

## 実装しないこと

- 120 ライブラリすべての実行時意味論（E2E 実行通過率 100%）の強制ゲート化。通常 CI および夜間 CI ではコンパイル実行・集計の完走（クラッシュやスクリプト異常終了がないこと）を検証し、未対応構文によるコンパイル失敗自体は既存の言語別 ADR で段階的に解消する。

## 不変条件

- I1: `languages/{haskell,scala3,ocaml,fsharp,koka,idris2}/popular-libs.tsv` は各 20 件（重複なし、ヘッダ含め 21 行）のライブラリ定義を持つ。
- I2: `scripts/fetch-popular-libs.sh` および `scripts/run-popular-libs.sh` の既定（ローカル無指定および `--mode sample`）は 20 種から重複なく 10 種だけを選択し、`--mode full`（または `--all`）のみ全 20 種を選択する。
- I3: `.github/workflows/ci.yml` は `--mode sample`（10 種）、`.github/workflows/nightly.yml` は `--mode full`（全 20 種）を使用する。
- I4: `languages/*/.popular-libs` は `.gitignore` で無視され、リポジトリへソース実体をコミットしない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 各 `languages/<lang>/popular-libs.tsv` の行数確認 | ヘッダ 1 行 + データ 20 行（計 21 行） | I1 |
| `scripts/run-popular-libs.sh --dry-run --lang haskell`（既定） | 20 件中 10 件のみ選択される | I2 |
| `scripts/run-popular-libs.sh --dry-run --mode full --lang haskell` | 20 件すべてが選択される | I2 |
| `.github/workflows/ci.yml` と `nightly.yml` の設定確認 | 通常 CI は `sample`、夜間 CI は `full` | I3 |
| `git check-ignore languages/haskell/.popular-libs/x` | 終了コード 0 で無視対象と判定される | I4 |

## 受けいれ条件

- A1: `scripts/test-popular-libs.sh` が `I1`〜`I4` をすべて検証して終了コード `0` で通過する。
- A2: `sh scripts/ci/test.sh` および `adr-guard check-status && adr-guard check-numbers` が通過する。

## テスト設計

`scripts/test-popular-libs.sh` を追加し、6 言語のマニフェスト件数（各 20 件）、既定 `--mode sample` の 10 件選択と `--mode full` の 20 件選択（`--dry-run` およびシード再現性検証）、`.gitignore` 検査、ならびに `.github/workflows/{ci,nightly}.yml` のモード設定を検証する。

## トレードオフ

通常 CI では毎回異なる 10 種（`github.run_id` シード）を抽出するため、単一 PR で残り 10 種の回帰を見逃す可能性がある。しかし、`--mode full` を夜間 CI へ分離することで通常 CI の 300 秒予算とランナー負荷を守りつつ、24 時間以内に全 20 種×6 言語の完全ビルド検証を保証できる。

## 参考文献

- [6 言語の人気ライブラリを用いたコンパイル検査](../research/six-language-popular-library-compilation-trial.md)（L33-L53）
- [ADR 0097: 6 言語の公式テストスイート統合](0097-six-language-official-test-integration.md)
- [ADR 0122: Windows ターゲット（x86_64-pc-windows-gnu / x86_64-pc-windows-msvc）と CI・リリース・夜間検証の追加](0122-windows-target-ci-release-and-nightly.md)
