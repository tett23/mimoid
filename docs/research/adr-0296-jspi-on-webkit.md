# 深い評価を JSPI でつなぐ試作を、WebKit の Web Worker で動かした結果

## 概要

[ADR 0296](../adr/0296-chain-wasm-stacks-for-deep-evaluation.md) の試作を、Aleph と同じ WebKit の Web Worker で動かした。
0296 が決めた上限の 100 では、10 万要素の七つの式のうち、`foldr (+)`、`foldl (+)`、`Maybe` の `mapM`、`partition` の四つがスタックであふれた。
上限を 25 に下げると、試した六つの式が全て、期待の値を返した。

これに対して、Chrome の Web Worker では、上限 100 のままで七つの式が全て値を返した。

WebKit であふれるのは、Web Worker のスタックが小さいためと推測する。
0296 の上限は、大きなスタックで動く `jsc` で確かめた値なので、この違いを捉えていなかった。

したがって、0296 を WebKit で使うには、上限を 25 以下に下げる必要がある。
Safari のアプリと Aleph そのものでは動かしていない。

## 範囲と方法

調査は 2026-12-24 に行った。
確かめた問いは、0296 の仕組みが、Aleph の使う webview で動くかである。

### 環境

| 項目 | 値 |
| --- | --- |
| OS | macOS 27.0（ビルド 26A428）、aarch64 |
| WebKit | 22625.1.29.11.27（`WKWebView` のバンドルの版） |
| Chrome | 159.0.8154.113、`--headless=new`、使い捨てのプロファイル |
| 試作 | mimoid の `ece6d584` に、[ADR 0295](../adr/0295-lower-haskell-boolean-operators-to-branches.md) と 0296 の試作を載せたもの。0296 の調査と同じで、main には無い |

計測の間、同じ機械で別の処理が動いていた。
負荷の平均（load average）は約 20 から 33 だった。
時間は目安であり、版どうしの速さの比較には使えない。
WebKit の時間は、次の節の「画面の無いページの制限」の影響も受けている。

### 動かしかた

Aleph の macOS 版は、`WKWebView` を使う [P1]。
そこで、画面を出さない小さな Swift のプログラムで `WKWebView` を作り、同じ条件のページを開いた。

- 配りかたは、Aleph と同じ形の `tauri://localhost` を、独自のスキームで返すものを主に使った。`http://localhost` でも、上限 100 の `foldr`、`mapM` はあふれ、上限 25 の `foldr`、`foldl`、`iterate` は値を返した。
- Content Security Policy（CSP）は、Aleph の設定の値をそのまま付けた [P2]。`script-src` に `'wasm-unsafe-eval'` を含む。
- Worker は、Aleph と同じ module Worker である [P3]。
- Chrome には、同じページと CSP を `http://127.0.0.1` で配った。

「上限」は、新しいスタックに移るまでに重ねてよい、サンクを求める呼び出しの数である。
0296 は、これを 100 と決めている。

### 画面の無いページの制限

WebKit は、見えていないページの処理を遅らせるか、止める。
画面を出さない `WKWebView` は、これに当たる。

設定を変えずに動かすと、15 秒間だけ回る JavaScript のループが、25 秒待っても終わらなかった。
はじめの計測では、この状態に気づかず、上限 25 の `mapM` と `partition` が「返らない」と読み違えた。
`sample` で採った標本が全て一つの番地にあり、CPU の使用率が 0% だったのは、プロセスが止められていたためと推測する。

そこで、`inactiveSchedulingPolicy` を `.none` にし、見えないページを遅らせる二つの設定を切った。
この設定では、同じループが終わり、読み違えた式も値を返した。
ただし、遅れは残った。
1 秒ごとにループの回った回数を数えると、2 秒目からは、1 秒目の 2 割から 4 割だった。
このため、動き始めて 1 秒を過ぎてからの時間は、実際より長い。

## 結果

JSPI の `WebAssembly.promising` と `WebAssembly.Suspending` は、WebKit と Chrome の、ページと Web Worker のどちらにもあった。
Aleph の CSP の下で、Wasm の読み込みと JSPI は、違反を出さずに動いた。

次の表は、Web Worker で 10 万要素を動かした結果である。
「あふれ」は `RangeError: Maximum call stack size exceeded` を表す。
時間は、値が返った全ての回の、最小と最大である。
返った値は、全て期待の値と同じだった。

