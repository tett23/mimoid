# ADR・予算適合性監査（2026-12-19）

- 日付: 2026-12-19
- 読んだコミット: `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`
- 範囲: リポジトリ全体（読み取り専用）
- 使ったモデル: `tier1`（`Gemini 4 Carbon` / `pro`）
- 指定した推論の強さ: 指定なし
- `tier1` の報告した推論の強さ: 指定なし（`tier1` 既定値で実行。プロンプトおよびツール出力からはモデル内部の厳密な effort パラメータ値は取得不可）
- 監査前後の作業ツリー: 変化なし（`git status --porcelain=v1 --untracked-files=all`・`git rev-parse HEAD`・`git stash list`・`git diff HEAD --binary | shasum`・`git ls-files -o --exclude-standard -z | xargs -0 shasum` の 5 コマンドすべて完全一致）

---

対象コミット: `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`（範囲: リポジトリ全体、読み取り専用）

- ADR 集計（`docs/adr/[0-9]*.md` 全 141 件、`0001..0143`、欠番 `0037`・`0055`）: `accepted` 121 件、`accepted-pending` 3 件（`0060`, `0095`, `0142`）、`superseded` 9 件（`0001`, `0006`, `0009`, `0011`, `0019`, `0023`, `0051`, `0052`, `0053`）、`discarded` 8 件（`0038`–`0043`, `0045`, `0047`）。
- 検査コマンド結果: `adr-guard check-status && adr-guard check-numbers && adr-guard links` 終了コード `0`（`ADR_GUARD_OK`）。`./bin/skipped-tests-count` 出力 `0`（終了コード `0`）。`sh scripts/ci/docs-refs.sh && sh scripts/ci/test.sh && sh scripts/test-ci-docs-only.sh && sh scripts/test-ci-budget.sh` 終了コード `0`（`CI_SCRIPTS_OK`）。`sh scripts/test-official-tests.sh && sh scripts/test-popular-libs.sh && sh scripts/test-release-assets.sh` 終了コード `0`（`OTHER_SCRIPTS_OK`）。`lean formal/*.lean`（5 ファイル）すべて終了コード `0`。

### ADR 違反

1. **[高] Windows リリース配布物のビルド不足・添付スクリプト未対応・仕様書不一致**
   - 観点: 実装すること / 受けいれ条件 / 仕様書と実装の整合
   - 根拠:
     - `docs/adr/0122-windows-target-ci-release-and-nightly.md:33,97`（`accepted`, `A3`）: `.github/workflows/compiler-release.yml` が `windows-latest` で `mimoid.exe`・`emet-parse.exe`・`mimoid.wasm` および各言語フロントエンドをビルドし、配布アーカイブ（`.zip`）と `.sha256` を生成する。
     - `.github/workflows/compiler-release.yml:121-129`: Windows では `mimoid.exe` と `mimoid.wasm` のみビルド・コピーしており、`emetc.exe`・`emet-parse.exe` および 6 言語フロントエンドは未ビルド（コメントで上流 `build-peghs.sh` が Linux/macOS のみ対応と記載）。
     - `scripts/stage-compiler-release.sh:24-43`: 検証・`SHA256SUMS` 生成対象が `aarch64-apple-darwin` と `x86_64-unknown-linux-gnu` の `.tar.gz` のみ。
     - `scripts/attach-compiler-release.sh:35-36,49-51,71-83`: リリースノート記載・添付・再ダウンロード検証の対象が上記 2 ホストの `.tar.gz` と `SHA256SUMS` のみで、`mimoid-$tag-x86_64-pc-windows-msvc.zip` と `.sha256` はリリース下書きへ添付されない。
     - `docs/specifications.md:506-507`: `x86_64-pc-windows-msvc` 向けに `.zip` を配布し「各アーカイブには Emet の `emetc` と補助ファイル、および `mimoid-{hs,scala3,ocaml,fsharp,koka,idris2}` が含まれる」と記載している。
   - 何が問題か: `ADR 0122 A3` が未達であり、Windows 向けアーカイブは `attach` ジョブでリリースへ添付されず、`docs/specifications.md:506-507` も実際の配布物内容と食い違っている。

