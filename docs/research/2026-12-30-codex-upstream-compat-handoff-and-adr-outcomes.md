# Codex 上流ライブラリ互換作業の引き継ぎ調査と ADR 成否整理（2026-12-30）

## 概要

本調査は、Codex セッション `01a2b662`（2026-12-27〜2026-12-30、9,252 メッセージ）が専用 worktree（`.worktrees/adr-upstream-library-compat`）および提案用 worktree（`.worktrees/proposal-adrs`）に残した作業、計測、および ADR 群の成否を `origin/main`（`cbc90e79`）へ引き継ぐためにまとめた記録である。

調査の結果、全 120 本の上流人気ライブラリテストのうち、正式通過は 3 本（Koka の `klap`、`kunit`、`nel-kk`）、独立スモークのみは 1 本（Koka の `reactives`）、未充足は 116 本であることを確認した。
一方、提案用 worktree には `origin/main` 未マージの提案 ADR（`0357`〜`0463` および `NNNN`、欠番 `0423`/`0425`/`0436`/`0439`）が 104 件（すべて `Status: proposed`）存在する。
専用 worktree の未コミット実装およびテストと合わせると、うまくいった修正、部分通過または試作段階のもの、およびブロック中のものが明確に分離できた。

未確認事項は、Linux ゲスト監督（`scripts/upstream/guest.rs` の `require_launch`）の実機結合、各言語の未実行上流テスト、および専用 worktree 内の MCore IR 差分（`HandlerKind::{CaptureCont, EvidenceGuard}`）の最終採否である。

## 対象と関係

```mermaid
flowchart TD
  Main["origin/main (cbc90e79)"] --- WT["adr-upstream-library-compat (eca6033b, 変更68/未追跡60)"]
  Main --- Prop["proposal-adrs (提案 ADR 104 件: 0357-0463, NNNN)"]
  WT --> KokaPass["正式通過 3 本 (klap, kunit, nel-kk) + smoke 1 本 (reactives)"]
  WT --> FrontPass["フロントエンド修正と単体通過 (Haskell / OCaml / Koka / Idris 2)"]
  Prop --> Proto["独立試作のみ (未統合 / 未再検証)"]
  WT -.-> GuestGap["ブロック: Linux ゲスト監督 require_launch 未結合"]
  WT -.-> LangGaps["ブロック: 0250 Timeout / 0440 %runElab / 0457 HList / libyaml.a / 0463 finalize"]
```

## 範囲と方法

対象は、`.worktrees/adr-upstream-library-compat/`（`eca6033b`、追跡済み 68 ファイル変更 `+4653/-555` と未追跡 60 ファイル）、同 worktree 内の `.wip/upstream-completion/`（`gemini-handoff.md`、`finalized.tsv`、各種証跡 TSV とログ）、`docs/research/upstream-library-compat-worklog.md`（2,769 行）、および `.worktrees/proposal-adrs/docs/adr/`（`0357`〜`0463` と `NNNN` の `Status: proposed` 104 件、ほかに未追跡の旧番号 6 件 `0159`〜`0163` と `0168` を含め計 110 ファイル）である。
あわせて、`chat-log context --cwd .`（および `01a2c56a#115` 等の履歴参照）と `origin/main`（`cbc90e79`）の `docs/adr/` 収録状況、およびオープン中の PR #315（`impl/adr-0456`）を確認した。

対象外は、専用 worktree や提案用 worktree の変更、削除、マージ、およびホスト上での上流テストの直接起動である。
なお、`origin/main` に収録済みの ADR には相対リンクを貼り、未マージの提案 ADR（`0357`〜`0463`、`0336`、`0340`〜`0342`、`0350`、`0353`、`NNNN`）はバッククォート付き番号で表記して参照切れを避ける。

## 詳細

### 1. 言語別の再開地点とブロッカー

