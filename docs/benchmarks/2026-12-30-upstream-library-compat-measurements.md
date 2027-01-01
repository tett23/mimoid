# 上流人気ライブラリ 120 本互換検証の計測記録（2026-12-30）

## 概要

本記録は、Codex セッション（`01a2b662`、2026-12-27〜2026-12-30）が専用 worktree（`.worktrees/adr-upstream-library-compat`、ブランチ `work/adr-upstream-library-compat`、HEAD `eca6033b`、追跡済み 68 ファイル変更と未追跡 60 ファイル）で採取した上流人気ライブラリ互換検証の実測値を固定記録する。
この記録は、`origin/main`（`cbc90e79`）上の不変ベンチマーク記録として残し、以降の検証と改善のベースラインとする。

全 120 本（6 言語各 20 本）の正式通過状況は、`upstream-pass` 3 本、`smoke-pass` 1 本、`unmet` 116 本であった。
正式通過 3 本はすべて Koka（`cladam/klap`、`cladam/kunit`、`LitFill/nel-kk`）であり、macOS Seatbelt 下での参照実行と候補実行の終了コードおよび `stdout`/`stderr` が完全一致した。

一方、Linux ゲストブローカー（提案 `0373`）の実機監督は未結合であり、ライブ Linux ゲスト上での上流テスト実行、固定 C 参照との比較（`compkoka`）、および全 120 本の再実行は未確認である。

## 測定経路

```mermaid
flowchart TD
  Pinned["固定上流リビジョン 120 本 (6 言語 x 20)"] --> Discover["静的 discover (49 本メタデータ取得)"]
  Discover --> Media["オフライン媒体と署名検証 (USTAR / PAX / NAR / SRPM)"]
  Media --> Ref["固定参照実行 (macOS Seatbelt / 公開 CI)"]
  Media --> Cand["Mimoid 候補ビルドと実行 (WASI / Native / MCore)"]
  Ref --> Cmp["comparison.tsv 照合 (exit, stdout, stderr)"]
  Cand --> Cmp
  Cmp --> Tally["finalized.tsv (3 upstream-pass / 1 smoke-pass / 116 unmet)"]
  Media -.-> GuestGap["未確認: Linux ゲスト監督 (require_launch 未結合)"]
```

図中の点線部分は、2026-12-30 時点でライブ監督が未結合のため実測できていない経路である。

## 環境と方法

計測対象は `tett23/mimoid` の専用 worktree `.worktrees/adr-upstream-library-compat`（ベース `1726b9d4`、ブランチ先端 `eca6033b`、追跡済み 68 ファイル変更 `+4653/-555` と未追跡 60 ファイル）である。
OS 環境は macOS（Darwin、Seatbelt 隔離と `node` ハーネス使用）であり、比較対象の一部には公開 GitHub Actions CI（Ubuntu 26.04 amd64、OCaml 5.2.1 等）および固定ツールチェーン（Koka 3.1.2/3.1.3/3.2.2/3.2.9、Scala 3.3.9、Temurin 8.0.514+1、sbt 1.13.2、.NET SDK 18.7.1 / NuGet TestHost 18.11.0、`libpeghs b4d5179`）の記録を含む。

すべての計測値と SHA-256 は、専用 worktree の Git 除外ディレクトリ `.wip/upstream-completion/` および作業ログ `docs/research/upstream-library-compat-worklog.md`（2,769 行）から採取した。
ただし、`.wip/upstream-completion/` は Git 管理外のため、本文ではワークツリー相対パスを生ログ参照として示す。

本記録は同一条件での反復ベンチマーク（N 回平均）ではなく、Codex 作業中に 1 回ずつ採取した検証実行、所要時間、バイト数、および通過件数を集約したスナップショットである。
したがって、標準偏差や複数回中央値は記録されていない。

## 結果

### 1. 正式 120 本の集計（`finalized.tsv`）

