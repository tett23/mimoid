# 6 言語（Haskell, Koka, Lean 4, Idris 2, Agda, OCaml 5）の言語設計と最適化の比較調査

## 概要

本研究は、`emet` の次期言語機能およびコンパイラ最適化の ADR を設計するため、純粋関数型、代数的エフェクト、および依存型を代表する 6 言語（Haskell (GHC)、Koka、Lean 4、Idris 2、Agda、OCaml 5）の公式仕様および研究資料を調査し、現行 `emet`（`39ca02d`）との差分を整理したものである。

調査の結果、`emet` は Rank-N 型（[Emet ADR 0076](https://github.com/tett23/emet/blob/main/docs/adr/0076-add-rank-n-types-and-type-operators.md)）、行カインド `Row`（[Emet ADR 0077](https://github.com/tett23/emet/blob/main/docs/adr/0077-row-kind-and-row-parameterized-types.md)）、カインド多相（[Emet ADR 0078](https://github.com/tett23/emet/blob/main/docs/adr/0078-prenex-kind-polymorphism.md)）、LIA 精製型、GADT、および Maranget 網羅性検査を備える一方、次の 3 領域に明確な拡張余地があることが分かった。
第一に、`deriving` が `Eq`, `Ord`, `Show` の 3 クラスに限定され、`Row` カインドもエフェクト行専用であって行多相レコードが未実装である点である。
第二に、数量型（QTT の `0` / `1` / `ω` による消去と線形性）、`with` 抽象（中間式による依存パターン照合と一般化）、および `absurd` パターン（`()`）が未実装である点である。
第三に、`mcore` における `evidence` は型クラス辞書の特殊化にとどまり、Koka 流の代数的エフェクトに対する Evidence Passing 変換および Perceus 参照カウント再利用最適化が未導入である点である。

未確認事項として、これらの拡張を同時導入した際の型推論器の単一化計算量と、LSP 応答予算（`<= 16` ms）および PR CI 予算（`<= 300` s）への実測影響は、各 ADR の実装時ベンチマークで計測する必要がある。

## 対象と調査領域

| 言語 | 主な調査対象機能 | 現行 `emet`（`39ca02d`）の現状 |
| --- | --- | --- |
| Haskell (GHC) | `DerivingVia`, `GHC.Generics`, `LinearTypes` (`%1 ->`), `OrPatterns`, `-Wincomplete-patterns` | `deriving (Eq, Ord, Show)` のみ（`src/explain.rs:410`, `src/typesys.rs:13181`） |
| Koka | 行多相エフェクトとレコード、Generalized Evidence Passing、Perceus 参照カウント再利用 | `Kind::Row` は `EffRow` 専用（`src/typesys.rs:554, 680-779`）。エフェクトは証拠渡し未導入 |
| Lean 4 | `deriving` ハンドラ、依存パターン照合とドットパターン、タクティク連携（`omega` / `lia`） | LIA ソルバと GADT はあるが、拡張可能 `deriving` ハンドラは無い |
| Idris 2 | 定量型理論 QTT（`0`, `1`, `ω`）、消去保証、線形値に対するパターン照合規則 | 数量（multiplicity）追跡が無く、実行時消去と線形資源の静的検査が無い |
| Agda | `with` 抽象、`absurd` パターン（`()`）、宇宙多相、`{{ }}` インスタンス引数 | Maranget 網羅性検査（`src/pattern.rs:1-33, 673`）はあるが、`with` 抽象と `()` が無い |
| OCaml 5 | `Effect.Deep` / `Shallow`、ファンクタとモジュールシグネチャ、局所割当と一意性モード | モジュールは静的解決中心で、ファンクタや局所割当と一意性モードは無い |

## 6 言語の知見と `emet` への統合構図

```mermaid
flowchart TD
    subgraph Langs["参照 6 言語の核心機構"]
        HK["Haskell: DerivingVia / Generics / OrPatterns"]
        KK["Koka: 行多相レコード / Evidence Passing / Perceus"]
        LN["Lean 4: deriving ハンドラ / 依存照合"]
        ID["Idris 2: QTT (0, 1, ω) 消去と線形性"]
        AG["Agda: with 抽象 / absurd () パターン"]
        OC["OCaml 5: 局所割当と一意性モード / ファンクタ"]
    end

    subgraph EmetNext["emet への段階的取り込み案"]
        A86["ADR 0086: 行多相レコードと DerivingVia / Generic 導出"]
        A87["ADR 0087: QTT (0, 1, ω) と with / absurd 依存パターン照合"]
        A88["ADR 0088: エフェクト Evidence Passing と Perceus 再利用最適化"]
    end

    KK --> A86
    HK --> A86
    LN --> A86
    ID --> A87
    AG --> A87
    HK --> A87
    KK --> A88
    OC --> A88
```

## 詳細分析

### 1. 構文および型レベルの表現力（行多相レコードと `DerivingVia`）

Koka では `Row` カインドがエフェクト行だけでなく拡張可能レコード（構造的レコード）と自然に統一されている。
一方、現行の `emet` は [Emet ADR 0077](https://github.com/tett23/emet/blob/main/docs/adr/0077-row-kind-and-row-parameterized-types.md) により `Kind::Row` と `EffRow`（`src/typesys.rs:554, 680-779`）を導入済みであり、この基盤をレコード型へ拡張することで、フィールドの追加、射影、および行変数による多相関数を型安全に記述できる。

また、`emet` の `deriving` 節は `src/typesys.rs:13181`（`register_deriving`）で `Eq`, `Ord`, `Show` に固定されている。
GHC の `DerivingVia`（`Coercible` 相当の表現同値に基づく導出）と `Generics`（`Generic` / `Generically`）、および Lean 4 の構造に基づく導出機構を取り入れることで、利用者が定義した任意のデータ型に対して `Semigroup`, `Monoid`, `Functor`, `Foldable`, `Traversable`, `Hashable`, `Arbitrary` / `Gen` などのインスタンスをボイラープレート無しで導出できるようになる。

### 2. 依存型と線形性の統合（QTT と `with` / `absurd` パターン照合）

Idris 2 の Quantitative Type Theory（QTT）は、すべての束縛に数量 `0`（コンパイル時専用、実行時消去）、`1`（線形、ちょうど 1 回使用）、`ω`（非制限）を与える。
特に `0`-multiplicity の引数を実行時にパターン照合することを禁止する規則により、依存型インデックス（例えば `Vec n a` の長さ `n`）を実行時に誤って消費するバグや不要な実行時コストを完全に防げる。
同時に、数量 `1` は GHC の `LinearTypes`（`%1 ->`）および OCaml 5 の一意性モードと同じく、純粋関数の中で `Array` や `ByteString` のインプレース更新を安全に表現する型レベルの契約を与える。

さらに、Agda の `with` 抽象（`filter` 等の中間式をパターン照合しつつ、依存型のゴールとコンテキストをその式で一般化する機構）と `absurd` パターン（`()` による到達不能枝の明示的棄却）、および GHC の `OrPatterns` を導入することで、現行の Maranget 網羅性検査（`src/pattern.rs:673-789`）を依存型、GADT、および精製型の実用的な証明および分岐記述へ引き上げられる。

### 3. ランタイムと中間表現の最適化（Evidence Passing と Perceus）

現行 `emet` の `src/compiler/mcore.rs:521-667` には `evidence` による型クラス辞書の特殊化が実装されているが、代数的エフェクトの実行はハンドラ探索のオーバーヘッドを伴う。
Koka の Generalized Evidence Passing（Xie & Leijen）は、行多相エフェクト変数 `| e` を実行時の evidence vector へ写像し、エフェクト操作呼び出しをスタック走査無しの O(1) インデックス参照へ変換する。

あわせて、Koka の Perceus（厳密参照カウントとコンパイル時再利用解析）および OCaml 5 の局所割当（スタックおよびリージョン確保）を取り入れることで、GHC や OCaml のような大規模 GC に頼らず、WASM（`wasm32-wasip1`）およびネイティブ双方で高速かつ予測可能なメモリ寿命を実現できる。
特に QTT の数量 `1`（[Emet ADR 0087](https://github.com/tett23/emet/blob/main/docs/adr/0087-qtt-multiplicities-and-dependent-pattern-extensions.md)）と Perceus の一意性再利用解析を組み合わせると、更新が確実にインプレース化されるため相乗効果が高い。

## 参考文献

- GHC User's Guide (`DerivingVia`, `LinearTypes`, `GHC.Generics`, `OrPatterns`, `-Wincomplete-patterns`): `https://downloads.haskell.org/ghc/latest/docs/html/users_guide/`
- Koka Language Specification & Papers (Row polymorphism, Generalized Evidence Passing, Perceus: Garbage Free Reference Counting with Reuse): `https://koka-lang.github.io/koka/doc/book.html`
- Lean 4 Manual & Theorem Proving in Lean 4 (Type Classes, Deriving Instances, Dependent Pattern Matching, Tactics): `https://lean-lang.org/documentation/`
- Idris 2 Documentation (Quantitative Type Theory, Multiplicities, Dependent Pattern Matching): `https://idris2.readthedocs.io/en/latest/`
- Agda User Manual (With-abstraction, Absurd patterns, Universe polymorphism, Instance arguments): `https://agda.readthedocs.io/en/latest/`
- OCaml 5 Manual & Modal Memory Management Research (Effect handlers, Modules/Functors, Local allocations & Uniqueness modes): `https://ocaml.org/manual/5.2/index.html`
- 現行 `emet`（`39ca02d`）: `src/typesys.rs`, `src/pattern.rs`, `src/compiler/mcore.rs`, `src/explain.rs`
- [Emet ADR 0076](https://github.com/tett23/emet/blob/main/docs/adr/0076-add-rank-n-types-and-type-operators.md), [Emet ADR 0077](https://github.com/tett23/emet/blob/main/docs/adr/0077-row-kind-and-row-parameterized-types.md), [Emet ADR 0078](https://github.com/tett23/emet/blob/main/docs/adr/0078-prenex-kind-polymorphism.md)