| 言語 / 対象 | 現在の到達点 | 主なブロッカー / 次の作業 | 根拠 |
| --- | --- | --- | --- |
| OCaml / `dream` | 公開 CI（Ubuntu 26.04, OCaml 5.2.1, opam 2.6.1）unit 39/39、584 blob、Git pin 4 件、`file://` shallow clone 一致、Dune 定義 16 受理 / 2 拒否 | ゲスト内実効シェル/ローダー/cwd/環境の固定、`conftest` 同名別内容、`uutils` multicall `argv[0]`（`isolation.rs:261-264`）、cram 31 本（提案 `0461`/`0462`） | `gemini-handoff.md:20,34`, `worklog:2729,2751` |
| OCaml / `cohttp`, `containers` | `cohttp` Bytebuffer 8 チェックポイント一致、Nix 293 パス検証済。`containers` 327 blob と `cpp.exe` 静的確認済 | `cohttp` ループバック提案 `0453`、`containers` Dune 3.21.1 ブローカー委譲とライブゲスト | `finalized.tsv:50,53`, `worklog:751,2105,2543` |
| Idris 2 / `array` | 型位置リスト修正（[ADR 0116](../adr/0116-idris2-stdlib-100-percent-compilation.md)）で関連回帰 9/9 通過。CI 参照 125 properties 通過 | 旧 112 入力は `All/Manual.idr:14:20` 停止。`HList Types` 別名、量 0 `List Type`、型位置 `id` の正規化（提案 `0457`）と再コンパイル検証 | `gemini-handoff.md:21`, `worklog:2405,2709,2711` |
| Idris 2 / `sop`, `parser` | `parser` Chez 参照 5 入口 + JSON 15/15 通過、`sop` Node 参照 `2/0` | 式位置 `%runElab`（提案 `0440`、SOP 29 箇所 / Parser `Derive.idr:553:11`）、カスタム導出、`NP.idr:391:1` 親 `Eq`（提案 `0449`） | `gemini-handoff.md:21`, `worklog:1841,1873,2733` |
| Koka / `klap`, `kunit`, `nel-kk`, `reactives` | 正式通過 3 本（Seatbelt `comparison.tsv` 全一致）+ `reactives` 独立 smoke 1 本 | なし（再検証時は `koka-fixed-passing-replay/seatbelt/` を参照） | `finalized.tsv:85,86,94,100` |
| Koka / `kokaine` | 公開 CI 35 suites、302 配布物検証済。[ADR 0074](../adr/0074-koka-type-alias-expansion.md) 別名修正で 17 テスト通過 | 68 入力候補は `0451` 試作後 `0414` 通常マスク → `0463` 明示 `finalize` で停止 | `gemini-handoff.md:22`, `worklog:2649,2667,2673` |
| Koka / `yaml.kk` | C 前処理成功、libyaml ELF 18 シンボル、13 メンバー USTAR と SRPM 署名検証済 | Fedora SRPM spec が `.a` を削除し Koka 3.2.2 が GCC 前に `libyaml.a` を要求、旧 extern 51 件、現行候補 90 s timeout (124) | `gemini-handoff.md:23,35-37`, `worklog:2691,2707` |
| Koka / `compkoka`, `parsing`, `util-kk`, `html`, `hlib` | `compkoka` 59/59 + IO 10/10、`serjson_test` 12/12 (1,604 B)、`regex` 60 B + 157 B、`util-kk` 例 190 B 一致 | `compkoka` 固定 C 参照未実行、`sexpr`/`family` 64 MiB SIGABRT、`html` `InjectExpr`、`hlib` `generator` 出力不一致 | `worklog:799,993,1231,1447,1599,1893,2277` |
| Scala 3 / `scalacheck` | 公開 CI 436/436（worker 1/4）、JDK 8/bridge/生成ソース 3 件 USTAR（SHA-256 `5791da12...`）検証済 | `rootJVM` 静的入口（提案 `0460`）、sbt 親子通信（提案 `0450`）、隔離クラスパス/fork JVM | `gemini-handoff.md:24,39,43` |
| F# / `FsCheck` | 5 入口（MTP 3 / VSTest 2）と Linux 参照媒体 222 件 (368 MB) を確認 | SDK TestHost 18.7.1 と NuGet 18.11.0 混在、macOS `dotnet --list-sdks` exit 131（提案 `0442`）、ゲスト実行未確認 | `gemini-handoff.md:25`, `worklog:1759,2741` |
| Haskell / `parsec` | `issue127` 引数 `1`/`1000000` 一致、`0216` 3/3 通過 | `issue175` が `System.Timeout`（[ADR 0250](../adr/0250-stop-haskell-computation-at-safepoints.md)）で停止。C 付き exe は `StaticLib` を経るため実入口+C 根からの最適化後到達判定と ABI 補正（提案 `0459`）が未接続 | `gemini-handoff.md:26`, `worklog:2579,2669` |