2. **[高] 自動で確かめる受けいれ条件の issue 記録機構（`budget-check --report-from` / `report-ci-failure`）への未接続**
   - 観点: 自動で確かめる条件の issue 記録機構接続（`conformance-audit` スキル、`dotfiles ADR 0166`）
   - 根拠:
     - コマンド: `rg -n "report-ci-failure|budget-check" .github/ bin/ docs/`
     - 出力抜粋: `report-ci-failure` は 0 件。`budget-check` の実呼び出しは `bin/check-ci-budget:5` の `.dotfiles/bin/budget-check --measure-to "$results" docs/budgets.md` のみで、`--report-from` を呼ぶジョブは `.github/workflows/` に存在しない。
     - 対象となる主な `accepted` ADR（各 `受けいれ条件` から確認）:
       - `docs/budgets.md:5-6`（`ADR 0001 A2` / `ADR 0005 A3`、`ADR 0113 A1`）: `--measure-to` と終了コード `1` のみで、`--report-from` 未接続（注: `docs/adr/0001-ci-docs-only-and-time-budget.md:66` は「`budget-check --report-from` を使った GitHub Issue への自動起票ジョブの追加」を `実装しないこと` に置いているため、`ADR 0001` 当時の決定と `dotfiles ADR 0166` 規則の緊張がある）。
       - `docs/scala3/budgets.md:5-6`（`ADR 0073 A2`）: `.github/workflows/` および `bin/check-ci-budget` のいずれからも `--measure-to` / `--report-from` ともに未接続。
       - 予算一覧未登録・`report-ci-failure` 未接続の数値・ベンチマーク・CI 条件を持つ主な `accepted` ADR: `ADR 0007 A1`（`mem_insns <= 1160`）、`ADR 0008 A2`、`ADR 0021 A2`（`mem_insns <= 1160`）、`ADR 0029 A3`（Wasm `<= 14,000 B`）、`ADR 0067 A3`（`ADR 0053 A3` 参照: 6 ワークロード 5 回中央値 `<= 1.10x`）、`ADR 0098 A3`、`ADR 0102 A1/A3/A4`（`lean` が CI 未組込み）、`ADR 0103 A1/A2/A3/A4`（`lean`/TLC が CI 未組込み）、`ADR 0105 A2/A5`（未計測差分 `< 10%` 等）、`ADR 0106 A1`、`ADR 0111 A2`、`ADR 0115 A2`（`64/64`）、`ADR 0116 A2`（`150/150`）、`ADR 0122 A2/A3/A4`、`ADR 0124 A2`、`ADR 0125 A2`、`ADR 0126 A2`、`ADR 0127 A2`、`ADR 0131 A2`（`__mimoid_heap_in_use()` 増加 `0 B`）、`ADR 0132 A2`（注: `ADR 0029 A3`・`0030 A3`・`0031 A3`・`0032 A3`・`0143 A4` は ADR 本文上で手動確認または記録扱い）。
   - 何が問題か: `budget-violation` / `ci-failure` を issue に記録する仕組みがリポジトリ内に組み込まれておらず、`docs/scala3/budgets.md` と `formal/*.lean` も CI で自動検査されていない。

3. **[中] `adr-guard` バージョンの ADR・仕様書・README と実ワークフローの乖離**
   - 観点: 実装すること / 仕様書と README の整合
   - 根拠:
     - `docs/adr/0033-update-adr-guard-to-v0.14.0.md:3,16-17,29`（`accepted`、`superseded` なし）: `.github/workflows/docs.yml:24` で `tett23/adr-guard@v0.14.0` を使う規定。
     - `.github/workflows/docs.yml:24`: `uses: tett23/adr-guard@v0.18.0`。
     - コマンド: `git show --stat c7feb32` → `Update adr-guard to v0.18.0`（`.github/workflows/docs.yml` の 1 行変更のみで ADR 更新・文書更新なし）。
     - `README.md:68`、`README.ja.md:69`、`docs/specifications.md:520`: いずれも `adr-guard v0.14.0` と記載。
   - 何が問題か: `v0.18.0` への更新に対応する ADR（および `ADR 0033` の `superseded` 化）と、`README.md`・`README.ja.md`・`docs/specifications.md` の更新が行われていない。

