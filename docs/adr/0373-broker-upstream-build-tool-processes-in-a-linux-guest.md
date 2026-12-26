# ADR 0373: Linux ゲスト内のブローカーで上流ビルドツールの子プロセスを起動する

Status: accepted-pending {"depends":["docs/adr/0358-build-upstream-test-dependency-graphs.md","docs/adr/0370-enforce-child-invocation-approvals.md"]}

## 文脈

[ADR 0358](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0358-build-upstream-test-dependency-graphs.md) は実行の隔離を定め、[ADR 0368](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0368-freeze-complete-upstream-test-closures.md) はツールチェーン、閉包、実行入力を固定する条件を定めた。
[ADR 0370](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0370-enforce-child-invocation-approvals.md) は実際の呼び出し元と子の引数を起動前に照合することを求める。
子の起動を内部で決める上流ツールをこの条件で動かすには、ツールが出した要求を受け取り、承認を照合してから、隔離された子を起動する実行経路が要る。

## 調査した事項

`e4eaf2293af947fea744d74c348a6b37b99fb397` の `run-child-stage` は、信頼側が指定する子の起動要求を承認と照合して macOS の Seatbelt 内で実行する。
同じ承認 API の独立したプローブで固定版 Parsec の参照バイナリを空の引数列で実行すると、`Right ()` を得た。
この確認では、上流ビルドツールの実行中に出る子起動の要求を受け取っていない。
現行の `scripts/upstream/isolation.rs` は `posix_spawn` を拒否する。

