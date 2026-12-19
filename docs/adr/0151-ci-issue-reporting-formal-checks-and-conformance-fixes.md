# ADR 0151: CI 失敗および予算違反の Issue 起票接続、形式検証の自動化、および適合性監査指摘の是正

Status: accepted-pending

## 文脈

2026-12-19 に実施した適合性監査（[2026-12-19-conformance-audit.md](../audits/2026-12-19-conformance-audit.md)）において、CI の issue 記録機構未接続、Windows リリース配布物の不足、形式検証の CI 未組込み、および複数の文書と実装の乖離が確認された。
とりわけ、`dotfiles ADR 0166` が定める「自動で確かめる受けいれ条件を `budget-check --report-from` と `report-ci-failure` につないで issue で追う」仕組みが `mimoid` にはまだ存在せず、`docs/scala3/budgets.md` や定期実行ワークフローの失敗も放置され得る状態にある。

さらに、現行コードと設定には ADR 間の不整合も積み上がっている。
`docs/adr/0001-ci-docs-only-and-time-budget.md:66` は `--report-from` による自動起票を実装しないこととしており、`.github/workflows/docs.yml:24` は `ADR 0033` を更新せずに `adr-guard` を `v0.18.0` へ上げており、`.github/workflows/compiler-release.yml` とリリース用スクリプト群は `ADR 0122 A3` の Windows アーカイブを添付対象から落としている。
加えて、`README.md`、`README.ja.md`、`docs/specifications.md`、`docs/roadmap.md`、`docs/budgets.md`、`docs/lean-dependencies-multithreaded.md`、およびテスト命名に複数のずれが残っている。

本 ADR（ベースコミット `62d03302dff876ede46062a77f1f4e9089e2d7fb`）は、2026-12-19 適合性監査で報告された全 10 件の ADR 違反と全 5 群の予算整合指摘を対象とし、CI への issue 起票ワークフロー接続、Lean 4 および TLA+ 検証の CI 組み込み、Windows リリース配布の再整合、文書および予算表の同期、ならびにテスト命名と冪等性検査の是正を定める。

## 調査した事項

### 1. `budget-check --report-from` と `report-ci-failure` の未接続および `ADR 0001` との矛盾

`.github/`、`bin/`、`docs/` を走査した結果、`report-ci-failure` の呼び出しは 0 件であり、`budget-check` の呼び出しは `bin/check-ci-budget:5` の `--measure-to` のみであった。
`ci.yml:81,144,323,408,467` がチェックアウトしている `tett23/dotfiles` はコミット `de920769ddbc414c2c3ac4abf00e0370ab1d1356` に固定されており、同リビジョン後の `bin/report-ci-failure` を含んでいない。
また、`docs/adr/0001-ci-docs-only-and-time-budget.md:66` は「`budget-check --report-from` を使った GitHub Issue への自動起票ジョブの追加」を `実装しないこと` に置いているため、`dotfiles ADR 0166` に従うには `ADR 0001` の該当部分を明示的に `superseded` 化する必要がある。

予算一覧と数値条件の現状は次のとおりである。

- `docs/budgets.md:5`: ADR 列が `superseded` 済みの `[ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md)` のみを参照し、`<= 300` を継承した [ADR 0005](0005-golem-style-docs-ci-skip.md) を併記していない。
  また、指標欄も `adr`、`rust`、`languages` の 3 系統と記しているが、実際には `adr` は `.github/workflows/docs.yml:16` へ分離され、`ci.yml` で `bin/check-ci-budget` を呼ぶジョブは `changes`（`87` 行）、`rust`（`150` 行）、`languages`（`329` 行）、`haskell-e2e`（`414` 行）、および `koka-e2e`（`473` 行）の 5 系統である。
- `docs/budgets.md:6`: `bin/skipped-tests-count` は現在 `0 <= 0` で適合しているが、`--report-from` に接続されていない。
- `docs/scala3/budgets.md:5-6`: `bin/scala3-parse-ms`（`<= 45000`）と `bin/scala3-parse-mib`（`<= 1536`）を定義しているが、ADR 列に `I2` と `A2` の番号がなく、どのワークフローからも実行されていない。
  なお、`ADR 0073:56` の初期案（`5000 ms` と `512 MiB`）は採択時に確定する案であり、確定値は `docs/scala3/budgets.md` 側にある。