4. **[中] `README.md` / `README.ja.md` の Tier-1 ターゲット数およびリリース配布ホストの記述漏れ**
   - 観点: 仕様書と README の整合
   - 根拠:
     - `README.md:13,48-56`、`README.ja.md:13,48-56`: 第 1 級ターゲットを 7 個としており、`x86_64-pc-windows-gnu` と `x86_64-pc-windows-msvc` が欠落している。
     - `crates/mimoid-ir/src/options.rs:53-54,70-71`、`.github/workflows/ci.yml:128-129`、`docs/specifications.md:102,113-114`: `ADR 0122`（`accepted`）により全 9 ターゲットとなっている。
     - `README.md:94-96`、`README.ja.md:99-101`: Apple Silicon macOS と x86-64 Linux のみ記載し、`ADR 0122:33,97` および `docs/specifications.md:506` の `x86_64-pc-windows-msvc`（`.zip`）を記載していない。
   - 何が問題か: README（英語正本・日本語訳とも）が `ADR 0122` と `docs/specifications.md` に対して古い状態のままである（なお Windows `.zip` 自体の同梱内容と添付漏れは指摘 1）。

5. **[中] `docs/specifications.md` が `accepted-pending` ADR の内容を現行仕様として記載し、一部はテスト実装とも矛盾**
   - 観点: 仕様書と ADR の整合
   - 根拠:
     - `docs/specifications.md:133,141`: `ADR 0095`（`accepted-pending`）を未遷移注記なしで現行仕様として記載。
     - `docs/specifications.md:210,240`: `ADR 0142`（`accepted-pending`）を未遷移注記なしで現行仕様として記載。
     - `docs/specifications.md:448-459`: `ADR 0060`（`accepted-pending`）を未遷移注記なしで現行仕様として記載。さらに `docs/specifications.md:450` は「同じ ADR の Haskell の再エクスポート（`module M (module N)`）は、まだ読まない。」と記載しているが、`languages/haskell/tests/e2e.rs:1229,1238,1262` に `adr0060_i1_haskell_module_reexport_parses`・`adr0060_i1_i2_haskell_module_reexport_runs`・`adr0060_i2_haskell_module_reexport_alias_types_and_lib_symbols` が存在する。
   - 何が問題か: `accepted-pending` の ADR を現行振る舞いとして記載しており、かつ `docs/specifications.md:450` の記述が既存の Haskell テストと逆になっている。

6. **[中] `docs/roadmap.md` が `accepted`・実装済みの `ADR 0102` および `ADR 0103` を未着手・未実装として残置**
   - 観点: 仕様書・ロードマップと ADR の整合
   - 根拠:
     - `docs/roadmap.md:20-21`: Lean コンパイラ停止性証明を未実装として残し、「着手時に…ADR を作成し…`docs/lean-dependencies.md` へ記録する」と記載。実際には `ADR 0102` は `accepted` で、`docs/lean-dependencies-termination.md:8` が 4 モジュール全 46 定理・補題の完了と `sorry`/`admit`/`sorryAx`/独自 `axiom` 0 件を記録し、本監査でも `lean` 4 ファイルすべてが終了コード `0` で通過した。
     - `docs/roadmap.md:22-24,28`: マルチスレッド動作保障の証明を未実装（「着手する」）として残し、`ADR 0095` 遷移条件も「上記の動作保障証明完了後に `A1` を照合して `accepted` へ遷移する」と記載。実際には `ADR 0103` は `accepted` で、`docs/lean-dependencies-multithreaded.md:8` が全 17 定理・補題完了および TLC 2.19 モデル検査完了を記録し、本監査でも `lean formal/MultithreadedSafety.lean` が終了コード `0` で通過した（`rg -n "sorry|admit|sorryAx" formal/` はコメント行 `formal/MultithreadedSafety.lean:4` のみ）。
   - 何が問題か: `docs/roadmap.md` に既に完了した項目が残り、現在の状態と一致していない。