固定版 Containers の `tests/core/dune` は、コアテストの前処理として `src/core/cpp/cpp.exe` を指定する。 [Containers のビルド定義](https://github.com/c-cube/ocaml-containers/blob/89c581be0fbc719d33f65cedf3f6c5794e098093/tests/core/dune#L1-L21)
別の OCaml の小さな標本では、Dune 3.21.1 が PPX を使う参照実行まで進んだ。
この二つの結果から、固定版 Containers の前処理をブローカー経由で実行できるとは判定できない。
調査の記録は `docs/research/2026-12-26-popular-library-build-failures.md` にある。

SELinux の資料では、実行時のドメイン遷移と、呼び出し元のドメインを変えずに実行する権限は別に定義される。 [SELinux Notebook のドメイン遷移](https://github.com/SELinuxProject/selinux-notebook/blob/main/src/domain_object_transitions.md) · [ファイルの権限](https://github.com/SELinuxProject/selinux-notebook/blob/main/src/object_classes_permissions.md)
Linux の cgroup v2 は、ドメイン cgroup の `cgroup.kill` で対象の木を終了し、`cgroup.events` の `populated` で生存プロセスの有無を報告する。 [Linux カーネル文書](https://docs.kernel.org/6.7/admin-guide/cgroup-v2.html)
これらは機構の仕様であり、今回のゲスト構成とポリシーでは未検証である。

## 実装すること

### 試行単位の Linux ゲストと権限

初回は一回の試行に一つの Linux ゲストを使う案を検証する。
固定したゲストイメージを起動し、SELinux のブローカー用と作業用のドメインを分ける。
作業用ドメインでは、プログラムの直接起動と、実行中のプログラムを直接置き換える操作を禁止する。
子を起動する権限はブローカーに与える。
ブローカーは、承認済み実行物を作業用ドメインへ移して起動する。
作業用ドメインからの直接起動を拒否できることは、ゲスト設定を採用する前に実機で確かめる。

ゲストには固定入力を読み取り専用で渡し、作業領域と出力領域を試行ごとに用意する。
ホストの作業ツリー、認証情報、他の試行の領域は共有しない。
ゲストにネットワークを接続せず、上流ツールに渡す環境と入出力を [ADR 0358](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0358-build-upstream-test-dependency-graphs.md) の承認範囲に限定する。
ブローカーと上流ツールを接続するのは試行内の起動要求用の通信路とする。
ゲストの外とのやりとりは、固定入力の搬入、許可済み出力と実行記録の搬出に限る。

### ツールからブローカーへの起動要求

最初は Dune 3.21.1 に対し、子の起動箇所をブローカーに委譲するアダプターを評価する。
アダプターはツールの固定された派生物として [ADR 0368](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0368-freeze-complete-upstream-test-closures.md) の形式でツールチェーン記録に含める。
この検証には選定した入口のロック済みマニフェストを使い、全 120 件の閉包確定を前提にしない。
起動結果、標準入力・標準出力・標準エラー、終了値、待機とキャンセルは、対象の上流ツールから観測できる契約を保つ。
子を起動するすべての接続点がこの経路を使うことを確認できないビルド入口は、対応済みとして扱わない。

ブローカーはゲスト OS が特定した呼び出し元を、試行と親の承認 ID に結び付ける。
上流ツールが申告した識別子だけで親を決めない。
受け取った要求を [ADR 0370](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0370-enforce-child-invocation-approvals.md) の承認に照合し、ブローカーが固定入力から作った引数と環境で起動する。
孫以降にも同じ照合を適用する。

照合した実行物と入力のバイト、引数、環境、作業ディレクトリ、ファイル記述子が、実際の起動で使われることを強制する。
ブローカーは要求の値をブローカー自身が所有するメモリにコピーしてから照合し、その値から起動の入力を組み立てる。
実行物、実行時依存、固定入力と作業ディレクトリは、承認した固定物か同一性を保持するハンドルに結び付ける。
作業用プロセスが書ける成果物を後の実行物や読み取り入力に使う場合は、先に固定領域へ移し、来歴とダイジェストを再照合する。
照合後に元の要求、未固定のファイル名や呼び出し元のファイル記述子を読み直す経路を作らない。
別スレッドや兄弟プロセスが参照先や内容を差し替えても、起動に渡した値が変わらないことを実機で確認する。

上流側で `posix_spawn` に相当する処理を使う場合は、起動属性とファイルアクションをアダプターで構造化し、ブローカーで独立に強制できるものだけを受け入れる。
強制できない属性・アクションや、アダプターを経由しない起動は拒否する。
照合した固定物・値の同一性、隔離、呼び出し元の識別、事前承認、終了確認のいずれかを起動前に強制できると確認できない環境では、対象の処理を起動しない。

### 未承認の要求の記録と再試行

上流ツールが事前承認にない要求を出した場合は、子のコードを動かさずに拒否し、未承認の要求として記録する。
記録には固定版、入口、適用した計画の識別子、ブローカーが特定した親、要求された実行物と引数、拒否理由を付ける。
まだ確定していない実行物や作業パスは未解決と記録する。
拒否した起動の後続にある要求は観測済みとして扱わない。

メンテナーは、記録と上流ビルド定義・固定入力を照合して、必要な要求を別の工程で凍結・承認する。
承認の記録は [ADR 0368](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0368-freeze-complete-upstream-test-closures.md) と [ADR 0370](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0370-enforce-child-invocation-approvals.md) の形式を使う。
次の試行は改めて固定した計画と承認を読み込み、最初から実行する。
拒否ログから承認の追加や試行の再開を自動で行わない。

### 子孫の停止と成果物の扱い

ブローカーは、試行の全プロセスを実行前に同じドメイン cgroup の配下へ入れ、作業用ドメインに所属変更の権限を渡さない。
親が先に終了した場合や、時間切れ、キャンセルの場合は `cgroup.kill` で試行の木を終了させる。
`cgroup.events` の `populated` が 0 になったことを確認する。
ゲスト側で終了を確認できなければ、外側からゲストを停止し、その試行を失敗と記録する。
途中の生成物や出力を、後の試験や通過数に用いない。

## 実装しないこと

改変せずに任意の上流ツールを動かす汎用の透過対応は扱わない。
ホスト上での `posix_spawn` の許可、解決済み閉包やツールチェーンの新しい形式、通常 CI への追加と時間予算の変更も扱わない。
Dune の前処理の実行と、Mimoid による上流テストの結果照合は、それぞれの工程として記録する。

## 不変条件

- I1: 固定した上流ツールと子孫は作業用ドメインで実行され、子は実際の親の承認と一致した要求についてブローカーだけが起動する。
- I2: 未承認の要求は子が起動する前に拒否され、凍結・承認を経ずに許可へ変わらない。
- I3: 試行を終了するときは子孫が生存しないことを確認し、確認できない場合の出力は採用しない。
- I4: 配布物、隔離能力、起動属性またはファイルアクションが条件を満たさない場合は、対象工程を起動せず理由を記録する。
- I5: 子に実際に渡す実行物と固定入力、引数、環境、作業ディレクトリ、ファイル記述子は、起動前に照合したものと一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 固定版の上流ツールから、承認済みの親・引数・入出力を持つ子起動を要求 | ブローカーが子を起動し、結果と親子の関係を記録する | I1 |
| 同じツールが未承認の引数を要求 | 子を起動せず要求を記録する。新たな審査と承認を経た再試行だけが進む | I1, I2 |
| 作業用ドメインからブローカー外の起動を要求 | OS が起動前に拒否する | I1 |
| 孫が動作する間に親が終了、または試行が時間切れ | ゲスト内の子孫が残らず、時間切れの成果物を採用しない | I3 |
| 隔離の能力検査が不成立、または未対応のファイルアクションを要求 | 対象の起動を拒否し、該当する条件を記録する | I4 |
| 照合後に要求の元データまたは作業側のパス・ファイル内容を変更 | 承認した固定物と値でだけ実行するか、子の起動前に拒否する | I5 |

## 受けいれ条件

- A1: 固定した Linux ゲスト上で、正しい子・孫の起動と、直接起動、別の親、未承認の引数、未対応の起動属性の拒否を無害な標本で確かめる。
- A2: 未承認の要求が記録されても子の起動の印が残らず、別工程で凍結・承認した入力による再試行でだけ起動することを確認する。
- A3: 先に親が終了する標本と時間切れの標本について、子孫の終了および不完全な成果物の不採用を実機で確認する。
- A4: 固定版 Containers のコアテストの前処理を、固定した Dune 3.21.1 のアダプターを通して実行する。実際の子の起動と出力を記録し、同じ固定入力で得た参照側の前処理結果と照合する。同じ Dune、アダプター、固定版 Containers で、対象の前処理の引数を一要素だけ承認から外した試行も行い、子の起動前に拒否されることを確認する。利用できない機能があれば、観測した依存・起動の制約を記録し、この条件を充足とは扱わない。
- A5: 照合と実行の間に、別スレッドまたは兄弟プロセスから要求と作業側の入力を変える標本で、承認と異なる値やバイトが子に渡らないことを確認する。

## テスト設計

`root_adr0373_i1_i4_a1_brokers_approved_child_requests` は、子と孫がそれぞれ起動時に印を残す標本を使う。
`root_adr0373_i2_a2_records_denied_requests_before_review` は、未承認の要求を拒否した試行と、別の承認を読み込んだ試行の印と記録を比較する。
`root_adr0373_i3_a3_confirms_guest_process_termination` は、時間切れと親の終了を注入し、終了確認できない場合にゲストを破棄する経路も確かめる。
`root_adr0373_i5_a5_launches_the_verified_bytes_and_arguments` は、照合と起動を別の観測点で記録し、同時に入力を書き換える無害な標本で、実際に渡された入力・引数・環境を突き合わせる。
`root_adr0373_a4_runs_pinned_dune_preprocessing` は Containers の固定版と Dune の固定物、前処理の要求と結果、参照との差分を [ADR 0368](https://github.com/tett23/mimoid/blob/e4eaf2293af947fea744d74c348a6b37b99fb397/docs/adr/0368-freeze-complete-upstream-test-closures.md) の試行記録にまとめる。

## トレードオフ

専用のゲストと起動ブローカーを使うと、ホストに依存する隔離と上流ツールの引数照合を切り離して検証できる。
ビルドツールごとに起動のアダプターと意味の照合が必要になり、未対応のツールは環境不能として残る。
直接起動を外から記録する案では実際に使われた入力を調べられるが、起動前の承認や終了時の所属を保証する条件には使えない。

## 参考文献

- [SELinux Notebook のドメイン遷移](https://github.com/SELinuxProject/selinux-notebook/blob/main/src/domain_object_transitions.md) と [ファイルの権限](https://github.com/SELinuxProject/selinux-notebook/blob/main/src/object_classes_permissions.md)。
- [Linux カーネル文書 cgroup v2](https://docs.kernel.org/6.7/admin-guide/cgroup-v2.html)。
- [固定版 Containers の Dune テスト定義](https://github.com/c-cube/ocaml-containers/blob/89c581be0fbc719d33f65cedf3f6c5794e098093/tests/core/dune#L1-L21)。
