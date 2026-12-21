# ADR 0024: ネイティブコード生成の未定義関数ガードと 6 言語サンプル拡張の一貫性確保

Status: accepted

## 文脈

[ADR 0023](0023-peghs-libpeghs-language-frontends.md) で構築した `languages/` 配下の 6 言語コンパイラ群に対して、作業領域（`sixlang-e2e` プローブ群、`Sub_*`・`Fib*`・`State*` 等）および公式テストスイート由来パターン・高階／演算子構文を含む広範なサンプルプログラム群をコンパイル・実行検証した。

その過程で、2 種類の構造的な不具合が顕在化した。1 つ目は `mimoid` 本体のネイティブバックエンド（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）に関するものであり、未定義の関数シンボルへの呼び出し（`SsaInst::Call` / `SsaTerm::TailCall`）をコンパイル時に検査せず、リロケーション解決前のオフセット `0` への分岐として無言で出力して実行時無限ループを起こしていた。もう 1 つは 6 言語フロントエンド（`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}`）における遅延リスト索引・`State` 合成・クロージャ呼び出し・部分適用・ネストパターン・`Float64` 配列要素・書式出力・ビット演算等の低下漏れである。

本 ADR は、これら本体ネイティブコード生成の安全性修正と、6 言語サンプル群の Wasm32・ネイティブ双方での一致実行を支えるフロントエンド拡張仕様を記録する。

## 調査した事項

1. **ネイティブバックエンドと Wasm バックエンドの未定義関数検証の非対称性**：[src/wasm.rs](../../src/wasm.rs) は関数呼び出し生成時に `ctx.fn_indices` を検索して未定義呼び出しをコンパイルエラー（`SsaInst::Call` では `unknown function '{func}'`、`SsaTerm::TailCall` では `unknown tail callee '{callee}'`）として拒否するが、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) と [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) は `SsaInst::Call` と `SsaTerm::TailCall` で `env.fn_arities.contains_key(...)` を検査せずに `bl_sym` / `call_sym` を発行していた。
2. **6 言語サンプル拡張とリファレンス実行検証**：リポジトリ外の検証作業ディレクトリ（`sixlang-e2e`）上の単一・複数モジュールおよびプローブ群を `mimoid-*` と参照処理系（Haskell 18 本では `ghc` 実行と全件一致など）で比較してギャップを特定し、同等の代表ケースを各言語クレートの統合テスト（[languages/haskell/tests/e2e.rs](../../languages/haskell/tests/e2e.rs) 等）へ取り込んだ。

## 実装すること

### 1. ネイティブバックエンドの未定義関数呼び出し拒否