7. **[中] `docs/specifications.md:520` の CI ワークフロー数の記述ずれ**
   - 観点: 仕様書と実装の整合
   - 根拠:
     - `docs/specifications.md:520`: 「`.github/workflows/docs.yml`…と `.github/workflows/ci.yml`…の 2 ワークフローで構成する」と記載。
     - `.github/workflows/` には `ci.yml`、`compiler-release.yml`、`docs.yml`、`nightly.yml`、`official-tests.yml` の 5 ファイルが存在する（`official-tests.yml` は `518-524` 行の CI 節に記述がない。`compiler-release.yml` は `506` 行付近に言及あり、`nightly.yml` は `523` 行に言及あり）。
   - 何が問題か: ワークフロー数と `official-tests.yml` の記載が実構成と一致していない。

8. **[中] `accepted` ADR における不変条件番号付きテストの欠落・命名規則逸脱**
   - 観点: 不変条件と自動テストの番号・命名規則（`adrNNNN_i<k>_...` / `adrNNNN_a<k>_...`）
   - 根拠（Python 走査で `src/`, `tests/`, `crates/`, `languages/`, `linker/`, `fuzz/` の `.rs` を検査）:
     - `fn adrNNNN*` の Rust テストを持たない `accepted` ADR が 12 件: `0005`, `0025`, `0033`, `0036`, `0087`, `0094`, `0097`, `0102`, `0103`, `0123`, `0133`, `0141`。このうち `0005`/`0025`/`0097`/`0133` はシェルスクリプト（`scripts/ci/test.sh`, `scripts/test-official-tests.sh`, `scripts/test-popular-libs.sh`）、`0036` は `scripts/test-release-assets.sh`、`0033` は `docs.yml` で検証。一方 `0087` には専用の冪等性テスト（`ADR 0087` 参照は `scripts/fetch-lang-libs.sh:2` のコメントのみ）、`0102`/`0103` には CI での自動実行がなく、`0094`/`0123`/`0141` は `peg-hs` リビジョン更新。
     - 宣言済み不変条件 `I*` のうち `fn adrNNNN_*` の `_i<k>(_|$)` に現れないものが 1 つ以上ある `accepted` ADR が `40` 件（上記 `adr_fns=0` の 11 件を除き `29` 件。例: `0026` 欠 `I5`、`0046` 欠 `I4`、`0049` 欠 `I5`、`0067` 欠 `I3, I4`、`0073` 欠 `I4`、`0086` 欠 `I1`、`0088` 欠 `I1`、`0109` 欠 `I1–I4`、`0112` 欠 `I1, I5, I6`、`0114` 欠 `I5, I6`、`0120` 欠 `I4`、`0136` 欠 `I6` 等）。なお `0067` の `I3`/`I4` は `crates/mimoid-ir/src/mssa.rs:7971` の `verify_uniform_representation` 等で別途検証されている可能性があるため、全 29 件の本文の個別突き合わせは「未確認」に分離する。
     - `^adr\d{4}_(i|a)\d+` 形式に合わない `fn *adr*` が 78 件（うち `patch_arm64_adrp_add` や `adr0051_tmp_dir` 等の非テスト補助関数を含むが、`languages/ocaml/tests/e2e.rs:832 adr0052_unknown_module_is_reported_and_stdlib_is_skipped`、`languages/idris2/tests/adr0057.rs:179 adr0057_type_and_erased_arguments_are_not_passed`、`languages/scala3/tests/adr0070.rs:189 adr0070_cross_file_class_inheritance_and_var_field`、`languages/scala3/tests/adr0071.rs:186 adr0071_companion_implicit_scope_and_implicit_val_def`、`crates/mimoid-ir/src/mcore.rs:12780 adr0124_mcore_inline_hint_and_closure_saturation`、`crates/mimoid-ir/tests/adr0125.rs:19 adr0125_ir_force_stripped_and_utuple_usum_fused` 等のテスト関数が実際に番号なしの命名になっている）。
   - 何が問題か: 一部の `accepted` ADR で番号対応の自動テスト追跡性が崩れている。