- `docs/budgets.md` 未登録または CI 未接続の数値と比較条件: `ADR 0007 A1` と `ADR 0015 I4` と `ADR 0021 A2`（AArch64 `mem_insns <= 1160`）、`ADR 0029 A3`（Wasm サイズ `<= 14000 B`）、`ADR 0053 A3` と `ADR 0067 A3`（6 ワークロード 5 回中央値 `<= 1.10x`、なお `docs/benchmarks/2026-12-16-adr0053-uniform-values.md:28-43` では 12 項目中 11 項目が `1.31x` から `9.58x` であり静かな環境での再計測を要する）、`ADR 0098 A3`（100k 要素 SIMD 高速化）、`ADR 0105 A2`（未計測差分 `< 10%`）、`ADR 0131 A2`（`__mimoid_heap_in_use()` 増加 `0 B`）、ならびにベンチマーク比較または CI 成功を条件とする `ADR 0008 A2`、`ADR 0106 A1`、`ADR 0111 A2`、`ADR 0115 A2`（`64/64`）、`ADR 0116 A2`（`150/150`）、`ADR 0122 A2/A3/A4`、`ADR 0124 A2`、`ADR 0125 A2`、`ADR 0126 A2`、`ADR 0127 A2`、`ADR 0132 A2` が存在する。

### 2. Lean 4 と TLA+ 形式検証の CI 未組込みおよび依存文書ずれ

`lean-toolchain:1` は `leanprover/lean4:v4.7.0` を指定し、`formal/` 配下の 5 つの `.lean` ファイル（`TerminationCore.lean`、`McorePassesTermination.lean`、`MssaPassesTermination.lean`、`BackendLoweringTermination.lean`、`MultithreadedSafety.lean`）はすべて `lean` 単体実行で終了コード `0`、`sorry` と `admit` と `sorryAx` のコード出現 `0` 件であることを確認済みである。
しかし、`.github/workflows/ci.yml` と `.github/workflows/nightly.yml` のいずれにも Lean 4 の型検査および `formal/MultithreadedRcAndThunk.tla`（`formal/MultithreadedRcAndThunk.cfg`）の TLC モデル検査を実行するジョブがない。

また、`docs/lean-dependencies-multithreaded.md` の行番号が実証明追加後の `formal/MultithreadedSafety.lean` とずれている。
具体的には、公理 4 件の参照（`docs/lean-dependencies-multithreaded.md:16-19`）が `:168`、`:284`、`:294`、`:311` と書かれているのに対し実体は `:176`、`:292`、`:302`、`:319` であり、定理 4 件の参照（`:56,60,64,68`）が `:424`、`:432`、`:441`、`:456` と書かれているのに対し実体は `:1013`、`:1022`、`:1035`、`:1050` であり、補題表（`:78-90`）も実証明前の行番号（`:321-414`、実体は `:853-1002`）のまま残っている。

### 3. `adr-guard v0.18.0` 更新の記録漏れ

コミット `c7feb32294c1d02eb1163a70610ae49e561accbb` は `.github/workflows/docs.yml:24` を `tett23/adr-guard@v0.18.0` へ更新したが、`docs/adr/0033-update-adr-guard-to-v0.14.0.md` を `superseded` にせず、`README.md:68`、`README.ja.md:69`、および `docs/specifications.md:520` も `v0.14.0` のまま残している。

### 4. Windows リリース配布物と `README` のターゲット記載漏れ

`ADR 0122 A3`（`docs/adr/0122-windows-target-ci-release-and-nightly.md:33,97`）および `docs/specifications.md:506-507` は、Windows 向けアーカイブ `.zip` に `emetc` と 6 言語フロントエンドを収録して配布することを定めている。
しかし、実際の配布機構には 3 箇所の欠落がある。

- `.github/workflows/compiler-release.yml:121-129` は `mimoid.exe` と `mimoid.wasm` だけをビルドして格納しており、`emet-parse.exe`、`emetc`、および 6 言語フロントエンドを含まない（コメントには上流 `build-peghs.sh` が Linux と macOS のみ対応する旨が記されている）。
- `scripts/stage-compiler-release.sh:24-43` は `aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` の `.tar.gz` だけを検証して `SHA256SUMS` を作っている。
- `scripts/attach-compiler-release.sh:35-36,49-51,71-83` は上記 2 ホストの `.tar.gz` と `SHA256SUMS` だけをリリースノートに記載しアップロードして再検証しており、`mimoid-$tag-x86_64-pc-windows-msvc.zip` を無視している。