| 言語 | `upstream-pass` | `smoke-pass` | `unmet` | 計 | 生ログ |
| --- | ---: | ---: | ---: | ---: | --- |
| Haskell | 0 | 0 | 20 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:2` |
| OCaml | 0 | 0 | 20 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:3` |
| Idris 2 | 0 | 0 | 20 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:4` |
| F# | 0 | 0 | 20 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:5` |
| Scala 3 | 0 | 0 | 20 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:6` |
| Koka | 3 | 1 | 16 | 20 | `.wip/upstream-completion/fixed-selection-audit.tsv:7` |
| **合計** | **3** | **1** | **116** | **120** | `.wip/upstream-completion/runner-current/summary.stdout:1-3` |

### 2. 非 `unmet` 4 本の照合詳細（Koka）

| ライブラリ | 固定コミット先頭 | 判定 | ケース規模 | 参照/候補 exit | `stdout`/`stderr` 一致 | `stdout` バイト数 | SHA-256 先頭 | 生ログ |
| --- | --- | --- | --- | :---: | :---: | ---: | --- | --- |
| `cladam/klap` | `064b3345` | `upstream-pass` | 55 cases / 7 groups | `0 / 0` | `True / True` | 4,537 B | `2ac6e54d...` | `koka-fixed-passing-replay/seatbelt/comparison.tsv:2`, `revalidated-artifacts.tsv:4` |
| `cladam/kunit` | `cdbeb524` | `upstream-pass` | 30 pass + 1 explicit skip | `0 / 0` | `True / True` | 2,194 B | `0ba007e8...` | `koka-fixed-passing-replay/seatbelt/comparison.tsv:3`, `revalidated-artifacts.tsv:7` |
| `LitFill/nel-kk` | `4ef3587b` | `upstream-pass` | 24 cases / 93 assertions | `0 / 0` | `True / True` | 18 B | `9216276c...` | `koka-fixed-passing-replay/seatbelt/comparison.tsv:4`, `revalidated-artifacts.tsv:10` |
| `koka-community/reactives` | `a760a9b9` | `smoke-pass` | 独立 API smoke のみ | `0 / 0` | `42` 一致（内部エラー `0`） | 未記録 | 未記録 | `worklog:745,2409` |

### 3. Runner と隔離自己テストおよび静的走査

| 検証項目 | コマンド / 対象 | 通過 | スキップ | 所要時間 | 生ログと根拠 |
| --- | --- | ---: | ---: | ---: | --- |
| Runner self-test（通常） | `scripts/run-upstream-tests.sh --self-test` | 54 | 7 | 2.83 s | `runner-current/self-test.stdout` |
| Runner self-test（`guest_cgroup` 含む） | 同上 | 57 | 7 | 3.04 s | `runner-current/cgroup-self-test.stdout` |
| Runner self-test（handoff 時点記載） | 同上 | 59 | 7 | 未記録 | `gemini-handoff.md:30`, `worklog:2659` |
| 隔離回帰（通常） | `scripts/run-upstream-tests.sh --self-test root_adr0373_i4` | 13 | 3 | 未記録 | `worklog:2765` |
| 隔離回帰（Unix socket 権限付き） | 同上 `--ignored` | 3 | 0 | 未記録 | `worklog:2767` |
| macOS Seatbelt 隔離（権限付き） | `--self-test --ignored`（`0357_i5`, `0358_i5_i6_a6`, `0370_i1_a1`） | 3 | 0 | 未記録（2 件試行 `1.73 s`） | `worklog:2769`, `seatbelt-self-test.stdout` |
| 静的 `discover`（120 本再走査） | メタデータ取得数（H:1, S:1, O:13, F:5, K:15, I:14） | 49 / 120 | - | 未記録 | `worklog:2603,2659` |
| Dream Dune 定義受理 | 静的再走査（旧 15 → 16） | 16 受理 / 2 拒否 | - | 未記録 | `gemini-handoff.md:20,30` |

※ Runner self-test の通過件数（54 → 57 → 59）は、`guest_cgroup` および追加テストの増加に伴う異なる時点の実行結果である。

### 4. Koka 系のコンパイルと実行計測

| 対象 | 指標と単位 | ベースライン | 比較対象 / 実測値 | 差 / 結果 | 生ログと根拠 |
| --- | --- | ---: | ---: | --- | --- |
| `samosica/compkoka` (`82ccd91b`) | Wasm 生成時間（標準入力統合ビルド） | 未計測 | 72.31 s | `test/all.kk` 59/59、IO 10/10 golden 一致 | `worklog:799,987,993` |
| `koka-parsing` `serjson_test` (3.1.2) | 型検査時間 | 57.777 s | 6.592 s | -51.185 s（-88.6%） | `worklog:1865,1879,1893` |
| `koka-parsing` `test-serjson` (3.1.2) | 型検査/処理時間 | 45.599 s | 4.906 s | -40.693 s（-89.2%） | `worklog:1865,1879,1893` |
| `koka-parsing` `serjson_test` (3.1.2) | 合計時間 / 出力サイズ / 一致 | - | 72.451 s / MCore 215,706 B / WASI 275,277 B | 12/12 pass、Node と stdout 1,604 B 一致 | `worklog:1865,1879,1893` |
| `koka-parsing` `regex JSON` | 出力バイト一致 | - | 60 B（+ 15 検索 157 B） | 一致 | `worklog:2143,2147` |
| `koka-parsing` `sexpr` / `family` | `compile-library` 所要時間 | - | 29.97 s / 31.56 s | 実行時 WASI 64 MiB スタック SIGABRT | `worklog:2277` |
| `koka-community/kokaine` (`138c0917`) | 公開 CI / 配布物 / Linux 入力 USTAR | - | 35 suites pass / 302 配布物 (73,461,707 B) / 312 件 (219,299,840 B) | 候補 68 入力は `0414` で停止 | `worklog:2485,2501,2505,2667` |
| `syaiful6/yaml.kk` (`12a9d0b1`) | 入力規模 / 旧 extern / 現行候補 | - | 10 入力 + 1,492 ヘッダ、USTAR 13 件 (49,233,920 B)、libyaml ELF 18 シンボル | 旧 MCore 未対応 extern 51 件（`yamlc` 45）、現行 90 s timeout (exit 124) | `worklog:2691,2707,2735` |
| `LitFill/util-kk` (`8bbb4844`) | 公開例 `stdout`（`0415`〜`0420` 合成） | - | 190 B | exit 0、一致（公式 `docs-fresh` 未実行） | `worklog:1447` |
| `koka-hlib` `generator` (`35a2be1f`) | `stdout` 行数（`0430` 試作） | 参照 6 行 | 候補 1 行（`0`） | 不一致（exit 0） | `worklog:1599` |

### 5. OCaml、Idris 2、Haskell、Scala 3、および F# の計測

| 言語 / 対象 | 指標と単位 | 実測値 / 結果 | 生ログと根拠 |
| --- | --- | --- | --- |
| OCaml `camlworks/dream` (`e7015527`) | 公開 CI（Ubuntu 26.04, OCaml 5.2.1, opam 2.6.1） | unit 39/39、584 blob 一致、PAX 220 キー / 126 実体 (28,354,560 B)、DEB 33+12 件、cram 31 本静的検出 | `worklog:2609,2617,2623,2645,2659,2719` |
| OCaml `dream` 個別抽出 | Status / Method / Formats 一致 | 13 件 (371 行) / 4 件 (53 行) / 4 件 (33 行, 562 B) 一致 | `worklog:629,647,2175` |
| OCaml `ocaml-cohttp` (`7237b391`) | Bytebuffer / Nix オフライン検証 | 8 チェックポイント (16 行) 一致、293 パス (NAR 3,359,120,048 B)、Eio 1,248 / devShell 1,527 dry-run exit 0 | `worklog:751,1959,2105,2111,2119` |
| OCaml `ocaml-containers` (`89c581be`) | ソース / 媒体規模 | 327 blob 一致、OCaml 5.4.1 1,457 件 USTAR (224,491,520 B) + bootstrap 4 件 (29,685,760 B) | `worklog:2543,2569,2591` |
| Idris 2 `idris2-array` (`81a943b0`) | CI Node 参照 / 112 入力候補 / 回帰 | 参照 125 properties (8 groups, `-n 1000`) 通過。候補 35.055 s lowering 到達、47.252 s `All/Manual.idr:14:20` 停止（120 s 上限内）。関連回帰 9/9 通過 | `worklog:1487,2355,2405,2709`, `gemini-handoff.md:30` |
| Idris 2 `idris2-parser` (`9decb99f`) | Chez 参照 / 51 入力候補 | 5 入口（Core 6, TSV 4, TOML 7, WebIDL 11, Show 15）通過、JSON 15/15。候補 6.13 s、`Derive.idr:553:11` 停止 | `worklog:1575,1621,1841` |
| Idris 2 `idris2-sop` (`1e01b67a`) | Node 参照 / `%runElab` 件数 | 参照 `2/0`、候補 `NP.idr:391:1` 停止。84 ファイルに `%runElab` 29 箇所 | `worklog:1873,2733` |
| Haskell `parsec` (`6845fdd1`) | `issue127` / [ADR 0250](../adr/0250-stop-haskell-computation-at-safepoints.md) 対照 | `issue127` 引数 `1` と `1000000` とも `Right ()` 一致。`0216` 3/3 通過、`0250` 段 1 赤対照 2000 ms timeout vs 明示 yield 334 ms | `worklog:160,817,2593,2601` |
| Scala 3 `scalacheck` (`0f4e6570`) | 公開 CI / 生成ソース | CI `49312590722` worker 1/4 とも 436/436。生成ソース 3 件 USTAR（SHA-256 `5791da12...`）、JDK 8 major 52 互換確認 | `worklog:2647,2761,2763` |
| F# `FsCheck` (`1ef52cfc`) | 入口 / 参照媒体 | 5 入口（MTP 3, VSTest 2）、Linux 参照媒体 222 件 (368,025,600 B) | `worklog:2597,2661,2741` |

## 詳細と再現

主要テストの再現コマンドは次のとおりである（専用 worktree `.worktrees/adr-upstream-library-compat` で実行）。

```bash
# Runner 自己テスト
scripts/run-upstream-tests.sh --self-test
scripts/run-upstream-tests.sh --self-test root_adr0373_i4
scripts/run-upstream-tests.sh --self-test root_adr0373_i4 --ignored
scripts/run-upstream-tests.sh --self-test --ignored \
  root_adr0357_i5_records_both_runtime_stages \
  root_adr0358_i5_i6_a6_confines_approved_children_and_stops_the_group \
  root_adr0370_i1_a1_checks_descendant_arguments