9. **[低] `docs/lean-dependencies-multithreaded.md` の行番号参照ずれ**
   - 観点: ADR 関連文書（`ADR 0103 A2/A3`）と実ファイルの整合
   - 根拠:
     - `docs/lean-dependencies-multithreaded.md:16-19`: 4 公理の位置を `formal/MultithreadedSafety.lean:168`, `:284`, `:294`, `:311` と記載。
     - `rg -n "axiom " formal/MultithreadedSafety.lean`: 実際は `:176`, `:292`, `:302`, `:319`。
     - `docs/lean-dependencies-multithreaded.md:56,60,64,68`: 4 定理の位置を `:424`, `:432`, `:441`, `:456` と記載。
     - `rg -n "^(theorem|lemma) " formal/MultithreadedSafety.lean`: 実際は `:1013`, `:1022`, `:1035`, `:1050`。
   - 何が問題か: 実証明の追加後に依存関係文書内の行番号参照が更新されていない。

10. **[低] `docs/specifications.md` の表分断**
    - 観点: 仕様書の整合（軽微）
    - 根拠: `docs/specifications.md:212-230` において、`:220`（`Data.Text.Lazy`）と `:227`（`Data.Array.Unboxed`）の間に散文段落 `:222-226` が挿入されており、Markdown の表が途中で切れている。

- **問題が見つからなかった主な確認済み項目**:
  - `ADR 0005` / `0025` / `0097` / `0133` / `0036`: `scripts/ci/docs-refs.sh`、`scripts/ci/test.sh`、`scripts/test-ci-docs-only.sh`、`scripts/test-ci-budget.sh`、`scripts/test-official-tests.sh`、`scripts/test-popular-libs.sh`、`scripts/test-release-assets.sh` がすべて終了コード `0` で通過。
  - `ADR 0087`: `git ls-files languages/koka/lib languages/ocaml/lib` が `NOTICE` のみで取得物は未追跡。
  - `ADR 0095 I5` / `ADR 0105 I1`: `Cargo.toml` および `crates/mimoid-{ir,wasm,native}/Cargo.toml` に外部クレート依存なし。
  - `ADR 0102` / `0103`: `lean-toolchain` は `leanprover/lean4:v4.7.0`、`formal/*.lean` 全 5 ファイルが `lean` で終了コード `0`・`sorry`/`admit`/`sorryAx` のコード出現 `0` 件。
  - `ADR 0113`: `./bin/skipped-tests-count` が `0`、`tests/auto_simd_vectorization_adr0098.rs:770-771` から `#[ignore]` 除去済み、`rg -n "#\[ignore" --glob "*.rs"` の一致は `tests/zero_skipped_tests_budget_adr0113.rs:61,79` のテスト記述のみ。
  - `ADR 0122 I1–I3, A2`: `crates/mimoid-ir/src/options.rs:53-54,70-71`、`crates/mimoid-native/src/coff.rs`、`.github/workflows/ci.yml:128-129`、`.github/workflows/nightly.yml:92-109`、`tests/windows_target_adr0122.rs:49-311`（`adr0122_i1_`–`i6_`, `adr0122_a4_`）を確認。
  - `ADR 0141`: `scripts/fetch-libpeghs.sh:5-6` が `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a` / `4ced2f0` に固定され、`rg -n "7b924e0" scripts/ languages/ .github/ docs/specifications.md README.md README.ja.md` の一致 4 件はいずれも `ADR 0123` ファイル名リンク（`README.md:42`, `README.ja.md:42`, `docs/specifications.md:10,175`）で、古い固定参照は残存なし。
  - `ADR 0143`: `languages/haskell/src/infer.rs:3555-3585`（`FieldDecl` の `fd.child_rule("StrictMark").is_some()`）、`languages/haskell/src/lower.rs:1925-1945`（`name.rsplit_once('.')`）、`languages/haskell/tests/adr0143.rs` の 7 テスト、`docs/benchmarks/2026-12-19-adr0143-strict-fields.md`（`A3`: `1256 passed / 0 failed`、`A4` 記録あり）を確認。

### 予算違反・予算整合