さらに、`README.md:13,48-56,94-96` と `README.ja.md:13,48-56,99-101` は第 1 級ターゲットを 7 個（`x86_64-pc-windows-gnu` と `x86_64-pc-windows-msvc` が欠落）とし、リリース配布ホストも Apple Silicon macOS と x86-64 Linux のみ記載している。

### 5. `docs/specifications.md` と `docs/roadmap.md` の不整合

`docs/specifications.md` には 4 点の不整合がある。
第一に、`accepted-pending` のままの `ADR 0095`（`:133,141`）、`ADR 0142`（`:210,240`）、および `ADR 0060`（`:448-459`）を未遷移注記なしで現行仕様として記載している。
第二に、`docs/specifications.md:450` が「同じ ADR の Haskell の再エクスポート（`module M (module N)`）は、まだ読まない。」と書いているのに対し、`languages/haskell/tests/e2e.rs:1229,1238,1262` には `adr0060_i1_haskell_module_reexport_parses`、`adr0060_i1_i2_haskell_module_reexport_runs`、および `adr0060_i2_haskell_module_reexport_alias_types_and_lib_symbols` が実装済みで存在する。
第三に、`docs/specifications.md:212-230` の標準ライブラリ表が `:220`（`Data.Text.Lazy`）と `:227`（`Data.Array.Unboxed`）のあいだに散文段落 `:222-226` が挟まったことで分断されている。
第四に、`docs/specifications.md:520` が CI を「`docs.yml` と `ci.yml` の 2 ワークフローで構成する」と記載しているが、実ディレクトリ `.github/workflows/` には `ci.yml`、`compiler-release.yml`、`docs.yml`、`nightly.yml`、および `official-tests.yml` の 5 ファイルが存在し、`official-tests.yml` が `518-524` 行の CI 節から漏れている。

また、`docs/roadmap.md:20-24,28` は既に `accepted` かつ実装完了した `ADR 0102`（Lean コンパイラ停止性証明、`docs/lean-dependencies-termination.md:8`）および `ADR 0103`（マルチスレッド動作保障証明、`docs/lean-dependencies-multithreaded.md:8`）を未着手として残置し、`ADR 0095` の遷移条件も完了待ちのままにしている。

### 6. `ADR 0087` 冪等性テストおよび `adrNNNN_i<k>_` 命名逸脱

適合性監査の走査により、`accepted` ADR のテスト追跡性に 3 点の不足が見つかった。
第一に、`ADR 0087` は `scripts/fetch-lang-libs.sh:43-46,220-223` で `.fetched-rev` による冪等性を実装しているものの、専用テストが不在である（`ADR 0087` 参照は `scripts/fetch-lang-libs.sh:2` のコメントのみ）。
第二に、宣言済み不変条件 `I*` が `fn adrNNNN_*` の `_i<k>` トークンに現れない `accepted` ADR が 40 件（`fn adrNNNN*` 自体が無い 11 件を除く 29 件、例として `0026`、`0046`、`0049`、`0067`、`0073`、`0086`、`0088`、`0109`、`0112`、`0114`、`0120`、`0136`）存在する。
なお、これら 29 件が別名関数や統合テストで実質検証されているかの個別突き合わせは未確認である。
第三に、`^adr\d{4}_(i|a)\d+` に合わない `fn *adr*` が 78 件見つかり、うち非テスト補助関数を除いても `languages/ocaml/tests/e2e.rs:832`（`adr0052_unknown_module_is_reported_and_stdlib_is_skipped`）、`languages/idris2/tests/adr0057.rs:179`（`adr0057_type_and_erased_arguments_are_not_passed`）、`languages/scala3/tests/adr0070.rs:189`（`adr0070_cross_file_class_inheritance_and_var_field`）、`languages/scala3/tests/adr0071.rs:186`（`adr0071_companion_implicit_scope_and_implicit_val_def`）、`crates/mimoid-ir/src/mcore.rs:12780`（`adr0124_mcore_inline_hint_and_closure_saturation`）、および `crates/mimoid-ir/tests/adr0125.rs:19`（`adr0125_ir_force_stripped_and_utuple_usum_fused`）など複数のテスト関数で `_i<k>` 番号が抜けている。

## 実装すること

### 1. Issue 自動起票機構（`budget-check --report-from` と `report-ci-failure`）および全予算の接続

