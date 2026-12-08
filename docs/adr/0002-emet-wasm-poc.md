# ADR 0002: `peg-hs` と純粋 Rust バックエンドによる Emet 拡張言語から WebAssembly への PoC 実装

Status: accepted

## 文脈

[仕様案](../../docs/research/backend-specification-draft.md) では、Emet（型クラス、依存型、およびユーザー定義の任意の Algebraic Effect を含む拡張仕様）を入力として `mCore` と `mSSA` を経て WebAssembly へコンパイルする構成を定義した。
しかし、現時点の `mimoid` にはバージョン関数以外の実装がなく、提案した最適化（型クラス辞書の単相化消去、依存型の消去と制約伝播、Algebraic Effect の Tail-Resumptive と一般継続への分類低下、Perceus 参照カウント再利用、相互末尾呼び出し）が実際に WebAssembly バイナリとして機能するかを確かめる実証基盤が必要である。
本 ADR は、既存の Emet 文法（`tett23/golem`）を `peg-hs` で拡張して解析し、`mimoid` の純粋 Rust パイプラインで WebAssembly バイナリを生成して実行検証する最小垂直スライス（PoC）の設計を定める。

## 調査した事項

`tett23/golem` および本マシンのツールチェーンを調査し、以下の一次事実を確認した。

- `tett23/golem` の `modules/golem-emet/grammar/Emet.hpeg`（全 589 行）は、`peg-hs` 向けのレイアウト依存なし PEG 文法として定義されており、`reservedWords` に `"class"`、`"instance"`、`"deriving"`、`"default"` を既に予約語として含み（74-77 行）、行多相エフェクト列 `Row`（`< ... | r >`、213-229 行）および `where { }`、`case ... of { }`、ガード、三項演算子を持つ。
- 本環境の `peg-hs`（0.1.0-rc6）は `peg-hs parse` コマンドにおいて `peg-runtime` を内蔵し、システムの `ghc`（9.14.1）と GHC ブートライブラリだけで `.hpeg` 文法をオンザフライコンパイルおよびキャッシュして開始規則の `Show` 出力を標準出力へ返せることを確認した。
- 本環境の `node`（v26.13.1）は `WebAssembly.validate` と実行において Wasm Tail Call 拡張命令 `return_call`（オペコード `0x12`）を受理して検証を通過することを実機で確認した。
- 本リポジトリの `.github/workflows/ci.yml` は `--locked` で `cargo fmt`、`cargo clippy`、`cargo test`、および 7 つの第 1 級ターゲットすべてに対する `cargo check` を合計 300 秒以内の予算（[ADR 0001](0001-ci-docs-only-and-time-budget.md)）で実行する。

## 実装すること

### 1. `peg-hs` 拡張文法（`grammar/Emet.hpeg`）

`tett23/golem` の `Emet.hpeg` の構文規則と空白および改行規則をベースに、外部パッケージへ依存せず GHC ブートライブラリ（`Data.Text`、`Data.Char`、`Data.List`、`Peg.Runtime`）だけで動作し、開始規則 `Module` が純粋 JSON テキストを出力する `grammar/Emet.hpeg` を配置する。
既存の Emet 構文（`data`、`type`、型署名、等式、`where`、`case`、ガード、三項演算子、二項演算、タプル、リスト、文字および文字列リテラル）に加え、PoC 用に以下の仮構文を追加する。

- **型クラス**: `class C a { m :: a -> a }` または `class C a where { ... }`、および `instance C Int where { ... }`（型署名では `C a => ...` の制約矢印を受理する）。
- **依存型**: `data` の型引数に `(n :: Int)` などの値種別引数を許し、型位置で型レベル加算や減算などの式 `Vec (n + 1) a`、依存引数型 `(n :: Int) -> ...`、および精製制約 `{n :: Int | n > 0}`（または `Assume` 用制約式）を受理する。
- **ユーザー定義 Algebraic Effect**: `effect Name param* { op :: ArgTy -> RetTy ... }` によるエフェクト宣言、`perform Name.op arg...`（および効果演算呼び出し）、`handle expr with { return x -> ...; op arg... -> ... }`、およびハンドラ内の `resume expr` を受理する。

### 2. 純粋 Rust バックエンド（外部クレート依存なし）

`Cargo.toml` の `[dependencies]` は空のまま維持し（`--locked` および 7 ターゲット横断ビルドの軽量性を保つため）、`src/` 配下に以下のモジュールを実装する。

