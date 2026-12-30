# ADR 0456: 操作名と別のエフェクト同一性を mcore-ir で渡す

Status: accepted-pending

## 文脈

Emet では、エフェクト要求を呼び出し先から呼び出し元へ合成し、呼び出し元のハンドラを呼び出し先へ継承する。
同じエフェクト名に異なる型引数を与えた作用は、別のハンドラへ届く必要がある。
多相関数の本体にある作用の型引数は、関数を呼ぶ位置で確定する。
Emet のエフェクト伝播 ADR（`tett23/emet/docs/adr/0181-infer-and-check-propagated-effects.md`）は、操作名とは別に解決済みの型引数とリテラル引数を mcore-ir へ渡し、評価器とコンパイル済みプログラムの選択を一致させると定めた。

現行の mcore-ir は、操作の名前を文字列で保持する。
その名前に型引数を符号化すると、同じ多相関数を異なる型で呼ぶときに、本体の操作名を呼び出しごとに変更できない。
Emet の `askOnce :: a -> <Tagged a> Int` を二つの型で呼ぶ回帰テストは、型検査後の評価器で `E04001 unhandled effect operation Tagged.ask` になった（Emet の `tests/adr0181_handlers.rs`）。
そこで、この ADR は、作用の同一性を独立した IR 値として表し、関数の呼び出しをまたいで型引数の証拠を渡す契約を定める。

## 調査した事項

現行の `FrontendExpr::Perform` は `eff`、`op`、`args` を持ち、`FrontendHandler` は `op` と節の本体などを持つ（`crates/mimoid-ir/src/frontend_ir.rs`）。
`CoreHandler` も `op` を保持する（`crates/mimoid-ir/src/mcore/ir.rs`）。
`lower_algebraic_effects` の証拠ベクトルは、操作名の文字列をソートして `op_to_slot` を作り、作用の降下でその名前からスロットを選ぶ（`crates/mimoid-ir/src/mcore/effects.rs`）。