1. **`docs/budgets.md:5` — `GitHub Actions CI <= 300 s`（`bin/ci-elapsed-seconds`）**
   - 判定: **未確認**（CI 実行時の `MIMOID_CI_STARTED_AT` と `.dotfiles/bin/budget-check` が必要なため未計測）。
   - 整合指摘（中）: ADR 列が `[ADR 0001 A2](adr/0001-ci-docs-only-and-time-budget.md)`（`superseded`）を参照しており、`<= 300` を維持した `ADR 0005`（`:51,74`）が併記されていない。また指標欄が「`adr`、`rust`、および `languages` の各系統」となっているが、`adr` ジョブは `.github/workflows/docs.yml:16` に分離されており、`bin/check-ci-budget` を呼ぶジョブは `.github/workflows/ci.yml` の `changes`（`:87`）・`rust`（`:150`）・`languages`（`:329`）・`haskell-e2e`（`:414`）・`koka-e2e`（`:473`）の 5 系統である。さらに `--report-from` による `budget-violation` issue 記録ジョブが未接続。

2. **`docs/budgets.md:6` — `テストの skip 件数 <= 0`（`bin/skipped-tests-count`、`ADR 0113 A1`）**
   - 判定: **適合（`0 <= 0`）**（`./bin/skipped-tests-count` 出力 `0`）。
   - 整合指摘（低）: `--report-from` による `budget-violation` issue 記録ジョブが未接続。また `bin/skipped-tests-count:6` の走査対象は `crates src tests languages/*/src languages/*/tests`（`ADR 0113:20` の規定どおり）で `linker/`・`fuzz/` は対象外（ただし `rg -n "#\[ignore" --glob "*.rs"` で全体 0 件を確認済み）。

3. **`docs/scala3/budgets.md:5-6` — `Scala 3 100 KB 構文解析時間 <= 45000 ms`（`bin/scala3-parse-ms`）・`Scala 3 100 KB 最大 RSS <= 1536 MiB`（`bin/scala3-parse-mib`、`ADR 0073`）**
   - 判定: **未確認**（`bin/scala3-parse-bench:7-9` が `languages/scala3/target/release/mimoid-scala3` 不在時に `cargo build` を実行するため読み取り専用監査では未実行。直近記録 `docs/research/scala3-adrs-0070-0073-library-recheck.md:9` は `23,530 ms` / `1,050 MiB`）。
   - 整合指摘（高）: `.github/workflows/` のどのワークフローからも `bin/check-ci-budget` からも参照されておらず、`--measure-to` / `--report-from` の双方とも未接続。ADR 列に受けいれ条件/不変条件番号（`A2`/`I2`）が記載されていない。（なお `docs/adr/0073:56` の初期案 `5,000 ms` / `512 MiB` は「採択時に確定し `docs/scala3/budgets.md` を更新する」と本文に明記されている。）

4. **`ADR 0053 A3` / `ADR 0067 A3` — 6 ワークロード 5 回計測中央値 `<= 1.10x`（`docs/budgets.md` 未登録・CI 未接続）**
   - 判定: **未確認（既存記録は基準超過・要再計測）**。
   - 根拠: `docs/benchmarks/2026-12-16-adr0053-uniform-values.md:28-43` では `lazy_unused` ネイティブを除く 11 項目が `1.31x`〜`9.58x` となっており、43 行目が「ホスト負荷が落ち着いた環境で同条件の再計測を行う必要がある」と記録している。

5. **その他 `docs/budgets.md` 未登録の ADR 数値条件**
   - `ADR 0007 A1` / `ADR 0015 I4` / `ADR 0021 A2`（AArch64 `mem_insns <= 1160`、`tests/regalloc_adr0007.rs:939-961`・`tests/closure_and_ctor_unboxing_adr0015.rs:907`）: **未確認**（`cargo test` 未実行）。
   - `ADR 0029 A3`（Wasm 総サイズ `<= 14,000 B`、`tests/reachable_abi_ctors_adr0029.rs:335-336`）: **未確認**（`cargo test` 未実行）。
   - `ADR 0098 A3`（100k 要素 SIMD 高速化）: `docs/benchmarks/2026-12-17-adr0098-auto-simd.md:21-22` に `wasm32` `4.86x` / `aarch64` `10.27x` の記録あり（同文書 `:14` の再現コマンドに除去済みの `--ignored` が残存）。今回の再計測は **未確認**。
   - `ADR 0105 A2`（`total_us` 未計測差分 `< 10%`）および `ADR 0131 A2`（`__mimoid_heap_in_use()` 増加 `0 B`）: **未確認**（未計測）。