# Idris 2 通常回帰（固定 libpeghs b4d5179 指定）
cargo test --offline --manifest-path languages/idris2/Cargo.toml \
  --test list_literals --test constructor_arity --test type_functions
```

`koka-fixed-passing-replay/comparison.tsv`（親ディレクトリ直下）はネストされた Seatbelt 拒否時の別試行で `1/1` を記録しており、正式通過 3 本の根拠は `koka-fixed-passing-replay/seatbelt/comparison.tsv` である（`worklog:2173`）。

## 限界

- **単発計測**: すべての所要時間は 1 回実行の値であり、ばらつき、ウォームアップ、キャッシュ有無の厳密な統計評価は未実施である。
- **未実行の比較**: `compkoka` の固定 C 参照（Koka 3.0.4/3.1.3/3.2.2）、`util-kk` の公式 `docs-fresh`、およびライブ Linux ゲスト上での上流テスト実行は未実施である。
- **非管理の生ログ**: `.wip/upstream-completion/` および `docs/research/upstream-library-compat-worklog.md` は Git 除外領域（専用 worktree 内）にあり、別マシンからは再現できない。
- **ブランチ差分**: 本計測は `work/adr-upstream-library-compat`（`eca6033b`、追跡済み 68 ファイル変更と未追跡 60 ファイル）上の値であり、`origin/main`（`cbc90e79`）での同一計測値は未確認である。

## 参考文献

- [P1] Codex 作業引き継ぎメモ: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/gemini-handoff.md`（2026-12-30 21:15、Git 除外）。
- [P2] 固定 120 本台帳: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/finalized.tsv`（2026-12-30 21:12、Git 除外）。
- [P3] 作業ログ: `.worktrees/adr-upstream-library-compat/docs/research/upstream-library-compat-worklog.md`（2,769 行、2026-12-30 21:15、Git 除外）。
- [P4] Koka 正式通過リプレイ: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/koka-fixed-passing-replay/seatbelt/comparison.tsv` および `revalidated-artifacts.tsv`（Git 除外）。
- [P5] Runner 自己テスト出力: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/runner-current/{summary.stdout,self-test.stdout,cgroup-self-test.stdout,seatbelt-self-test.stdout}`（Git 除外）。
- [P6] 関連研究記録: [2026-12-30-codex-upstream-compat-handoff-and-adr-outcomes.md](../research/2026-12-30-codex-upstream-compat-handoff-and-adr-outcomes.md)。
- [P7] `origin/main` 既存 ADR: [ADR 0074](../adr/0074-koka-type-alias-expansion.md)、[ADR 0116](../adr/0116-idris2-stdlib-100-percent-compilation.md)、[ADR 0250](../adr/0250-stop-haskell-computation-at-safepoints.md)、[ADR 0346](../adr/0346-give-int-constants-the-type-of-the-other-branches.md)。