- [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の `SsaInst::Call` と `SsaTerm::TailCall` 生成箇所において、呼び出し先シンボルが `env.fn_arities.contains_key(...)` に存在しない場合、`Err(LowerError::new(format!("unknown function '{...}'")))` を返してコンパイルを失敗させる。

### 2. 6 言語フロントエンドのサンプル構文・意味論拡張

- **Haskell（`languages/haskell`）**：`Haskell.hpeg` と `src/lower.rs` において `(!!)` インデックス、演算子値クロージャ（`(+)` 等）、`_LCons` による非正格リスト構成と `ensure_rt_force_list_n` によるパターン深度強制、`writeIORef`、`Data.Bits`（`.&.`・`.|.`・`xor`・`shiftL`・`shiftR`）、`quot`/`rem`、`\case`（`LambdaCase`）、`if | ...`（`MultiWayIf`）、`State` の `modify`/`execState`/`evalState`/`runState`/`>>`/`>>=` 伝播（`is_state`）、0 引数関数の `mod_fns` アリティ保持、および `do` 内 `let` パターン分配束縛（`lower_do_let`）に対応する。
- **Scala 3（`languages/scala3`）**：`Binding::Val` へのクロージャ呼び出し（`call_closure`）、`object_fns` 呼び出し直後の後置 `.toString` 等を誤って `CallClosure` 化しないパス解決、`.toString` と `TypedExpr::is_str`、文字列 `+`（`PrimOp::Append`）、および `println` の文字列・`Float64` 分岐を追加する。
- **OCaml 5（`languages/ocaml`）**：`print_endline`、`string_of_int`、および `Printf.printf` / `Printf.eprintf` / `Printf.sprintf`（`%d`・`%i`・`%u`・`%s`・`%c`・`%f`・`%%` を `PrimOp::Append` と `rt_putstr` へ展開）を実装する。
- **F# 8（`languages/fsharp`）**：パイプライン／関数合成演算子（`|>`、`<|`、`>>`、`<<`）、`Array.length`、`printfn "%s"`、`Binding::Val` クロージャ呼び出し、`match` 節内でリフティングされた関数の親 `LowerCtx::funcs` への共有収集、および `fn_arities` と `partial_apply` による関数値エータ変換と部分適用に対応する。
- **Koka 3（`languages/koka`）**：`is_str`・`println`/`print`・`sqrt`・`abs`・`float64`・`floor`・`ceiling`/`ceil` に加え、`MatchE`/`MatchI` 単位で `MatchRule` を収集して入れ子 `match` の規則混入を防ぎ、`PatAtom` 先頭 `ConTok` 判定によるタプルパターン保護、クロスモジュール大文字コンストラクタ登録、`with handler` 効果操作の先読み登録、および `vector(..., float)` の要素型 `elem_float` 伝播を実装する。
- **Idris 2（`languages/idris2`）**：`is_str`、`Data.Bits`（`.&.`・`.|.`・`xor`・`shiftL`・`shiftR`）、`putStr`、`printLn`、`print`、`sqrt`、`abs`、`negate`、`length`、`prim__strHead`、`strIndex` を実装する。

## 実装しないこと

- ルート `mimoid` クレートの `[dependencies]` 空制約と `--no-default-features` 互換（[ADR 0011](0011-frontend-core-ir-boundary.md)、[ADR 0016](0016-binary-mcore-ir-and-crate-api.md)）の変更。
- 複数ソースファイル間のクロスモジュール型シグネチャ自動推論（`--link-mcor` を跨いだ他ファイル関数の戻り値型 `Float64` / `State` 推論の追加）。本 ADR では単一ファイル内シグネチャ・`vector` 初期化リテラル等からの型伝播までを対象とする。

## 不変条件

- I1: ネイティブ AArch64 および x86_64 コード生成は、`SsaInst::Call` と `SsaTerm::TailCall` で未定義の呼び出し先関数を受けたとき、オフセット `0` 分岐を生成せずコンパイルエラーを返す。
- I2: Haskell フロントエンド（`mimoid-hs`）は遅延リスト（`zipWith`・`(!!)`・`fibs`）・`writeIORef`・`Data.Bits`・`quot`/`rem`・`\case`・`MultiWayIf`・`State` 合成（`bump >> bump` を含む）・`do` 内 `let` パターン分配を Wasm32 とネイティブの双方で一致実行する。
- I3: Scala 3 フロントエンド（`mimoid-scala3`）は高階関数クロージャ適用、2 進数リテラル、`object` 内関数呼び出し直後の `.toString` と `+` 文字列連結を Wasm32 とネイティブの双方で一致実行する。
- I4: OCaml 5 フロントエンド（`mimoid-ocaml`）は `Printf.printf`・`print_endline`・`string_of_int`・相互再帰 `let rec ... and ...` を含む複数モジュール構成を Wasm32 とネイティブの双方で一致実行する。
- I5: F# 8 フロントエンド（`mimoid-fsharp`）は関数値参照・部分適用・パイプライン（`|>`・`>>`）と `printfn "%s"` を Wasm32 とネイティブの双方で一致実行する。
- I6: Koka 3 フロントエンド（`mimoid-koka`）はクロスモジュール ADT コンストラクタ・入れ子タプルパターン・`with handler`・`Float64` `vector`・`sqrt`/`floor`/`ceiling`/`abs` を Wasm32 とネイティブの双方で一致実行する。
- I7: Idris 2 フロントエンド（`mimoid-idris2`）は `Data.Bits` 演算・`sqrt`・文字列 `length`・`putStr`/`printLn` を Wasm32 とネイティブの双方で一致実行する。

| 入力・条件 | 期待される振る舞い | 不変条件 |
| --- | --- | --- |
| AArch64 / x86_64 向け IR に未定義関数の `App` または末尾 `App` を含む | `unknown function '<name>'` エラーを返して終了する | I1 |
| Haskell の `\case`・`MultiWayIf`・`State` 合成・`(!!)`・`do` 内 `let (c, st)` | Wasm32・ネイティブの双方で期待標準出力と一致する | I2 |
| Scala 3 の `def f(x)` を `.toString + " "` 連鎖やクロージャ引数で呼ぶ | `CallClosure(App(f, []), ...)` にならず `App(f, [x])` と文字列結合へ低下する | I3 |
| OCaml の `Printf.printf "%d %d %d\n" a b c` と相互再帰 | 書式通りに各引数を文字列結合・出力し Wasm32・ネイティブが一致する | I4 |
| F# の `5 |> (add1 >> mul2) |> add 10` | `add` へ 1 引数を部分適用したクロージャが生成・実行される | I5 |
| Koka の入れ子 `match col { Black -> match (l, r) ... }` と `vector(3, 1.5)` | 外側と内側の `match` 規則が分離され、`v[0] + v[1]` が `FAdd` で計算される | I6 |
| Idris 2 の `shiftL`/`xor`/`.&.`/`sqrt`/`length`/`putStr`/`printLn` | Wasm32・ネイティブの双方が参照期待出力と一致する | I7 |

## 受けいれ条件

- A1：ルート `tests/native_unknown_fn_adr0024.rs`（`adr0024_i1_...`）および 6 言語それぞれの `languages/<lang>/tests/e2e.rs`（`adr0024_i2_*`〜`adr0024_i7_*`）が `cargo test` で全件通過する。
- A2：6 言語クレートおよび `languages/common` で `cargo fmt --check` と `cargo clippy --all-targets -- -D warnings` が警告ゼロで通過する。
- A3：ルート単一パッケージ（`cargo test --locked --all-targets` と `cargo test --locked --no-default-features --lib --bins --test frontend_core_ir_adr0011 --test binary_mcore_and_crate_api_adr0016`）が回帰なく通過する。

## テスト設計

- ルート統合テスト [tests/native_unknown_fn_adr0024.rs](../../tests/native_unknown_fn_adr0024.rs)：`adr0024_i1_native_rejects_unknown_callee_in_call_and_tailcall` により、AArch64（Darwin / Linux）と x86_64 で未定義関数の直接呼び出し・末尾呼び出しの双方がエラーになることを検証する。
- 各言語クレートの E2E テスト（[haskell](../../languages/haskell/tests/e2e.rs)、[scala3](../../languages/scala3/tests/e2e.rs)、[ocaml](../../languages/ocaml/tests/e2e.rs)、[fsharp](../../languages/fsharp/tests/e2e.rs)、[koka](../../languages/koka/tests/e2e.rs)、[idris2](../../languages/idris2/tests/e2e.rs)）：`adr0024_i2_*`〜`adr0024_i7_*` により、Wasm32（Node）とネイティブ実行の両方が期待標準出力と一致することを検証する。

## トレードオフ

- ネイティブバックエンドの未定義関数エラーは `src/wasm.rs` と同じ呼び出し箇所検査で実装したため、コード生成時の追従コストが小さく、誤った 0 番地ジャンプによる無言ループを確実に防げる。
- F#・Haskell のエータ変換および部分適用は各フロントエンドのローワー内でクロージャ生成として表現したため、MCore IR の不変性を保ったまま高階・パイプライン構文を完結できた。

## 参考文献

- [ADR 0022: マルチモジュール静的リンク契約と 6 言語 E2E 検証](0022-multi-module-linking-and-six-language-e2e.md)
- [ADR 0023: peg-hs v0.1.0-rc10（libpeghs）組み込みによる Emet 外 6 言語フロントエンドの再現可能 Rust ビルド基盤](0023-peghs-libpeghs-language-frontends.md)