### 2. ADR の成否マトリクス

`origin/main`（`cbc90e79`）には `0357`〜`0463` は 1 件もマージされておらず、[ADR 0346](../adr/0346-give-int-constants-the-type-of-the-other-branches.md) のみ `accepted` 済みである。
以下は、専用 worktree の実装とテスト結果および提案 ADR 104 件の実績に基づく分類である。

#### A. うまくいった ADR（実装および関連テスト通過を確認）

| 区分 | ADR 番号 | 内容と状態 | 根拠（テスト / コミット / 状態） |
| --- | --- | --- | --- |
| `origin/main` 先行修正 | [ADR 0074](../adr/0074-koka-type-alias-expansion.md) | Koka 外部シグネチャ宣言元別名解決（`accepted`） | `0074` 8 件 + `0316` 7 件 + `0398` 2 件（計 17 テスト）通過（`worklog:2649,2661`） |
| `origin/main` 先行修正 | [ADR 0116](../adr/0116-idris2-stdlib-100-percent-compilation.md) | Idris 2 型位置リストと異種リテラル修正（一部 `superseded`） | `list_literals` / `constructor_arity` / `type_functions` 計 9/9 通過（`worklog:2685,2709`） |
| WT 採択および実装済 | `0341` | Haskell Stock `Data` 導出と `gcast1`（WT で `accepted-pending`） | `adr0341.rs`, `adr0341_typeable_cast.rs` 通過（`worklog:342`） |
| WT 採択および実装済 | `0359`〜`0364`, `0366`, `0367`, `0369`, `0371`, `0372` | 6 言語フロントエンド互換と expect/Dune/隔離（WT で `accepted-pending`） | 各 `adr0359.rs`〜`adr0372.rs`, `ocaml_expect.rs`, `expect_capture.c` 通過 |
| WT 採択および基盤通過 | `0365`, `0368`, `0370` | TH splice 証跡、閉包固定、子プロセス承認照合（WT で `accepted-pending`） | `splice_manifest.rs`, `closure.rs`, `isolation.rs` が runner self-test 通過 |
| 提案 → WT 統合通過 (Haskell) | `0340`, `0342`, `0353`, `0374`, `0379`, `0384` | `Foreign.C`, 暗黙引数, `Storable`, layout `;`, 遅延 `Text` 読取, `Generic1` | `adr0340_foreign_c.rs`, `adr0342_implicit_params.rs`, `adr0353_storable.rs`, `adr0374.rs`, `adr0196.rs:787`, `adr0384.rs` |
| 提案 → WT 統合通過 (OCaml) | `0375`, `0376`, `0378`, `0380`, `0385`, `0388`, `0390`, `0391`, `0393`, `0395`〜`0397` | 書式転送, HTTP 日付, 束縛演算子, 第一級モジュール, 閉バリアント, コールバックラベル | `adr0375.rs`〜`adr0397.rs` 通過 |
| 提案 → WT 統合通過 (Koka) | `0377`, `0381`, `0383`, `0386`, `0387`, `0389`, `0392`, `0398`〜`0400` | fixity, 呼出元定数（`kunit`）, セクション, 大文字小文字無視, `string main`（`nel-kk`）, named handler, `some` 制約 | `adr0377.rs`〜`adr0400.rs` 通過 |
| 提案 → WT 統合通過 (`compkoka`) | `0394`, `0401`〜`0410` | 出力親ディレクトリ, stderr, `compkoka` ベクトル/除算/stdin/小数/split | `stdlib.rs`, `fixed_compkoka.rs`, `parse_decimal.rs`, `readline.rs`, `scanf.rs`, `adr0328.rs:228`（59/59 + IO 10/10、`worklog:987,993`） |

#### B. 部分通過と試作済み（未統合または未再検証）の ADR