| 式 | WebKit、上限 100（ms） | WebKit、上限 50（ms） | WebKit、上限 25（ms） | WebKit、上限 12（ms） | Chrome、上限 100（ms） |
| --- | --- | --- | --- | --- | --- |
| `foldr (+) 0 xs` | あふれ | あふれ | 700 から 965 | 716 から 3,936 | 78 |
| `foldl (+) 0 xs` | あふれ | 152 | 138 から 197 | 134 から 1,112 | 120 |
| `iterate (+ 1) 0 !! n` | 133 から 149 | 128 | 122 から 763 | 測っていない | 72 |
| `mapAccumL` | 305 から 355 | 282 | 395 から 3,443 | 測っていない | 144 |
| `mapM`（`Maybe`） | あふれ | あふれ | 14,293 から 18,229 | 9,330 | 227 |
| `partition even xs` | あふれ | あふれ | 6,533 から 11,437 | 18,572 | 288 |
| `Data.Map` の `foldr` | 16,969 | 測っていない | 測っていない | 測っていない | 2,332 |

WebKit の `mapM` と `partition` は、Chrome よりずっと長くかかった。
どれだけが WebKit の JSPI の遅さで、どれだけが見えないページの遅れかは、分けて計っていない。
参考に、同じ Wasm を `jsc` で動かすと、上限 25 の `mapM` は 4.0 から 4.4 秒、`partition` は 3.3 から 3.5 秒だった。

新しいスタックを使わない今の版の `foldr` は、WebKit でも Chrome でもあふれた。

WebKit のページで、Web Worker を使わずに動かすと、上限 100 でも `foldr`、`mapM`、`partition` が値を返した。

### スタックの大きさ

WebKit の Web Worker のスタックは、ページのスタックよりずっと小さい。
何もしない JavaScript の関数を再帰で呼ぶと、WebKit のページでは 53,000 から 73,000 段、Web Worker では 4,193 段であふれた。
Chrome では、ページで 11,750 段、Web Worker で 5,349 段だった。

macOS に付属の `jsc` でも、スタックの上限を下げると同じ結果になる。
`--maxPerThreadStackUsage=500000` を付けると、上限 100 の `foldr` と `mapM` は `RangeError` になった。
`5000000` では、どちらも値を返した。
0296 の `jsc` の計測は、`jsc` の既定のスタックで行ったので、この違いを捉えていなかった。

## 事実と推測

| 事柄 | 区別 | 根拠 |
| --- | --- | --- |
| WebKit の Web Worker で、上限 100 の `foldr`、`foldl`、`mapM`、`partition` があふれる | 事実 | 結果の表 |
| 上限 25 では、試した六つの式が WebKit の Web Worker で値を返す | 事実 | 結果の表 |
| あふれるのは、Web Worker のスタックが小さいためである | 推測 | 再帰の段数と、`jsc` のスタックを絞った結果が合う |
| 画面の無いページは、設定を変えないと止められることがある | 事実 | 15 秒のループが終わらなかった |
| 上限を 25 にした 0296 は、見えているページで実用になる速さである | 未確認 | 遅れの無い条件で計っていない |

## 確かめていないこと

- Safari のアプリでの動き。
- Aleph そのものでの動き。
- macOS 27.0 のほかの版と、ほかの版の WebKit での動き。
- 見えているページでの時間。
- 上限 25 の `Data.Map` の `foldr`。

## 再現の手順

次の四つのファイルを使う。
`site/` に、`index.html`、`page.js`、`worker.js` と、試作のコンパイラで作った Wasm を置く。

試作のコンパイラは、main に無い。
このため、main だけからは、Wasm を作れない。
0296 を実装した後は、`--wasm-stack chained` の Wasm で同じことを試せるが、取り込みと公開の名前が試作と違うので、`worker.js` を合わせる必要がある。

1. 式を `main = print (…)` に入れた Haskell のプログラムを、試作のコンパイラで `--target wasm32-unknown-unknown` を付けてコンパイルする。上限は、環境変数 `MIMOID_SEG` で渡す。
2. `swiftc -O wk.swift -o wk` でビルドする。
3. `./wk tauri <site の絶対パス> <CSP> <Wasm の名前>,…` で動かす。Wasm の名前は `.wasm` を除いて書く。前に `page:` を付けると、Web Worker でなくページで動く。
4. 名前に `beat` を渡すと、Wasm を動かさず、1 秒ごとにループの回った回数を 14 回数える。ページが遅らされていないかを、これで確かめる。