まず、`docs/adr/0001-ci-docs-only-and-time-budget.md` の `Status` 行へ本 ADR による部分置換メタデータ（`"part":"budget-check --report-from による自動 issue 起票の見送り"`）を追記し、`ADR 0001:66` の除外規定を解除する。
次に、`.github/workflows/ci.yml` で参照している `tett23/dotfiles` の固定コミット SHA を、`bin/budget-check` と `bin/report-ci-failure` の双方を含む最新コミット SHA へ更新する。

さらに、`dotfiles ADR 0166` の計測と報告の分離規則に従い、以下の 3 つの報告経路を新設する。

- **予算報告ワークフロー（`.github/workflows/budget-report.yml`）**: `on.workflow_run` で `CI` と `Nightly verification` の `completed`（ただし実行全体が `cancelled` でなく、既定ブランチの実行のみ、かつ `workflow_dispatch` を許可）を受け、`contents: read`、`issues: write`、および `actions: read` の権限のみで固定 `tett23/dotfiles` をチェックアウトし、計測ジョブがアップロードした `--measure-to` 結果アーティファクトに対して `.dotfiles/bin/budget-check --report-from` を実行する。
  これにより、`ci.yml` の 5 系統（`docs/budgets.md`）および `nightly.yml` 側の夜間予算（`docs/scala3/budgets.md` および新設する `docs/budgets-nightly.md`）の違反を自動で `budget-violation` issue へ記録する。
- **定期 CI 報告ワークフロー（`.github/workflows/report-ci-failure.yml`）**: `on.workflow_run` で `Nightly verification` と `Official Tests (Full)` の `completed`（実行全体が `cancelled` でなく、既定ブランチの `schedule` または `workflow_dispatch` のみ）を監視し、`contents: read`、`issues: write`、および `actions: read` のみで `.dotfiles/bin/report-ci-failure --run "$RUN_ID" scheduled` を実行して `ci-failure` issue へ記録する。
  これにより、`ADR 0115 A2`、`ADR 0116 A2`、`ADR 0122 A4`、`ADR 0133`、`ADR 0102`、および `ADR 0103` の夜間失敗を漏れなく追跡する。
- **配布検証およびベンチマーク比較報告**: `compiler-release.yml` のリリース資産検証で失敗した項目をファイルへ書き出して `bin/report-ci-failure release "$TAG" "$FAILURES_FILE"` で報告する分離ジョブを置き、あわせて比較条件を持つ ADR 向けに `.github/workflows/bench-compare.yml`（`workflow_dispatch` で `base`、`head`、`adr_name` を受け取り比較し、未達時に `bin/report-ci-failure bench "$ADR_NAME" "$FAILURES_FILE"` を実行）を設ける。

あわせて、`accepted` ADR の数値予算を次のように整理して登録する。

| 対象 ADR | 閾値と指標 | 配置と検証方法 |
| --- | --- | --- |
| `ADR 0001 A2`、`ADR 0005 A3`、`ADR 0113 A1` | `CI <= 300 s`、skip `<= 0` | `docs/budgets.md` 継続、`ci.yml` の 5 系統から `--measure-to`、PR と `main` で `budget-report.yml` 連携 |
| `ADR 0073 I2, A2` | Scala 3 100 KB `<= 45000 ms`、`<= 1536 MiB` | `docs/scala3/budgets.md` の ADR 列へ `I2, A2` を追記し、`nightly.yml` で `--measure-to` して `budget-report.yml` へ連携 |
| `ADR 0007 A1`、`ADR 0015 I4`、`ADR 0021 A2` | AArch64 `workloads.json` `mem_insns <= 1160` | `docs/budgets-nightly.md` と `bin/aarch64-mem-insns` を新設し、`nightly.yml` で計測して `budget-report.yml` へ連携 |
| `ADR 0029 A3`、`ADR 0131 A2` | `workloads.json` Wasm `<= 14000 B`、`__mimoid_heap_in_use()` 増加 `<= 0 B` | `docs/budgets-nightly.md` と `bin/workloads-wasm-bytes` および `bin/adr0131-heap-delta` を新設し、`nightly.yml` で計測 |
| `ADR 0008 A2`、`ADR 0053 A3`、`ADR 0067 A3`、`ADR 0098 A3`、`ADR 0105 A2`、`ADR 0106 A1`、`ADR 0111 A2`、`ADR 0124 A2`、`ADR 0125 A2`、`ADR 0126 A2`、`ADR 0127 A2`、`ADR 0132 A2` | ベースライン比較条件（`<= 1.10x`、未計測差分 `< 10%` 等） | `bench-compare.yml` により固定 2 コミット比較を実行し、未達時は `bin/report-ci-failure bench` で issue 化（特に `ADR 0067 A3` は静かな環境で再計測して記録） |

