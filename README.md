# emmet-ls-rs

[emmet.io](https://emmet.io/) 的な略語展開を提供する Language Server です。
[async-lsp](https://github.com/oxalica/async-lsp) をベースに Rust で実装しており、
[olrtg/emmet-language-server](https://github.com/olrtg/emmet-language-server) の設計・設定項目・カスタムリクエストを参考にしています。

略語エンジン (HTML / JSX 展開、CSS 略語、lorem、エイリアス等) は外部依存なしの自前実装で、
[emmetio/emmet](https://github.com/emmetio/emmet) の公式スニペットデータ (`src/emmet/data/*.json`、MIT ライセンス) を同梱しています。
このデータは `build.rs` で**ビルド時に Rust の静的テーブルへ変換**して埋め込むため、実行時の JSON パースや組み込みデータ用のヒープ確保はありません。

## 機能

- **補完 (`textDocument/completion`)**
  - マークアップ: `ul>li.item$*3`、`div#id.class[attr=value]`、`a{text}`、`>` `+` `^` `()` `*`、`$` ナンバリング (`$$`、`@-`、`@3`)、暗黙タグ (`ul>.item` → `li`)、lorem (`lorem10`)、`!` / `!!!` / `doc` スニペット、エイリアス (`input:t`、`a:link`、`link:css`、`ul+` など、emmet 公式データ 156 エントリ)
  - 構文プロファイル: HTML (`<br>`)、XHTML (`<br />`)、JSX (`<div />`)
  - CSS: `m10` → `margin: 10px;`、`m10-20`、`w100p`、`d:ib`、`c#3`、`m10!`、`fz1.5`、`bd` → `border: ${1:1px} ${2:solid} ${3:#000};`、`@m` (生スニペット) など — emmet 公式 CSS スニペット 268 エントリ + 曖昧マッチ
  - `<style>` タグ内では HTML ファイルでも CSS として展開
  - **BEM 変換** (`bem.enabled`): `div.b_m` → `<div class="b b_m">`、`div.b>div._m` → `<div class="b"><div class="b b_m">`、`-e` → `b__e`、`--e` で祖先のブロックを参照
  - **`<label>` プリプロセッサ**: `label>inp` で label の空 `for` と input の空 `id` を自動的に省略
  - LSP スニペット形式 (`${1:placeholder}` フィールド、`$0` カーソル配置、`textEdit` で略語範囲を置換)
  - `showAbbreviationSuggestions` による別候補の提示 (スニペットレジストリのキーから)
- **インクリメンタルなドキュメント同期** (`textDocument/didOpen` / `didChange` / `didClose`、UTF-16 位置対応、遅延構築の行インデックスで大きなファイルでも O(log n) の位置変換)
- **カスタムリクエスト `emmet/expandAbbreviation`** — wrap with abbreviation 対応 (`$#` マーカー、暗黙リピータ `*` と行分配)、olrtg サーバーと同名
- **`initializationOptions` による設定** (下記)

## ビルドとインストール

```sh
cargo build --release
# target/release/emmet-ls-rs
```

`emmet-ls-rs --stdio` で LSP (stdio) を開始します (引数は無視されます)。

## エディタ設定

### Neovim (0.11+)

```lua
vim.lsp.config("emmet_ls_rs", {
  cmd = { "/path/to/emmet-ls-rs", "--stdio" },
  filetypes = {
    "astro", "css", "eruby", "html", "htmlangular", "htmldjango",
    "javascriptreact", "less", "sass", "scss", "svelte",
    "typescriptreact", "vue",
  },
  root_markers = { ".git" },
  init_options = {
    showSuggestionsAsSnippets = true,
    showAbbreviationSuggestions = true,
    preferences = { ["bem.enabled"] = true },
  },
})
vim.lsp.enable("emmet_ls_rs")
```

### Zed

`zed/` に Zed 拡張 (`emmet-ls-rs-lsp`) を同梱しています。
拡張は GitHub Release (`taisan11/emmet-ls-rs`) の最新バイナリを自動ダウンロードして起動します
(macOS / Linux の x86_64・aarch64、Windows x86_64)。

Dev Extension として GitHub Release から配布しています:

1. [Releases](https://github.com/taisan11/emmet-ls-rs/releases) から `emmet-ls-rs-zed-<version>.tar.gz`（または `.zip`）をダウンロードして展開
2. Zed のコマンドパレットから `zed: install dev extension` を実行し、展開したディレクトリ（`extension.toml` がある場所）を選択
3. リポジトリを clone している場合は `zed/` ディレクトリを直接選択してもOK

Dev Extension はローカルで WASM にビルドされるため Rust が必要です（rustup 環境なら Zed が `wasm32-wasip2` を自動導入します）。
`emmet-ls-rs` が `PATH` にある場合、または `lsp.emmet-ls-rs.binary.path` を指定した場合はそちらを優先します。

設定は `settings.json` の `lsp.emmet-ls-rs` で行えます:

```json
{
  "lsp": {
    "emmet-ls-rs": {
      "initialization_options": {
        "showSuggestionsAsSnippets": true,
        "showAbbreviationSuggestions": true,
        "preferences": { "bem.enabled": true }
      }
    }
  }
}
```

ローカルビルドのバイナリを使う場合:

```json
{
  "lsp": {
    "emmet-ls-rs": {
      "binary": { "path": "/path/to/emmet-ls-rs", "arguments": ["--stdio"] }
    }
  }
}
```

### Helix

```toml
[language-server.emmet-ls-rs]
command = "/path/to/emmet-ls-rs"
args = ["--stdio"]

[language-server.emmet-ls-rs.config]
showSuggestionsAsSnippets = true
```

## 設定 (`initializationOptions`)

`@olrtg/emmet-language-server` と同じ項目名です。すべて省略可能です。

| オプション | 型 | デフォルト | 説明 |
| --- | --- | --- | --- |
| `includeLanguages` | `Record<string, string>` | `{}` | エディタの言語 ID を別の構文にマップ (例: `{ "elixir": "html" }`) |
| `excludeLanguages` | `string[]` | `[]` | 指定した言語 ID で補完を無効化 |
| `showExpandedAbbreviation` | `"always" \| "never"` | `"always"` | 略語展開の補完を出すか |
| `showAbbreviationSuggestions` | `boolean` | `false` | 一致する既知の略語候補も併記表示 |
| `showSuggestionsAsSnippets` | `boolean` | `false` | 補完アイテムの kind を Snippet にする |
| `syntaxProfiles` | `object` | `{}` | 構文ごとの出力プロファイル。例: `{ "html": { "selfClosingStyle": "xhtml" } }` (`"html"` / `"xhtml"` / `"jsx"`) |
| `variables` | `Record<string, string>` | `{}` | スニペット内の `${name}` 変数の上書き (例: `{ "lang": "ja" }`) |
| `extensionsPath` | `string[]` | `[]` | Emmet 拡張ディレクトリ。`snippets.json` / `syntaxProfiles.json` を読み込む (相対パスはサーバーの作業ディレクトリ基準) |
| `preferences` | `object` | `{}` | 下記の Emmet プリファレンス |

### `preferences` (emmet.io 互換キー)

| キー | デフォルト | 説明 |
| --- | --- | --- |
| `outputSelfClosingTags` | `false` | `true` で `<br />` 形式に |
| `bem.enabled` | `false` | BEM 短縮記法 (`_m` / `-e`) を展開 |
| `bem.element` | `"__"` | BEM 要素の区切り文字 |
| `bem.modifier` | `"_"` | BEM 修飾子の区切り文字 |
| `stylesheet.unitless` | `["z-index","line-height","opacity","font-weight","zoom","flex","flex-grow","flex-shrink"]` | 数値に単位を付けないプロパティ |
| `stylesheet.intUnit` | `"px"` | 整数値のデフォルト単位 |
| `stylesheet.floatUnit` | `"em"` | 小数値のデフォルト単位 |
| `stylesheet.unitAliases` | `{ "e": "em", "p": "%", "x": "ex", "r": "rem" }` | 単位の短縮エイリアス |
| `stylesheet.keywords` | `["auto","inherit","unset","none"]` | プロパティを問わず使える値キーワード |

### Emmet 拡張 (`extensionsPath` / snippets.json)

VS Code の Emmet 拡張と同じ形式の `snippets.json` が使えます (ユーザー定義は同梱データを上書きします):

```jsonc
{
  "variables": { "lang": "ja", "myvar": "wrapped" },
  "html": {
    // abbreviation として再展開される (フィールド・変数が使える)
    "abbreviations": { "hero": "section.hero>h1{${myvar}}" },
    // 生テキストとしてそのまま出力される
    "snippets": { "mydiv": "<div class=\"x\">${0}</div>" }
  },
  "css": {
    "snippets": { "mycolor": "color: red;" }
  }
}
```

`syntaxProfiles.json` も同じディレクトリから読み込まれます (設定の `syntaxProfiles` が優先):

```json
{ "html": { "selfClosingStyle": "xhtml" } }
```

## カスタムリクエスト: `emmet/expandAbbreviation`

略語をプログラムから展開します (nvim-emmet の wrap with abbreviation 等のプラグイン連携用)。

```jsonc
// request
{
  "abbreviation": "ul>li*2",
  "language": "html",
  "options": {
    "syntax": "html",  // 省略可: 構文の上書き
    "indent": "\t",    // 省略可: ベースインデント
    "text": "one\ntwo", // 省略可: wrap with abbreviation。複数行は繰り返し要素 (li*2 / li*) に分配される
    "snippet": true     // 省略可: ${1:…} / $0 プレースホルダを残す (デフォルト false = プレーンテキスト)
  }
}
// result (options.text あり)
"<ul>\n\t<li>one</li>\n\t<li>two</li>\n</ul>"
```

nvim-emmet は `options = { text = 選択テキスト }` を送ってくるため、そのまま選択範囲の wrap が動作します。
略語中の `$#` で挿入位置を明示でき、`li*` (暗黙リピータ) は行数分の要素に展開されます。

## 略語の例

| 入力 | 出力 (HTML) |
| --- | --- |
| `div#main.container` | `<div id="main" class="container"></div>` |
| `ul>li.item$*3` | `<ul>` / `<li class="item1">` … (インデント付き複数行) |
| `ul>.item` | `<ul>\n\t<li class="item"></li>\n</ul>` |
| `a:link{Click}` | `<a href="http://">Click</a>` |
| `input:t` | `<input type="text" name="" id="">` |
| `label>inp` | `<label><input type="${1:text}" name="${1}"></label>` |
| `div.b>div._m` (BEM) | `<div class="b"><div class="b b_m"></div></div>` |
| `table+` | `<table>` / `<tr>` / `<td>` |
| `p*2>lorem4` | 4 語の lorem を 2 段落 |
| `!` | HTML5 ボイラープレート (変数 `${lang}` / `${charset}` を展開) |
| `m10` (CSS) | `margin: 10px;` |
| `d:ib` (CSS) | `display: inline-block;` |
| `bd` (CSS) | `border: ${1:1px} ${2:solid} ${3:#000};` |
| `@m` (CSS) | `@media ${1:screen} {\n\t${0}\n}` |

## ベンチマーク

計測環境: Apple M4 / 16 GiB RAM / macOS / rustc 1.100.1 (release ビルド、thin LTO + strip、バイナリ 1.5 MiB)。
再現: `cargo bench` (エンジン単体) と `python3 scripts/bench.py ./target/release/emmet-ls-rs` (LSP stdio 経由)。

### エンジン単体 (criterion, 中央値)

| ケース | 時間 |
| --- | --- |
| `registry::builtin()` (静的テーブル、JSON パースなし) | 226 ns |
| markup `div` | 229 ns |
| markup `ul>li.item$*3` | 1.01 µs |
| markup `a:link` | 1.58 µs |
| markup `input:t` (エイリアス連鎖) | 2.94 µs |
| markup `!` (ボイラープレート) | 7.45 µs |
| markup `p*2>lorem` | 1.47 µs |
| markup `table+` | 796 ns |
| markup 10 要素のネスト (`ul>li.item$*10>a+p`) | 11.7 µs |
| wrap `ul>li*` + 3 行 | 1.03 µs |
| css `m10` | 190 ns |
| css `bd` (スニペットフィールド) | 433 ns |
| css `d:ib` (語頭一致) | 2.57 µs |
| css `@m` (生スニペット) | 131 ns |
| css `margin-top10` (フルプロパティ名) | 284 ns |
| css `colo` (曖昧マッチ) | 9.86 µs |
| 略語抽出 (markup / css) | 215 ns / 117 ns |

### LSP 経由 (stdio 往復、2000 リクエスト)

| ケース | mean | p50 | p95 | p99 | スループット |
| --- | --- | --- | --- | --- | --- |
| 補完 HTML (2000 行ドキュメント) | 22.6 µs | 21.8 µs | 24.1 µs | 29.3 µs | 44k req/s |
| 補完 HTML (20,000 行 / 946 KiB) | 23.9 µs | 21.3 µs | 22.9 µs | 32.9 µs | 42k req/s |
| 補完 CSS (`m10`) | 17.6 µs | 16.7 µs | 19.2 µs | 21.9 µs | 57k req/s |
| `expandAbbreviation` (`!`) | 24.1 µs | 23.1 µs | 25.9 µs | 29.2 µs | 41k req/s |
| `expandAbbreviation` (wrap 3 行) | 20.7 µs | 19.7 µs | 22.5 µs | 25.7 µs | 48k req/s |
| インクリメンタル `didChange` (バッチ) | — | — | — | — | 25k edits/s |
| `didChange` + 補完 (20,000 行、インデックス再構築込み) | 356 µs | 358 µs | 377 µs | 436 µs | 2.8k ops/s |

### メモリ使用量 (サーバープロセスの RSS)

| 段階 | RSS |
| --- | --- |
| 起動直後 (`initialize` 前) | 2.0 MiB |
| `initialize` 後 (スニペットレジストリ読込込み) | 2.3 MiB |
| 109 KiB のドキュメントを `didOpen` | 3.0 MiB |
| 補完 2000 回 + 編集 5000 回後 | 4.3 MiB |
| 946 KiB (20,000 行) のドキュメントを `didOpen` | 9.2 MiB |
| ピーク (サンプリング) | 9.3 MiB |

### メモリ削減の工夫

- 組み込みスニペットデータは **`build.rs` でビルド時に Rust の静的テーブルへ変換** (ソート済み `(key, value)` の `&'static str` 配列を二分探索)。実行時 JSON パース・ヒープ確保ゼロで、ユーザー拡張 (`snippets.json`) だけがヒープに載る
- スニペットレジストリは **`initialize` 時に一度だけ** 構築
- `textDocument/didOpen` / `didChange` は **生 JSON ツリーからドキュメントテキストをムーブ** (大きなドキュメントの余分なコピーを 1 枚削減)
- 行インデックスは `u32` (946 KiB ドキュメントで 160 KiB → 80 KiB)、`<style>` タグの有無もインデックス構築時にキャッシュ
- `tracing` / `tracing-subscriber` / omni-trait を依存から外し、release プロファイルに thin LTO + strip (バイナリ **3.4 → 1.5 MiB**)
- なお大きなドキュメントの `didOpen` 時の一時的上昇 (ドキュメントサイズの約 3 倍分) は async-lsp 本体のメッセージ解析 (受信バッファ + untagged enum の中間表現 + JSON ツリー) に由来し、サーバー側の永続使用量は テキスト + 行インデックス (ドキュメントサイズの約 1.1 倍) のみ

`cargo run --release --example mem_probe` でレジストリ構築・JSON パス・展開の各段階の RSS を確認できます。

主なパフォーマンス最適化: 位置変換を行開始インデックスの二分探索に変更 (20k 行ドキュメントでの補完が約 2.0 ms → 24 µs)、
`<style>` 有無をドキュメント単位でキャッシュ、CSS のプロパティ/エイリアスを派生インデックス化 (`colo` 102 µs → 9.9 µs、`margin-top10` 10 µs → 0.28 µs)。

## リリース

`v*` タグを push すると GitHub Actions (`.github/workflows/release.yml`) が各プラットフォーム向けバイナリをビルドし、GitHub Release に添付します。Zed 拡張はこの最新リリースを自動取得するため、リリースごとに拡張を再ビルドする必要はありません。

## 既知の制限

- マークアップの対応構文は HTML 系 + JSX プロファイルのみです (Pug / Slim / Haml の出力は未実装)。
- wrap の `markup.href` オプション (URL を `<a>` にラップした時の href 自動設定) と、CSS-in-JS 向けの `stylesheet.json` 出力は未対応です。
- XSL アドオンには未対応です。

## 開発

```sh
cargo test                              # ユニットテスト (エンジン / 抽出 / 位置計算 / スニペット / BEM / label)
cargo clippy
(cd zed && cargo clippy --locked --target wasm32-wasip2 -- -D warnings)  # Zed 拡張 (rustup target add wasm32-wasip2)
(cd zed && cargo build --release --locked --target wasm32-wasip2)        # Zed 拡張のビルド
cargo bench                             # criterion ベンチマーク (benches/emmet_bench.rs)
cargo run --release --example mem_probe # メモリ内訳の確認 (レジストリ / JSON パス / 展開)
python3 scripts/lsp_smoke.py ./target/release/emmet-ls-rs   # stdio 経由の E2E スモークテスト
python3 scripts/bench.py ./target/release/emmet-ls-rs       # LSP レイテンシ + RSS 計測
EMMET_LS_LOG=debug ./target/debug/emmet-ls-rs --stdio       # stderr にログ出力
```

## 構成

```
build.rs          スニペット JSON → Rust 静的テーブルのコード生成
src/
  main.rs         async-lsp のメインループ (stdio バイナリ)
  lib.rs          ライブラリエントリ (ベンチ・テストから利用)
  server.rs       LSP ハンドラ (Router builder API)
  config.rs       initializationOptions / preferences のパース
  documents.rs    ドキュメントストア + UTF-16 位置変換 + 行インデックス (u32)
  abbreviation.rs カーソル位置からの略語抽出 (emmetio 方式の後方スキャン)
  emmet/
    mod.rs        API / Syntax / Profile / ExpandOptions / CssOptions / wrap の行分配
    parser.rs     略語パーサ (木構造、${…} フィールド、boolean 属性、暗黙リピータ)
    expand.rs     マークアップ展開・フォーマット (スニペット解決・変数・フィールド・BEM・label)
    snippets.rs   スニペットレジストリ (build.rs 生成の静的テーブル + ユーザー拡張のマージ)
    aliases.rs    タグ辞書 (void / inline / 暗黙タグ / lorem / ul+ 系)
    css.rs        CSS 略語展開 (プロパティ + 値代替 + 生スニペット)
    tests.rs      ユニットテスト
    data/         emmet 公式スニペットデータ (html.json / css.json / variables.json)
benches/
  emmet_bench.rs  criterion ベンチマーク
examples/
  mem_probe.rs    メモリ内訳プローブ
scripts/
  lsp_smoke.py    LSP E2E スモークテスト
  bench.py        LSP レイテンシ + メモリ使用量の計測
zed/
  extension.toml  Zed 拡張マニフェスト (言語サーバー登録)
  src/lib.rs      GitHub Release からバイナリを取得して起動
  Cargo.toml      Zed 拡張本体 (wasm32-wasip2)
```
