# ロードマップ

本ロードマップは、`mimoid` にまだ存在しない機能や検証課題を管理する文書である。
現在動作している仕様は [仕様書](specifications.md) と採択済み ADR に記述し、本ファイルには未実装・未達成の項目のみを記載する。
本ファイルには「リリースの予定」と「扱う事項」を置き、手作業の確認待ちや未決事項が生じた場合は該当節を追加する。
どの項目も着手時に ADR を作成し、実装または証明を完了した項目は同じ変更で本ファイルから削除して [仕様書](specifications.md) へ反映する。

## リリースの予定

本計画は現時点の見通しであり、検証結果や優先順位に応じて変わりうる。
まだバージョニング規則や初期リリース版番号を確定していないため、以降の項目は実装順の「扱う事項」として管理する。
正式リリースの条件として、「扱う事項」の「正式リリース基準」を満たすこととする。

## 扱う事項

各項目は、依存関係を満たすように上から順に実施する前提で並べる。

### 言語機能、リンカ、および並行実行の拡張

- **マルチスレッド並行ランタイムの実装**：（未実装）[ADR 0095](adr/0095-multithreaded-concurrent-runtime.md) の原子参照カウントおよびワークスティーリング相当のランタイムを、Wasm 共有メモリおよびネイティブターゲット向けに先行実装済みである。Lean 4 と TLA+ による停止性・安全性証明は完了済みであり（[lean-dependencies-termination.md](lean-dependencies-termination.md)、[lean-dependencies-multithreaded.md](lean-dependencies-multithreaded.md)）、残る `ADR 0095 A1` の照合後に `accepted` へ遷移する。
- **多倍長有理数（`ExactRat`）の実装**：[ADR 0018](adr/0018-host-effects-metering-and-embed-abi.md) で 63 ビット即値と `TAG_BIGINT` による多倍長整数（`ExactInt`）を [仕様書](specifications.md) へ導入済みであり、残課題として任意精度の既約分数および有理数演算ランタイム（現在はホスト効果境界または非対応エラーでフォールバック）を実装する。
- **`wasm32-wasip2` 複合 WIT 型の自動マーシャリング**：現在の `wasi:cli/run@0.2.0` スカラー境界を拡張し、任意の `record`、`variant`、`list`、および `string` 型を Canonical ABI で自動変換するコード生成を追加する。
- **循環の回収の速さの改善**：循環を作るプログラムの命令数は、回収なしの最大 2.78 倍である（[計測の記録](benchmarks/2026-12-24-adr0302-cycle-cost.md)）。
  言語の機能の実装が全て済んだ後に着手し、上限の値はその時の ADR で決める（[ADR 0302](adr/0302-record-the-cost-of-collecting-cycles.md)）。
  試作の枝 `impl/adr-0209-cost` は、ネイティブの比を `Fibs` で 1.14 倍、`Deep` で 1.22 倍、`Big` で 1.57 倍まで減らした。
- **Haskell の出力の大きさと速さの改善**：`putStrLn "a"` だけのプログラムの Wasm は 93,795 バイトで、1 文字の `putStr` の命令数は、入出力をライブラリのコードにする前の 1.14 倍である（[計測の記録](benchmarks/2026-12-24-adr0196-output-cost.md)）。
  機能の実装が済んだ後に着手し、上限の値はその時の ADR で決める（[ADR 0318](adr/0318-record-the-cost-of-haskell-output.md)）。
  次の案は、どれも効果を確かめていない。
  - 標準の三つの `Handle` だけを使うプログラムから、`Handle` の名前と表示のコードを外す。
  - 書き込みの失敗だけが例外を投げるプログラムで、例外を表示するコードを小さくする。
  - 1 文字を書くときに、区切りの長さを数える処理と、バッファを作る処理を省く。
- **同期の例外の後始末と、非同期の例外の競合**：マスクの外の `e `onException` 後始末` で、`e` の例外がハンドラに入る前に `killThread` などの例外が届くと、後始末が動かない。
  いつも順番を渡す検査用の設定（`T_YIELD_ALWAYS`）で 150 回中 21 回起き、ふつうのビルドでは 150 回中 0 回だった。
  ハンドラの入口に安全点を置かないか、`catch` に費用を足すかを、ADR で決める（[ADR 0250](adr/0250-stop-haskell-computation-at-safepoints.md)）。
- **mCore についての証明のコンパイル時検査**：（未実装）[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の三つの段階で進める。
  段階 1 は、整数の演算の印、mCore の意味の定義、`--proofs` による検査、合格の控えである。
  段階 2（TLA+）と段階 3（例外、文字列、配列など）は、golem の組版の関数の一つで証明と検査が通った後に着手する。
  Lean などの証明側の型は `opaque` とし、実装コードからは見えなくして検査が通ることだけを目的とする（[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の `ProofTable` および `Proof` と整合させる）。
  既存の `dev` および `prod` ビルドに加え、`proof` ビルドとしてコンパイル時に検査する位置づけも加える（[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の `--proofs` との統合方法は着手時に整理する）。

### 正式リリース基準

正式リリースの判定にあたり、既存の基準コンパイラに対するビルド時間と実行速度の目標を置く。
ベンチマーク対象、比較する GHC と `scalac` の版、最適化オプション、実行ターゲット、および計測環境は、着手時の ADR で定める。

- **Haskell のビルド時間と実行速度（GHC 以上）**：`mimoid-hs` のビルド時間が GHC 以下であり、生成物の実行速度が GHC と同等以上（実行時間が GHC 以下）であることを達成する。
  着手時に比較条件を定める ADR を作成し、計測結果を `docs/benchmarks/` に記録したうえで [予算](budgets.md) に組み込む。
- **Scala 3 のビルド時間と実行速度（`scalac` 以上）**：`mimoid-scala3` のビルド時間が `scalac` 以下であり、生成物の実行速度が `scalac` の生成物と同等以上（実行時間が `scalac` の生成物以下）であることを達成する。
  着手時に比較条件を定める ADR を作成し、計測結果を `docs/benchmarks/` に記録したうえで [予算](budgets.md) に組み込む。