| ADR 番号 | 状態 | 到達範囲と不足点 | 根拠 |
| --- | --- | --- | --- |
| `0357`, `0358` | WT で `accepted-pending` | 120 本基盤は 3 本正式通過のみ。依存グラフは Dream 16 件等部分適用 | `finalized.tsv`, `gemini-handoff.md:20` |
| `0373` | WT で `accepted-pending` | ホスト側 `guest::` 15 件と `guest_cgroup.rs` 単体通過。ただし `require_launch` がライブ監督未結合で拒否 | `gemini-handoff.md:16`, `worklog:2453,2529` |
| `0336` | 提案 / 試作 | 独立試作で前進したが `NP.idr:391:1` 等で停止 | `worklog:1873` |
| `0411`, `0412` | `proposed`（試作のみ） | Servant 計画、Conduit CPP 19 ソース通過も `compile-mcor` 拒否 | `worklog:1425` |
| `0413` | `proposed`（試作のみ） | `.wip/adr0413-visibility/candidate.patch`。`koka-html` `InjectExpr` で停止 | `worklog:1231` |
| `0414`, `0451` | `proposed`（試作のみ） | Koka 通常マスクと例外マスク。Kokaine で `0451`+`0074` 後に `0414` → `0463` へ移行 | `worklog:2667,2673` |
| `0415`〜`0420` | `proposed`（試作のみ） | `util-kk` 公開例 190 B 一致。`koka-hlib` `rect`/`generator` 停止、本体未統合 | `worklog:1447,1489` |
| `0421`, `0422`, `0424`, `0426`〜`0435`, `0437`, `0438`, `0441`, `0443`〜`0449` | `proposed`（試作のみ） | Koka/Idris 2 の個別型解決、セクション、消去証明試作（専用 worktree 本線未統合） | `.worktrees/proposal-adrs/docs/adr/` |
| `0452`, `0454` | `proposed`（試作のみ） | Koka regex 60 B 一致（`0452`）、効果引数試作（`0454`、WASI で SIGABRT 等） | `worklog:2143,2277` |

#### C. うまくいかなかった、ブロック中、および未着手の ADR

| ADR 番号 | 状態 | 失敗 / ブロック要因 | 根拠 |
| --- | --- | --- | --- |
| [ADR 0250](../adr/0250-stop-haskell-computation-at-safepoints.md) | `origin/main` `accepted-pending` | 安全点、非同期例外、`System.Timeout` 未接続（Parsec `issue175` 停止） | `worklog:2579,2669` |
| `0350` | 提案 / 試作 | Parsec 用 mtl 解決は `Cont.Class` 適合入力のみ回避、本格適用未完 | `worklog:181` |
| `0382` | `proposed` | Haskell WASI preopen 読取範囲（未完了） | `.worktrees/proposal-adrs/docs/adr/` |
| `0440` | `proposed` | Idris 2 式 `%runElab` の精密化項採取未実装（`Derive.idr:553:11` 停止、SOP 29 箇所） | `worklog:1841,2733` |
| `0442` | `proposed` | macOS Seatbelt での `dotnet --list-sdks` 列挙承認未実装（exit 131） | `worklog:1759` |
| `0450` | `proposed` | sbt fork JVM 通信の隔離未実装 | `gemini-handoff.md:24` |
| `0453` | `proposed` | `cohttp-eio` ループバック隔離未実装 | `finalized.tsv:50` |
| `0455` | `proposed` | Linux ゲストブート入力計画 v2（独立試作のみ、実ランナー未接続） | `worklog:2235` |
| `0456` | `proposed` / **PR #315 OPEN** | Emet 用 `mcore-ir` 構造化エフェクト witness（`upstream-library-compat` 外、現在レビュー待ち） | `gh pr view 315` |
| `0457` | `proposed` | Idris 2 `HList Types` 別名正規化、量 0 `Types`、型位置 `id` 未実装（112 入力停止） | `worklog:2709,2711` |
| `0458` | `proposed` | Dune 待機/取消と承認済みブローカー呼び出し結合未実装 | `gemini-handoff.md:16` |
| `0459` | `proposed` | 安全点有効時のネイティブスレッド状態 ABI 補正未実装 | `gemini-handoff.md:26` |
| `0460` | `proposed` | ScalaCheck `rootJVM` 静的検出（独立試作のみ） | `gemini-handoff.md:24` |
| `0461`, `0462` | `proposed` | Dream cram 31 本検出とケース単位ループバック（独立メタデータ試作のみ） | `gemini-handoff.md:20` |
| `0463` | `proposed` | Koka 通常 `raw ctl` で捕捉した継続の明示 `finalize` 未実装 | `worklog:2667,2673` |
| `NNNN` | `proposed` | リスト連結のオペランド生存維持（未採番、未着手） | `.worktrees/proposal-adrs/docs/adr/` |