- `src/json.rs`: 再帰下降による最小 JSON パーサおよび文字列エスケープ処理。
- `src/ast.rs`: `grammar/Emet.hpeg` が出力する JSON AST を表現するデータ型とデシリアライザ。
- `src/mcore.rs`（Layer 1: `mCore`）: AST から Typed ANF + Join Points + 4 段階純粋性階層（`TotalPure`、`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）への変換と Phase 1 最適化（型クラス辞書の単相化展開、依存型パラメータの `Erased` 消去と制約 `Assume` の抽出、Algebraic Effect の `TailResumptive` / `Abortive` / `GeneralCont` 分類低下と Effect Masking、`where` の正格化、定数畳み込み、および死滅分岐除去）を実装する。
- `src/mssa.rs`（Layer 2: `mSSA`）: ブロック引数付き CFG-SSA への低下、自己末尾再帰のループ変換（`TailToLoop`）、相互末尾呼び出し（`TailCall`）、`Assume` 制約に基づく `ConstraintElimination`、純粋条件分岐の `Select` 変換、および Perceus 参照カウント命令（`dup`、`drop`、`drop_reuse`、`alloc_reuse`）の挿入を実装する。
- `src/wasm.rs`（Layer 3b: WebAssembly バイナリ生成）: 純粋 Rust による Wasm バイナリエンコーダ（Type、Function、Memory、Export、Code セクション、LEB128 符号化）を実装し、線形メモリ上の Perceus 参照カウントランタイム（`alloc`、`dup`、`drop`、`alloc_reuse`）と `return_call`（`0x12`）による相互末尾呼び出しを備えた有効な `.wasm` モジュールを出力する。
- `src/lib.rs` および `src/main.rs`: AST JSON または `.emet`（`peg-hs parse` 経由）を受け取り `.wasm` バイナリ、IR ダンプ、および最適化統計（消去した辞書数、消去した依存引数数、Tail-Resumptive 変換数、除去した分岐数、再利用割り当て数）を出力する CLI を提供する。

### 3. スタンドアロン Emet コンパイラ生成とサンプル検証

`examples/showcase.emet` に型クラス、依存型、ユーザー定義 Algebraic Effect、ADT 再利用、自己末尾再帰、および相互末尾再帰を含むサンプルを配置する。
`scripts/compile-emet-wasm.sh` で `peg-hs parse` と `mimoid` を連結して `.wasm` を生成し、`scripts/test-emet-poc.sh` で `node` 上の検証と実行を行う。
また、`frontend/app/Main.hs` と `scripts/build-compiler.sh` により `peg-hs gen` でパーサソース `Emet.Parser` を生成し、独立バイナリ `emet-parse`、ネイティブ `mimoid`、WASI 版コンパイラ `mimoid.wasm`（`wasm32-wasip1`）、および統合ドライバ `emetc` から成るスタンドアロンコンパイラ一式を `target/compiler/` へ生成し、`scripts/test-compiler-build.sh` でネイティブ版と Wasm 版の同一出力を検証する。

## 実装しないこと

- ネイティブ 4 ターゲット（`x86_64` / `aarch64` の機械語および ELF/Mach-O）のコード生成。
- Wasm Component Model（`wasip2` WIT ラッパ）の自動生成（PoC ではコア Wasm モジュールを出力する）。
- 多倍長有理数（$2^{4096}$ 演算）の完全な四則演算ランタイム（PoC では 64 ビット符号付き整数 `i64` とタグ付きヒープ参照を扱う）。
- 完全な Haskell GHC Core / Scala NIR フロントエンド、および一般ループの自動 SIMD ベクトル化（`LoopVectorize`）。

## 不変条件

- I1: 任意の有効な `grammar/Emet.hpeg` 入力に対するパース出力 JSON を `mimoid` が受理したとき、生成される Wasm バイナリは Wasm マジックヘッダ（`\0asm` バージョン `1`）と正当なセクション長を持ち、WebAssembly 検証器（`WebAssembly.validate`）を通過する。
- I2: 静的型が確定した型クラス多相関数の呼び出しは、`mCore` の単相化および辞書展開後に `App` の辞書引数を残さず直接呼び出しへ解決される。
- I3: 依存型の `Erased` 引数と証明項は `mCore` から `mSSA` への低下時に消去されて Wasm 関数引数を増やさず、`Assume` から導かれる恒真条件分岐は `mSSA` で定数分岐または無条件分岐へ畳み込まれる。
- I4: 末尾位置で 1 回だけ `resume` を呼ぶ `TailResumptive` なユーザー定義 Algebraic Effect ハンドラは継続クロージャを割り当てずに状態または直接呼び出しへ低下し、一般の `GeneralCont` ハンドラは継続クロージャ経由で正しく再開結果を返す。
- I5: 相互末尾再帰関数は `mSSA` で `TailCall` として表現され、Wasm コード生成で `return_call` 命令を出力して 100,000 回以上の相互再帰でもスタックオーバーフローを起こさない。
- I6: Perceus 参照カウントを伴う ADT 生成と再構築の関数において、所有権が単独（`rc == 1`）の経路では `alloc_reuse` が選ばれ、ヒープリーク（不要増分）や解放後参照を起こさない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空のモジュール JSON（宣言 0 件） | 最小の有効 Wasm バイナリ（`\0asm\x01\x00\x00\x00` を含む）を出力する | I1 |
| 不正な JSON または未定義識別子 | パニックせず構造化されたエラーを返す | I1 |
| `class Eq` と `instance Eq Int` を使う多相関数 | 辞書引きなしの直接呼び出しへ展開され、最適化統計に辞書消去数が記録される | I1, I2 |
| `Vec (n :: Int) a` の非空制約 `n > 0` を持つ安全先頭取得 | 添字引数 `n` が消去され、冗長な境界検査分岐が削除される | I1, I3 |
| `effect State s` の `TailResumptive` ハンドラ | 継続割り当てゼロで状態更新の結果を返す | I1, I4 |
| `effect Choice` 等の複数回 `resume` ハンドラ | 限定継続を通じて複数経路の結果を合算して返す | I1, I4 |
| 100,000 回相互再帰する `even` / `odd` | `return_call` によりスタック溢れせず正常終了する | I1, I5 |
| 単一所有リストの `map` やノード置換 | `alloc_reuse` により既存スロットを再利用し正しい値を返す | I1, I6 |

## 受けいれ条件

- A1: `peg-hs lint grammar/Emet.hpeg` が終了コード 0 で成功し、既存の Emet 構文と追加構文（型クラス、依存型、Algebraic Effect）を含む `.emet` ファイルを `peg-hs parse grammar/Emet.hpeg` で JSON AST として解析できる。
- A2: `cargo test --workspace --locked --all-targets`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、および `cargo fmt --all -- --check` がすべて成功し、利用可能な Tier-1 ターゲット（少なくとも `aarch64-apple-darwin`、`wasm32-unknown-unknown`、`wasm32-wasip1`）で `cargo check` が通る。
- A3: 実機で `examples/` の Emet サンプルを `.wasm` へコンパイルし、`node` の `WebAssembly.validate` と `WebAssembly.instantiate` による関数実行結果が期待値と一致することを確かめる。また、`peg-hs gen` と `scripts/build-compiler.sh` で生成したスタンドアロンコンパイラ（`emetc` および `mimoid.wasm`）でも同一の Wasm バイナリが得られることを確かめる。

## テスト設計

- I1 から I6: 実装に先立ち、`tests/poc_adr0002.rs` の結合テストとして `adr0002_i1_...` から `adr0002_i6_...` までのテストケース（境界表の空モジュール、不正 JSON、型クラス単相化、依存型消去と分岐削除、Tail-Resumptive と Multi-Shot Effect、相互再帰 `return_call` と自己末尾再帰ループ化、Perceus 再利用を含む）を先に作成し、実装前はコンパイルまたはアサーションが失敗することを確かめる。
- A1: `peg-hs lint grammar/Emet.hpeg` と `peg-hs parse grammar/Emet.hpeg examples/*.emet` を実行して構文解析が成功することを確かめる。
- A2、A3: 実装完了後に `cargo test --workspace --locked --all-targets`、Clippy、fmt、Tier-1 ターゲット `cargo check` を実行し、さらに `scripts/test-emet-poc.sh` で `examples/showcase.emet` から生成した `.wasm` を `node` で実行して戻り値と `WebAssembly.validate` を実機検証する。

## トレードオフ

- `peg-hs` パーサとの連携を Haskell ライブラリ直接リンクではなく JSON AST 経由のプロセス境界とすることで、Rust 側クレートの外部依存ゼロと 7 つの Tier-1 ターゲット横断ビルドを維持できる一方、大規模ソース解析時のプロセス起動および JSON 受け渡しコストが生じる（PoC 後の本番結合で IPC 常駐化や直列バイナリ化を検討する）。
- PoC の Wasm コード生成では `return_call`（Wasm Tail Call 拡張）を既定とすることで相互末尾再帰を簡潔かつ高速に実現する一方、Tail Call 未対応ランタイム向けトランポリン生成は拡張オプションとして後から補う。

## 参考文献

- `tett23/golem`: `modules/golem-emet/grammar/Emet.hpeg`, `modules/golem-emet/src/Golem/Emet/{Syntax,Literal}.hs`
- `tett23/peg-hs`: `packages/peg-cli/app/Command/Parse.hs`, `packages/peg-runtime/peg-runtime.cabal`
- [仕様案](../../docs/research/backend-specification-draft.md)
- [最適化手法の調査](../../docs/research/optimization-techniques-and-llvm-triage.md)
- WebAssembly Core & Tail Call Specification: <https://webassembly.github.io/spec/>