式は次のとおりである。
`xs` は `[1 .. n]`、`n` は `100000` である。

| 名前 | 式 |
| --- | --- |
| `foldr` | `foldr (+) 0 xs` |
| `foldl` | `foldl (+) 0 xs` |
| `iterate` | `iterate (+ 1) 0 !! n` |
| `mapAccumL` | `fst (mapAccumL (\a x -> (a + x, x)) 0 xs)` |
| `mapM` | `fmap length (mapM (\x -> if x > n then Nothing else Just x) xs)` |
| `partition` | `let (a, b) = partition even xs in (length a, length b)` |
| `Data.Map` の `foldr` | `M.foldr (+) 0 (M.fromList (zip xs xs))` |

`index.html`:

```html
<!doctype html><meta charset=utf-8><title>jspi</title><script type=module src="./page.js"></script>
```

`page.js`:

```js
const send=(s)=>{const h=window.webkit?.messageHandlers?.out;if(h)h.postMessage(String(s));else fetch('/log',{method:'POST',body:String(s)})};
addEventListener('securitypolicyviolation',e=>send('CSP violation: '+e.violatedDirective+' '+e.blockedURI));
send(`page: ${location.protocol}//${location.host} promising=${typeof WebAssembly.promising} Suspending=${typeof WebAssembly.Suspending}`);
{let d=0;const rec=()=>{d++;rec()};try{rec()}catch{};send('page JS recursion depth '+d)}
self.__send=send;
if(location.hash.startsWith('#page:'))import('./worker.js'+location.hash);else{
const w=new Worker(new URL('./worker.js'+location.hash,import.meta.url),{type:'module'});
w.onmessage=e=>send(e.data);w.onerror=e=>{send('worker error: '+e.message);send('DONE')};
}
```

`worker.js`:

```js
const say=(o)=>self.document?self.__send(o):postMessage(o);
const names=new URL(self.location).hash.slice(1).replace('page:','').split(',');
const run=async(name)=>{
  const m=await WebAssembly.compile(await (await fetch(name+'.wasm')).arrayBuffer()); let mem,e,force,n=0,out=''; const imp={};
  const chained=WebAssembly.Module.exports(m).some(x=>x.name==='__force');
  for(const {module:f,name:k} of WebAssembly.Module.imports(m))(imp[f]??={})[k]=()=>{throw new Error(k)};
  const put=p=>{const a=Number(p&0xffffffffn);if(a){const l=new DataView(mem.buffer).getUint32(a+8,true);out+=new TextDecoder().decode(new Uint8Array(mem.buffer,a+16,l))}return 0n};
  const deep=async p=>{const d=e.__seg_depth.value;e.__seg_depth.value=0;n++;await null;const r=await force(p);e.__seg_depth.value=d;return r};
  imp.golem_host.rt_putstr=chained?new WebAssembly.Suspending(p=>{if(e.__seg_flag.value){e.__seg_flag.value=0;return deep(p)}return put(p)}):put;
  e=(await WebAssembly.instantiate(m,imp)).exports;mem=e.memory;
  const t=performance.now();
  if(chained){force=WebAssembly.promising(e.__force);await WebAssembly.promising(e.mimoid_entry)()}else e.mimoid_entry();
  return `${out.trim()} segments=${n} ms=${(performance.now()-t).toFixed(0)}`;
};
(async()=>{
  if(names[0]==='beat'){const c=[];for(let k=0;k<14;k++){const t=performance.now();let n=0;while(performance.now()-t<1000)n++;c.push((n/1e5).toFixed(1))}say('loop turns in each second (x1e5): '+c.join(' '));say('DONE');return}
  let dep=0;const rec=()=>{dep++;rec()};try{rec()}catch{};say('plain JS recursion depth '+dep);
  say(`worker: ${self.constructor.name} secure=${self.isSecureContext} coi=${self.crossOriginIsolated} promising=${typeof WebAssembly.promising} Suspending=${typeof WebAssembly.Suspending} SuspendError=${typeof WebAssembly.SuspendError}`);
  say(navigator.userAgent);
  for(const n of names){say('start '+n);try{say(n+': '+await run(n))}catch(x){say(n+': '+x.name+': '+x.message)}}
  say('DONE');
})();
```

`wk.swift`:

```swift
import AppKit
import WebKit