※ 欠番: `0423`, `0425`（見送り、`worklog:1531`）、`0436`（見送り、`worklog:1703`）、`0439`。

### 3. 技術知見と未解決リスク

- **隔離実行基盤**: `scripts/upstream/guest.rs` の `require_launch` はライブ監督が未結合のため、静的計画でも `isolation-unsupported` を返す（`worklog:2453`）。SELinux は 429 モジュールで静的検査 exit 0 だが未導入（`worklog:2299`）、`guest_cgroup.rs` も実カーネル未接続である。
- **MCore IR / mSSA の未判定差分**: 専用 worktree の `crates/mimoid-ir/src/mcore/ir.rs:64-67` には既に `HandlerKind::{CaptureCont, EvidenceGuard}` が追加されており、`mssa/lower.rs:3952-3960` に未処理 `CaptureCont` 拒否が存在する（`SsaInst` は 54 種のまま、`worklog:2687,2697`）。バックエンド IR 変更の必要性の最終判定は未済である。
- **既存 PR との境界**: オープン中の PR #315（`impl/adr-0456`）は Emet 向けの構造化エフェクト witness であり、本引き継ぎ記録とファイル衝突はない。

## 再現と残る問い

次に着手すべき優先順位は、(1) Linux ゲスト監督（`0373`, `0455`, `0458`）の結合可否と `uutils` multicall `argv[0]`（`0370`）の扱い、(2) 提案 ADR のうち WT で実装とテストが通過済みの群（Haskell `0340`/`0342`/`0353`/`0374`/`0379`/`0384`、OCaml `0375`〜`0397`、Koka `0377`〜`0410`）の追認と `origin/main` への段階 PR 化、(3) ブロック中課題（`0457`, `0463`, `0250`+`0459`, `yaml.kk` の `libyaml.a`、ScalaCheck `0460`/`0450`、FsCheck `0442`）の個別解消である。

未確認の問いとして、専用 worktree 内の `HandlerKind::{CaptureCont, EvidenceGuard}` を残すか撤回するか、および `0357`〜`0463` の未コミット提案をどの粒度で追認して番号確定するかが残っている。

## 参考文献

- [P1] Codex 引き継ぎ記録: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/gemini-handoff.md`（2026-12-30 21:15、Git 除外）。
- [P2] 固定 120 本台帳: `.worktrees/adr-upstream-library-compat/.wip/upstream-completion/finalized.tsv`（2026-12-30 21:12、Git 除外）。
- [P3] 作業ログ: `.worktrees/adr-upstream-library-compat/docs/research/upstream-library-compat-worklog.md`（2,769 行、2026-12-30 21:15、Git 除外）。
- [P4] 提案 ADR 群: `.worktrees/proposal-adrs/docs/adr/`（104 ファイル、`0357`〜`0463` および `NNNN`、未コミット）。
- [P5] 計測記録: [2026-12-30-upstream-library-compat-measurements.md](../benchmarks/2026-12-30-upstream-library-compat-measurements.md)。
- [P6] `origin/main` 収録 ADR: [ADR 0074](../adr/0074-koka-type-alias-expansion.md)、[ADR 0116](../adr/0116-idris2-stdlib-100-percent-compilation.md)、[ADR 0250](../adr/0250-stop-haskell-computation-at-safepoints.md)、[ADR 0346](../adr/0346-give-int-constants-the-type-of-the-other-branches.md)。
- [P7] `chat-log` 履歴: Codex セッション `01a2b662`（2026-12-27〜2026-12-30、9,252 件）および `01a2c56a#115`。
- [P8] オープン PR: `tett23/mimoid#315`（`impl/adr-0456`）。