### 2. Lean 4 と TLA+ 形式検証の CI および夜間検証への組み込み

`.github/workflows/ci.yml` に `formal` ジョブ（`changes` ジョブで `formal/**` または `lean-toolchain` が変更された場合のみ起動）を追加し、`nightly.yml` に毎晩実行する `formal-nightly` ジョブを追加する。
同ジョブは `elan` により `lean-toolchain`（`leanprover/lean4:v4.7.0`）を導入して `formal/` 配下全 5 ファイルに対して `lean <file>` を実行し、コメントを除くコード内の `sorry`、`admit`、`sorryAx` が 0 件であること、および `#print axioms` の結果が標準公理と設計公理のみであることを検査する。
さらに、`formal-nightly`（および `formal/*.tla` や `.cfg` の変更時）には TLC 2.19（`tla2tools.jar`）を実行して `formal/MultithreadedRcAndThunk.tla` と `MultithreadedRcAndThunk.cfg`（`CHECK_DEADLOCK TRUE`）に反例がないことを検証し、失敗時は `report-ci-failure.yml` が `ci-failure` issue を起票する。
`scripts/ci/needs-build.sh` は `formal/**` と `lean-toolchain` だけの変更時に `build=false` と `formal=true` を返すよう更新し、Rust ビルドを不要に走らせない。

### 3. `adr-guard v0.18.0` 更新の記録と文書同期

`docs/adr/0033-update-adr-guard-to-v0.14.0.md` の `Status` を `superseded [{"by":["docs/adr/0151-ci-issue-reporting-formal-checks-and-conformance-fixes.md"],"part":"adr-guard のバージョン指定"}]` へ更新する。
あわせて、`README.md:68`、`README.ja.md:69`、および `docs/specifications.md:520` の記述を `adr-guard v0.18.0` へ同期する。

### 4. Windows リリース配布物と `README` の再整合

`scripts/stage-compiler-release.sh`（`24-43` 行）と `scripts/attach-compiler-release.sh`（`35-83` 行）を更新し、`mimoid-$tag-x86_64-pc-windows-msvc.zip` と `.zip.sha256` を検証対象、`SHA256SUMS` 生成対象、リリースノート記載、リリース下書きアップロード、および再ダウンロード比較対象へ追加する。
また、`.github/workflows/compiler-release.yml` の Windows ビルド段（`108-136` 行）では、`mimoid.exe` と `mimoid.wasm` に加えて `emet-parse.exe` と `emetc`（Emet ドライバ）をビルドして `.zip` に同梱する。
一方、6 言語フロントエンド（`mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}`）については、上流 `libpeghs` の `build-peghs.sh` が Windows を支援するまでの移行措置として、`ADR 0122` の `Status` へ `A3` の Windows 同梱範囲に関する部分置換を記録するか、または `libpeghs` Windows 対応と同期して 6 言語 `.exe` を追加し、`docs/specifications.md:506-509` には両プラットフォームで実在する正確な同梱内容と `SHA256SUMS` 対象を明記する。

さらに、`README.md:13,48-56,94-96` と `README.ja.md:13,48-56,99-101` を更新し、第 1 級ターゲット 9 環境（`x86_64-pc-windows-gnu` と `x86_64-pc-windows-msvc` を追加）と Windows x86-64 向けリリース配布物（`.zip`）を記載する。

### 5. `docs/budgets.md`、`docs/roadmap.md`、`docs/specifications.md`、および `docs/lean-dependencies-multithreaded.md` の同期