// wk <url> | wk tauri <site dir> <csp>: runs a page in a WKWebView without a window.
final class Files: NSObject, WKURLSchemeHandler {
  let dir: String, csp: String
  init(_ d: String, _ c: String) { dir = d; csp = c }
  func webView(_ w: WKWebView, start t: WKURLSchemeTask) {
    let url = t.request.url!
    let path = url.path.isEmpty || url.path == "/" ? "/index.html" : url.path
    guard let data = FileManager.default.contents(atPath: dir + path) else {
      t.didFailWithError(URLError(.fileDoesNotExist)); return
    }
    let type = path.hasSuffix(".html") ? "text/html" : path.hasSuffix(".js") ? "text/javascript" : "application/wasm"
    let head = ["Content-Type": type, "Content-Security-Policy": csp, "Access-Control-Allow-Origin": "tauri://localhost"]
    t.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: head)!)
    t.didReceive(data)
    t.didFinish()
  }
  func webView(_ w: WKWebView, stop t: WKURLSchemeTask) {}
}

final class Out: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
  func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
    print(String(format: "%.1f", Date().timeIntervalSince(t0)), m.body)
    if "\(m.body)" == "DONE" { exit(0) }
  }
  func webView(_ w: WKWebView, didFailProvisionalNavigation n: WKNavigation!, withError e: Error) { print("load failed: \(e)"); exit(1) }
  func webViewWebContentProcessDidTerminate(_ w: WKWebView) { print("the web content process ended"); exit(2) }
}

setvbuf(stdout, nil, _IOLBF, 0)
let t0 = Date()
let a = CommandLine.arguments
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let conf = WKWebViewConfiguration()
conf.websiteDataStore = .nonPersistent()
conf.preferences.inactiveSchedulingPolicy = .none
typealias SetBool = @convention(c) (AnyObject, Selector, Bool) -> Void
func set(_ o: NSObject, _ n: String, _ v: Bool) {
  let sel = NSSelectorFromString(n)
  guard o.responds(to: sel) else { print("no \(n)"); return }
  unsafeBitCast(o.method(for: sel), to: SetBool.self)(o, sel, v)
}

set(conf.preferences, "_setPageVisibilityBasedProcessSuppressionEnabled:", false)
set(conf.preferences, "_setHiddenPageDOMTimerThrottlingEnabled:", false)
let activity = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .latencyCritical], reason: "test")
let out = Out()
conf.userContentController.add(out, name: "out")
var url = URL(string: a[1] == "tauri" ? "tauri://localhost/index.html#" + a[4] : a[1])!
if a[1] == "tauri" { conf.setURLSchemeHandler(Files(a[2], a[3]), forURLScheme: "tauri") }
let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300), configuration: conf)
view.navigationDelegate = out
let kit = Bundle(for: WKWebView.self).infoDictionary?["CFBundleVersion"] ?? "?"
print("WebKit \(kit), \(ProcessInfo.processInfo.operatingSystemVersionString)")
view.load(URLRequest(url: url))
DispatchQueue.main.asyncAfter(deadline: .now() + 170) { print("timeout"); exit(3) }
app.run()
```

## 参考文献

- [P1] 一次資料。tauri-apps、wry 0.57.1、`src/wkwebview/mod.rs` の 259 から 261 行（`WKWebViewConfiguration::new`）。[crates.io](https://crates.io/crates/wry/0.57.1)。Aleph の `cbba7c3e` の `src-tauri/Cargo.lock` の 4625 行がこの版を指す。2026-12-24 に参照。
- [P2] 一次資料。Aleph の `cbba7c3e`、[`src-tauri/tauri.conf.json` の 17 行](https://github.com/tett23/aleph/blob/cbba7c3e/src-tauri/tauri.conf.json#L17)。2026-12-24 に参照。
- [P3] 一次資料。Aleph の `cbba7c3e`、[`app/preview/proof/view.ts` の 60 行](https://github.com/tett23/aleph/blob/cbba7c3e/app/preview/proof/view.ts#L60)。2026-12-24 に参照。
- [P4] 一次資料。[ADR 0296](../adr/0296-chain-wasm-stacks-for-deep-evaluation.md) の「調査した事項」と「受けいれ条件」。