### 未実装（accepted-pending / superseded-pending）

`superseded-pending` は 0 件。以下の `accepted-pending` 3 件は違反に数えない。

- **`ADR 0060`**（`docs/adr/0060-grammar-gaps-found-by-the-library-trial.md`, `accepted-pending`）: 5 言語の文法不足追加。`languages/{common,fsharp,idris2,koka,scala3}/tests/adr0060.rs` および `languages/haskell/tests/e2e.rs:1229-1275` にテストが存在し、Koka/Scala 3 の再検査記録もあるが、`docs/adr/0060` は `accepted-pending` のまま（`docs/specifications.md:448-459` での先行記載・`:450` の矛盾は ADR 違反 5 参照）。
- **`ADR 0095`**（`docs/adr/0095-multithreaded-concurrent-runtime.md`, `accepted-pending`）: 原子参照カウントとマルチスレッド並行ランタイム。`tests/multithreaded_runtime_adr0095.rs:448-904` に `adr0095_i1_`–`i5_` の先行実装テストが存在。`ADR 0103` が `accepted` となり Lean 4 証明が `sorry` ゼロで型検査を通過した段階だが、`A1` 照合と `accepted` 遷移確認は未実施（`docs/specifications.md:133,141` の先行記載は ADR 違反 5 参照）。
- **`ADR 0142`**（`docs/adr/0142-prelude-scanl-and-overloaded-strings-patterns.md`, `accepted-pending`）: `Prelude.scanl` 系 4 関数と `OverloadedStrings` 文字列リテラルパターン。`languages/haskell/lib/Prelude.hs:127-134`、`languages/haskell/src/infer.rs:198,415,2362,3100,4361`、`languages/haskell/src/lower.rs:1294,3379,3563,4013`、`languages/haskell/tests/adr0142.rs:11-289` に実装とテストが存在（`docs/specifications.md:210,240` の先行記載は ADR 違反 5 参照）。

### 未確認

- 読み取り専用監査のためビルド生成物を伴う検証は未実行: `cargo fmt --check`、`cargo clippy`、`cargo test --workspace --all-targets`、各言語クレートの `cargo test`（`adr0007`・`adr0015`・`adr0029`・`adr0060`・`adr0067`・`adr0095`・`adr0098`・`adr0113 A3`・`adr0115`・`adr0116`・`adr0122`・`adr0142`・`adr0143` 等の実行合否）。
- `bin/scala3-parse-ms`・`bin/scala3-parse-mib` の実行（`languages/scala3/target/release/mimoid-scala3` 不在時に自動ビルドするため回避）。
- `bin/ci-elapsed-seconds`・`bin/check-ci-budget` の実 CI 計測値。
- `ADR 0103 A2` の TLC モデル検査の再実行（`tla2tools.jar` の探索が未完了のため未実行。`formal/states` ディレクトリの中身も未確認）。
- `ADR 0102` / `ADR 0103` の `#print axioms` による標準公理以外の依存ゼロ再確認（`lean <file>` 型検査および `sorry`/`admit`/`sorryAx` のテキスト検索のみ実行）。
- GitHub リモート上の Release 実アセット（`ADR 0036 A1`, `ADR 0122 A3`）および GitHub Actions 実行履歴（`ADR 0005 A1`, `ADR 0122 A2, A4`）。
- `ADR 0143` の `ArgType` 修正行の直接読取（`languages/haskell/src/infer.rs:3555-3585` の範囲外）。
- 宣言済み `I*` が `fn adrNNNN_*` に完全一致しない 29 件の `accepted` ADR のテスト本体個別精査（別名関数・統合テストでの実質検証有無）。
- 全 121 件の `accepted` ADR に対する `実装すること`・`実装しないこと` の全行コード精査（本監査では優先対象・主要 ADR・ワークフロー・予算・文書整合を検証）。