- `docs/budgets.md:5`: ADR 列を `[ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md), [ADR 0005 A3](adr/0005-golem-style-docs-ci-skip.md)` へ修正し、指標説明を `ci.yml` で実際に `bin/check-ci-budget` を呼ぶ 5 系統（`changes`、`rust`、`languages`、`haskell-e2e`、`koka-e2e`）へ更新する。
- `docs/roadmap.md:20-24,28`: 既に `accepted` で実装完了した `ADR 0102` と `ADR 0103` の項目を削除して完了済み仕様を `docs/specifications.md` に反映し、`:28` の `ADR 0095` 遷移条件から「証明未着手」の記述を外して `ADR 0095 A1` 照合のみを残す。
- `docs/specifications.md`: `:133,141`（`ADR 0095`）、`:210,240`（`ADR 0142`）、および `:448-459`（`ADR 0060`）について、`accepted-pending` のまま残るものには試行中または仮実装である旨を明記する（あるいは各 ADR の受けいれ条件確認後に別 PR で `accepted` へ遷移する）。
  同時に、`:450` の誤記（「同じ ADR の Haskell の再エクスポート（`module M (module N)`）は、まだ読まない。」）を削除して既存実装を正しく記述し、`:212-230` で表を分断している散文 `:222-226` を表の後へ移動して Markdown 表を修復し、`:520` のワークフロー数記述を `.github/workflows/` 内の全構成（`docs.yml`、`ci.yml`、`nightly.yml`、`official-tests.yml`、`compiler-release.yml`、および新設する `budget-report.yml`、`report-ci-failure.yml`、`bench-compare.yml`）へ更新する。
- `docs/lean-dependencies-multithreaded.md`: `:16-19` の公理行番号を `:176`、`:292`、`:302`、`:319` へ、`:56,60,64,68` の定理行番号を `:1013`、`:1022`、`:1035`、`:1050` へ、`:78-90` の補題行番号を `:853-1002` の実位置へそれぞれ更新する。

### 6. `ADR 0087` 冪等性テスト追加と `adrNNNN_i<k>_` 命名規則の是正

`scripts/test-lang-libs.sh`（または `scripts/ci/test.sh` の一部）を新設し、一時作業コピー上で `scripts/fetch-lang-libs.sh` を連続実行した際に 2 回目が `.fetched-rev` により再取得をスキップすること（`adr0087_i3_fetch_lang_libs_is_idempotent`）と、`git ls-files` に `NOTICE` 以外の標準ライブラリファイルが含まれないこと（`adr0087_i1_untracked_stdlib_files`）を自動検証して `ci.yml` の `changes` ジョブで毎回実行する。

また、`scripts/ci/check-adr-tests.sh`（ADR 不変条件と `adrNNNN_i<k>_` テスト名の整合検査）を用意し、番号なし命名になっている既存テスト関数群（`languages/ocaml/tests/e2e.rs:832`、`languages/idris2/tests/adr0057.rs:179`、`languages/scala3/tests/adr0070.rs:189`、`languages/scala3/tests/adr0071.rs:186`、`crates/mimoid-ir/src/mcore.rs:12780`、`crates/mimoid-ir/tests/adr0125.rs:19`、および同種の残余テスト）の本文を各 ADR の不変条件と突き合わせたうえで `adrNNNN_i<k>_...` 形式へ改名し、29 件の欠落候補 ADR についても不足分テストの補完または対応記録を残す。

## 実装しないこと

- 既存の `docs/benchmarks/` および `docs/audits/` 配下の過去記録ファイルの改変（`docs/` 構成規則による変更不可原則を守るため、`2026-12-17-adr0098-auto-simd.md:14` の再現コマンド表記を含め既存記録は書き換えない）。
- `ADR 0060`、`ADR 0095`、`ADR 0142` のステータスを本 ADR の PR 内で無検証のまま `accepted` へ一括変更すること（各 ADR の受けいれ条件確認を伴う個別遷移として扱う）。
- 上流 `tett23/peg-hs` リポジトリ側の `build-peghs.sh` 自体の改造（外部リポジトリの変更は本 ADR の外とする）。
- `docs/budgets.md` の `CI <= 300 s` 閾値および `skip <= 0` 閾値の緩和。

## 不変条件