MCOR バイナリは v1 と v2 を受け付け、v2 の既知のフラグには `0x0200` までを割り当てている（`crates/mimoid-ir/src/frontend_ir.rs`）。
現行の `Perform` はタグ 19、`Handle` はタグ 20 で書き出す。
[ADR 0232](https://github.com/tett23/mimoid/blob/cbc90e79ebbd83cf2f0c2f0154a2fae115e4c7ac/docs/adr/0232-run-nested-effect-handlers-correctly.md) は入れ子のハンドラを経路ごとに下げる処理を定めている。

## 実装すること

### エフェクト同一性

操作を `effect` の宣言と `op` の組で識別し、エフェクトのインスタンスを別の `EffectKey` で識別する。
`EffectKey` はフロントエンドが同一性を決めたエフェクト名と、順序のある型引数およびリテラル引数の構造を保持する。
Emet では、同名エフェクトをモジュールにかかわらず同じ操作とする既存規則に合わせ、エフェクト名を渡す。
型引数には型構築子の宣言元、名前、子の型を含め、リテラル引数には種類と値を含める。
数値の同値性や引数なし要素と引数つき要素の要求充足はフロントエンドが確定し、バックエンドには対応付けられた完全なキーを渡す。
キーの比較は構造的に行い、表示文字列やハッシュ値だけでは一致を決めない。

`FrontendExpr::Perform` に `effect_key` を、`FrontendHandler` に `effect_match` を追加する。
降下後の `CoreExpr::Perform` と `CoreHandler` にも同じ情報を保持する。
`eff` と `op` は従来の操作の解決、ホスト ABI、および診断に用いる。
`op` は証拠ベクトルのスロット選択に用い、`effect_key` と `effect_match` はそのスロット内でのハンドラ選択に用いる。
フロントエンドが要求充足を判定し、具体キーとの完全一致か、引数なしの許容されたエフェクト名による一致かを `effect_match` に記す。
たとえば Emet の `File` が `File "s"` を満たす場合は広い一致を使い、`State` と `State s` の間には使わない。
証拠ベクトルの静的スロットは従来どおり操作名ごとに一つ置く。
同じ操作のスロットには、実行時に有効なキー付きハンドラの候補を深い側から順に保持する。
型引数が異なる作用に対して静的スロットを全列挙しない。

### 多相関数の証拠

呼び出し時に確定する型引数を渡すため、`EffectKeyExpr` の各引数を型構築子への再帰的な適用、既知のリテラル、または関数の証拠引数への参照として表す。
`Tagged (List a)` のキーは、`List` の子に `a` の証拠参照を置いて組み立てる。
フロントエンドは、型変数を含むエフェクトを使う関数へ `FrontendValType::EffectWitness` の隠れた引数を追加する。
`FrontendExpr::MakeEffectWitness` は型構築子と型引数またはリテラル引数から不透明な証拠値を作る。
直接呼び出しとクロージャ呼び出しの両方で、この値または呼び出し元の証拠引数を通常の引数として渡す。
依存するリテラル引数は、値の種類を明示した変換から同じ証拠値を作る。
コンパイル時のリテラルと実行時の値には同じ正規化を適用し、数値の同値性とタプルの順序を保つ。
クロージャが関数の外へ脱出するときも、その証拠を環境に保持する。
Mimoid は証拠値を `ValType::EffectWitness` として扱い、既存の関数引数、クロージャ環境、再帰呼び出しを通じて渡す。
証拠値はタグつきの不変な構造を持ち、実行時の比較でもハッシュ値だけでは一致を決めない。
`EffectWitness` は内部の値型とし、公開関数の既存 ABI の引数や戻り値には出さない。

ハンドラを設置するときは、その節の `EffectKeyMatchExpr` を現在の証拠引数で解決する。
`perform` でも同じ規則でキーを得る。
作用は有効なハンドラを内側から順に探し、操作とキーの照合規則が一致する最初の節を選ぶ。
外側の異なる型引数のハンドラは、そのまま有効である。
`resume` 後とハンドラのスコープを抜けた後は、それぞれの継続に対応する証拠とハンドラ環境を復元する。
この規則を入れ子のインライン経路、関数をまたぐ証拠ベクトル経路、およびバウンス経路で共通に適用する。
証拠ベクトル経路は従来の操作名スロットを読み、その中の候補を順に比較して節を選ぶ。
バウンス経路の yield は操作名とキーを運び、再開先で同じ順に候補を比較する。
継続は候補の順序と証拠値を保持し、`resume` で復元する。
同じキーが二重に設置された場合は最初の候補が処理する。

### MCOR と既存入力

MCOR v2 に `MCORE_BIN_FLAG_EFFECT_KEYS_V2 = 0x0400` を追加する。
このフラグのある入力に限り、タグ 19 の `Perform` とタグ 20 の各ハンドラ節へキー式の符号化を追加する。
キー式の値は、構造化されたエフェクト名、タグつき引数列、および証拠引数の参照として符号化する。
`MakeEffectWitness` は式タグ 34 で符号化し、`EffectWitness` の値型にも v2 の新しいタグを割り当てる。
読み取り時は長さ、型タグ、証拠参照、式の深さを検証し、不正な入力を診断で拒否する。
書き出し後に読み取ったキーは構造的に一致し、同じモジュールを再符号化したバイト列は一致する。

フラグを持たない v1/v2 入力は従来の形式で読み、従来どおり操作名によって処理する。
キーを持つ入力と古い入力をリンクするときは、古い側の操作をその操作名の既定キーとして扱う。
同じエフェクトに型引数別キーと既定キーが混在する場合は、誤ったハンドラ選択を起こす前にリンク時の診断で拒否する。

### Emet との接続

Emet は、静的型検査で確定した型引数とリテラル引数を `effect_key` に渡す。
型変数を含む作用には、呼び出し時に具体化する証拠引数を渡す。
Emet の現在の操作名に型引数を足す暫定表現は取り除き、操作名を `Effect.op` の形に戻す。
両リポジトリの連携テストで、評価器、ネイティブ、および Wasm の値と未処理エフェクトの診断を比較する。

## 実装しないこと

エフェクト行の型検査と行推論はフロントエンドが担う。
単一ショット継続の制限は変更しない。

## 型とデータ構造

```rust
struct EffectKey {
    effect: String,
    args: Vec<EffectKeyArg>,
}

enum EffectKeyArg {
    Type { origin: String, name: String, args: Vec<EffectKeyArg> },
    Literal(LiteralIdentity),
}

struct EffectKeyExpr {
    effect: String,
    args: Vec<EffectKeyArgExpr>,
}

enum EffectKeyArgExpr {
    Type { origin: String, name: String, args: Vec<EffectKeyArgExpr> },
    Literal(LiteralIdentity),
    EvidenceParam(u32),
    FromValue { value: Box<FrontendExpr>, kind: LiteralKind },
}

enum EffectKeyMatchExpr {
    Exact(EffectKeyExpr),
    EffectWide(String),
}

// FrontendExpr::MakeEffectWitness { arg: EffectKeyArgExpr }
// FrontendValType::EffectWitness
// ValType::EffectWitness
```

`LiteralIdentity` は整数、有理数、文字、文字列、Symbol、およびタプルのタグつき値を表す。
`EvidenceParam` は `EffectWitness` 型を持つ隠れた仮引数の番号を指す。
`FromValue` は実行時のリテラル値を、指定された種類の証拠へ変換する。
`EffectWide` はフロントエンドが広い要求充足を許可したハンドラだけに付ける。
既知の型のキーと証拠引数の参照で表せない未解決の型変数は、コンパイル時に拒否する。

## 不変条件

- I1: 同じハンドラ環境で操作名が等しくても `EffectKey` が異なる作用は別のハンドラを選び、型引数の構造が等しい作用は同じハンドラを選ぶ。
- I2: 型変数を持つ関数を異なる型で適用しても、各呼び出しの証拠が作用地点まで届き、適用先に一致するハンドラが選ばれる。
- I3: 同じキーのハンドラが重なると内側が優先され、内側のスコープを抜けると外側の選択に戻る。
- I4: フラグなしの既存 MCOR の読み書きと実行結果は変わらず、新しいフラグを持つ MCOR のキーは往復後に一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 型引数なしの操作を古い MCOR で渡す | 既存と同じ結果 | I4 |
| `Tagged Int` の作用を `Tagged Int` のハンドラで処理する | ハンドラが選ばれる | I1 |
| `Tagged Int` の作用に `Tagged String` のハンドラだけがある | 未処理作用の診断になる | I1 |
| `File "s"` の作用に `File` の広いハンドラがある | そのハンドラを使う | I1 |
| 同じ多相関数を `Int` と `String` で呼ぶ | 呼び出しごとに対応するハンドラが選ばれる | I2 |
| `Tagged (List a)` を使う関数を `Int` と `String` で呼ぶ | `List Int` と `List String` のキーをそれぞれ構築する | I2 |
| 二重の `Tagged Int` ハンドラと外側の `Tagged String` ハンドラ | 内側の `Tagged Int` を使い、離脱後は外側を使う | I1, I3 |
| `Tagged Int` を起こすクロージャが呼び出し元を脱出する | 捕捉した証拠が保持される | I2 |
| 新フラグを持つ MCOR を読み書きする | キーを失わず、再符号化したバイト列が等しい | I4 |

## 受けいれ条件

- A1: MCOR v1/v2 と追加フラグの round trip と不正入力診断が、IR 直接構築とバイナリの両方で通る。
- A2: インライン、証拠ベクトル、およびバウンスの経路で I1 から I3 を確認する。
- A3: Emet の多相関数の直接呼び出し、関数値とクロージャ、再帰、`resume`、同型上書き、型引数別共存を評価器、ネイティブ、および Wasm で確認する。

## テスト設計

`tests/effect_keys_adr0456.rs` に `ADR 0456 I1: 型引数別のハンドラ選択`、`ADR 0456 I2: 多相呼び出しで証拠を渡す`、`ADR 0456 I3: 内側の上書きと離脱後の復帰`、`ADR 0456 I4: MCOR の旧形式と新形式を読む` を追加する。
`ADR 0456 A1: バイナリの往復と不正入力を検査する`、`ADR 0456 A2: 三つの降下経路でキーを保つ`、`ADR 0456 A3: Emet の多相呼び出しを三つの実行経路で確かめる` を連携テストに含める。

## トレードオフ

関数間で型引数の証拠を渡すため、作用を含む多相関数の引数とクロージャ環境が増える。
一つの操作に複数のハンドラが有効な場合、証拠ベクトル経路は該当スロット内で候補を比較する分だけ作用の処理時間が増える。
同じ作用を異なる型で呼ぶ場合でも、関数本体を型ごとに複製せずに済む。

## 参考文献

- [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0093](0093-mcore-generalized-evidence-passing.md)
- [ADR 0232](https://github.com/tett23/mimoid/blob/cbc90e79ebbd83cf2f0c2f0154a2fae115e4c7ac/docs/adr/0232-run-nested-effect-handlers-correctly.md)
- Emet のエフェクト伝播 ADR（`tett23/emet/docs/adr/0181-infer-and-check-propagated-effects.md`）