- `I1`: `budget-report.yml` と `report-ci-failure.yml` は、監視対象ワークフローの実行全体が `cancelled` でなく、かつ既定ブランチの該当イベントで完了したときに限り動作し、`contents: read`、`issues: write`、`actions: read` 以外の権限やコードビルドを持たない。
- `I2`: `stage-compiler-release.sh` と `attach-compiler-release.sh` は、`aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` の `.tar.gz` に加えて `x86_64-pc-windows-msvc` の `.zip` と `.sha256` がすべて揃い `BUILD-COMMIT` が一致するときのみ終了コード `0` で通過し、いずれか 1 つが欠落または不一致なら非ゼロ終了する。
- `I3`: `formal` 検査スクリプトは、`lean-toolchain` に一致する Lean 4 で `formal/*.lean` 全 5 ファイルが終了コード `0` で型検査を通り、コード内に `sorry`、`admit`、`sorryAx` が 0 件であり、かつ `MultithreadedRcAndThunk.tla` の TLC 検査にエラーが 0 件であるときのみ成功する。
- `I4`: `adr0087_i3_fetch_lang_libs_is_idempotent` 検査は、キャッシュ済み `.fetched-rev` が一致する状態で `scripts/fetch-lang-libs.sh` を再実行した際に外部リポジトリからの再取得を行わず終了コード `0` で終了することを検証する。
- `I5`: 文書と参照の整合検査（`adr-guard`、`scripts/ci/docs-refs.sh`、および新設のテスト命名と行番号の検査）において、`docs/specifications.md` の表分断（`:212-230`）、`docs/lean-dependencies-multithreaded.md` の行番号ずれ、および `adrNNNN_i<k>_` 命名逸脱が 0 件である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `workflow_run.conclusion == 'cancelled'` の監視通知 | `budget-report.yml` と `report-ci-failure.yml` が起動せず issue を立てない | I1 |
| PR ブランチ上の `workflow_run` 完了通知 | 定期および夜間報告はスキップされる | I1 |
| Windows `.zip` または `.zip.sha256` を欠いた配布ディレクトリ | `stage-compiler-release.sh` が非ゼロ終了する | I2 |
| `BUILD-COMMIT` が一致する macOS、Linux、Windows の 3 アーカイブ | `stage-compiler-release.sh` が `SHA256SUMS` を生成し終了コード `0` を返す | I2 |
| `formal/*.lean` に 1 件の `sorry` を混入した入力 | `formal` 検査が非ゼロ終了する | I3 |
| 取得済み `.fetched-rev` が存在する状態での `fetch-lang-libs.sh` 2 回目実行 | ネットワークや `git archive` を呼ばず即座に成功する | I4 |
| 表の途中に散文が入った Markdown や `_i<k>` 欠落テスト名 | 整合検査が非ゼロ終了する | I5 |

## 受けいれ条件

- `A1`: `.github/workflows/budget-report.yml`、`.github/workflows/report-ci-failure.yml`、`.github/workflows/bench-compare.yml`、および `ci.yml` と `nightly.yml` の `formal` 検査と夜間予算計測が導入され、`ADR 0001` と `ADR 0033` の `superseded` 記録が `adr-guard check-status`、`check-numbers`、`links` を通過する。
- `A2`: `scripts/stage-compiler-release.sh` と `scripts/attach-compiler-release.sh` のテスト（`scripts/test-release-assets.sh` 拡張）が Windows `.zip` を含めて通過し、`compiler-release.yml` のワークフロー dispatch または PR チェックで 3 ホスト分のアーカイブ生成が成功する。
- `A3`: `docs/budgets.md`、`docs/budgets-nightly.md`、`docs/scala3/budgets.md`、`docs/specifications.md`、`docs/roadmap.md`、`docs/lean-dependencies-multithreaded.md`、`README.md`、および `README.ja.md` のすべてが監査指摘どおり同期され、対象スクリプトテストおよび全ワークスペーステストが通過する。
- `A4`: `budget-report.yml` の `workflow_dispatch` 実行および `bench-compare.yml` の実行（特に `ADR 0067 A3` 再計測）により、未達の予算または失敗した定期検証が `budget-violation` または `ci-failure` issue として記録される状態を確認する。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0151_i<番号>_` または `adr0151_a<番号>_` を先頭に付ける。

1. `adr0151_i1_workflow_report_guards_and_permissions`: ワークフロー定義検査スクリプトにより、`budget-report.yml` と `report-ci-failure.yml` の `permissions` が最小権限（`contents: read`、`issues: write`、`actions: read`）であること、および `cancelled` と非既定ブランチを除外する `if` 条件を持つことを確かめる。
2. `adr0151_i2_release_staging_includes_windows_zip`: `scripts/test-release-assets.sh` 内でモックの macOS `.tar.gz`、Linux `.tar.gz`、Windows `.zip` を生成し、3 ホスト揃った場合に `SHA256SUMS` に 3 行出力されて終了コード `0` になることと、Windows `.zip` や `.sha256` 欠落または `BUILD-COMMIT` 不一致時に非ゼロ終了することを確かめる。
3. `adr0151_i3_formal_lean_and_tla_check_gate`: `scripts/ci/check-formal.sh`（または相当の検査スクリプト）が全 5 `.lean` ファイルの型検査と `sorry`/`admit`/`sorryAx` ゼロ検査を通過し、ダミーの `sorry` 挿入時には非ゼロ終了することを確かめる。
4. `adr0151_i4_adr0087_fetch_lang_libs_idempotency`: `scripts/test-lang-libs.sh` 内で一時ディレクトリへモックの取得済み `.fetched-rev` とファイルを置き、`scripts/fetch-lang-libs.sh` が再取得せず即座に成功することを確かめる。
5. `adr0151_i5_docs_tables_lean_lines_and_test_names`: `docs/specifications.md` の標準ライブラリ表の連続性、`docs/lean-dependencies-multithreaded.md` の行番号一致、および全テストの `adrNNNN_i<k>_` 命名規則を検査し、違反があれば失敗することを確かめる。
6. 手動および CI 確認（`A1`、`A2`、`A4`）: PR 上で `docs.yml` と `ci.yml`（`formal` を含む）が通ること、マージ後に `budget-report.yml`、`nightly.yml`、`compiler-release.yml`、および `bench-compare.yml`（`ADR 0067 A3` 再計測）が期待どおり動作し、未達項目に自動 issue が立つことを確かめる。

## トレードオフ

### 利点

- 適合性監査で見つかった高優先度 2 件（Windows 配布物欠落と `budget-check`/`report-ci-failure` 未接続）から低優先度の文書整合までを一つの是正計画として閉じることで、以降の ADR 採択判定（`dotfiles ADR 0166`）を機械的に運用できる。
- 重い計測（Scala 3 100 KB 解析、AArch64 命令数、`workloads.json` サイズ、Lean/TLC 夜間全量検査）を `nightly.yml` と `docs/budgets-nightly.md` および `docs/scala3/budgets.md` へ分離するため、通常 PR の `ci.yml` 300 秒予算を圧迫しない。

### リスクと緩和策

- 78 件の `fn *adr*` 検出対象と 29 件の欠落候補 ADR のテスト命名整理は、非テスト補助関数と統合テストの個別精査を伴うため作業量が増える。
  これに対しては、まず実テスト関数と確認できた箇所から `adrNNNN_i<k>_` へ改名し、29 件の未確認分はチェックリストに沿って段階的に検証と補完を進める。
- 6 言語フロントエンドの Windows ビルドは上流 `tett23/peg-hs` の `build-peghs.sh` 対応状況に依存する。
  本 ADR では `emetc` と `mimoid.exe` を即座に同梱し、6 言語 `.exe` の追加可否だけを切り分けて `ADR 0122 A3` と仕様書の記載を事実と一致させることで虚偽記載を防ぐ。

## 参考文献

- [2026-12-19 ADR および予算適合性監査](../audits/2026-12-19-conformance-audit.md)
- `tett23/dotfiles ADR 0166`（`docs/adr/0166-accept-adrs-with-measured-conditions.md`、`bin/budget-check`、`bin/report-ci-failure`）
- [ADR 0001](0001-ci-docs-only-and-time-budget.md)、[ADR 0005](0005-golem-style-docs-ci-skip.md)、[ADR 0007](0007-native-linear-scan-regalloc.md)、[ADR 0021](0021-mutable-arrays-loops-and-exceptions.md)、[ADR 0029](0029-reachable-abi-manifest-ctors.md)、[ADR 0033](0033-update-adr-guard-to-v0.14.0.md)、[ADR 0036](0036-seven-language-compiler-release-assets.md)
- [ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md)、[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md)、[ADR 0067](0067-uniform-value-comparisons-and-exactint-ops.md)、[ADR 0073](0073-scala3-parser-budget-and-java-library-replacement.md)、[ADR 0087](0087-fetch-language-stdlibs-and-cache-in-ci.md)、[ADR 0095](0095-multithreaded-concurrent-runtime.md)、[ADR 0098](0098-general-loop-auto-simd-vectorization.md)
- [ADR 0102](0102-lean-compiler-termination-proofs.md)、[ADR 0103](0103-multithreaded-safety-proofs.md)、[ADR 0105](0105-compile-speed-and-crate-splitting.md)、[ADR 0113](0113-zero-skipped-tests-budget.md)、[ADR 0122](0122-windows-target-ci-release-and-nightly.md)、[ADR 0131](0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md)、[ADR 0142](0142-prelude-scanl-and-overloaded-strings-patterns.md)
- `dotfiles ADR 0124`（不変条件と受けいれ条件およびテスト名の規則）
