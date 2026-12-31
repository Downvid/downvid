<div align="center">

<p>
  <a href="./README.md"><img src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-64748b?style=for-the-badge" alt="简体中文" /></a>
  <a href="./README.en.md"><img src="https://img.shields.io/badge/English-64748b?style=for-the-badge" alt="English" /></a>
  <a href="./README.tr.md"><img src="https://img.shields.io/badge/T%C3%BCrk%C3%A7e-64748b?style=for-the-badge" alt="Türkçe" /></a>
  <a href="./README.ja.md"><img src="https://img.shields.io/badge/%E6%97%A5%E6%9C%AC%E8%AA%9E-f59e0b?style=for-the-badge" alt="日本語" /></a>
</p>

<img src="app/build/appicon.png" alt="DownVid" width="112" />

<h1>DownVid</h1>

<p><b>お気に入りの動画を、もっと速くダウンロード。</b><br />
<sub>オープンソース · クロスプラットフォーム · 透かしなし · 広告なし · すべての処理をローカルで実行</sub></p>

<!-- Live numbers come from shields.io; platforms and licence are static values -->
<p>
  <a href="https://github.com/Downvid/downvid/releases/latest"><img src="https://img.shields.io/github/v/release/Downvid/downvid?style=flat-square&label=release&logo=github&color=0284c7" alt="最新リリース" /></a>
  <a href="https://github.com/Downvid/downvid/releases"><img src="https://img.shields.io/github/downloads/Downvid/downvid/total?style=flat-square&label=downloads&logo=github&color=2563eb" alt="ダウンロード数" /></a>
  <a href="https://github.com/Downvid/downvid/stargazers"><img src="https://img.shields.io/github/stars/Downvid/downvid?style=flat-square&label=Stars&logo=github&color=eab308" alt="スター数" /></a>
  <a href="https://github.com/Downvid/downvid/forks"><img src="https://img.shields.io/github/forks/Downvid/downvid?style=flat-square&label=Forks&logo=github&color=64748b" alt="フォーク数" /></a>
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-7c3aed?style=flat-square&logo=opensourceinitiative&logoColor=white" alt="MIT" /></a>
  <img src="https://img.shields.io/badge/macOS%2011%2B%20%7C%20Windows%2010%2B%20%7C%20Linux%20x64-1f2937?style=flat-square&logo=linux&logoColor=white" alt="対応プラットフォーム" />
  <a href="https://github.com/Downvid/downvid/actions/workflows/codeql.yml"><img src="https://img.shields.io/github/actions/workflow/status/Downvid/downvid/codeql.yml?branch=main&style=flat-square&label=CodeQL&logo=github&color=16a34a" alt="CodeQL" /></a>
  <a href="https://wml.yxxbc.bid/"><img src="https://wml.yxxbc.bid/badge/powered-by.svg" alt="Powered by WML Update" /></a>
</p>

<p>
  <a href="https://downvid.yxxbc.bid"><b>公式サイト</b></a> ·
  <a href="https://github.com/Downvid/downvid/releases"><b>ダウンロード</b></a> ·
  <a href="./docs/installation.md">インストールガイド</a> ·
  <a href="./docs/troubleshooting.md">トラブルシューティング</a> ·
  <a href="https://github.com/Downvid/downvid/issues">Issue</a> ·
  <a href="https://t.me/downvidchat">Telegram グループ</a>
</p>

<p>
  <a href="https://trendshift.io/repositories/180707?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-180707" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/180707/monthly?language=Go" alt="Downvid/downvid | Trendshift" width="250" height="55" /></a>
</p>

<table>
<tr>
<td width="50%" valign="top">
<a href="docs/asses/appview-en.png"><img src="docs/asses/appview-en.png" alt="DownVid のホーム画面：リンクを貼り付けて解析" width="100%" /></a>
</td>
<td width="50%" valign="top">
<a href="docs/asses/parse-en.png"><img src="docs/asses/parse-en.png" alt="解析結果：動画 / 音声 / 字幕の各モードを解像度とフレームレートごとに表示" width="100%" /></a>
</td>
</tr>
</table>

</div>

> [!IMPORTANT]
> DownVid は [yt-dlp](https://github.com/yt-dlp/yt-dlp) の GUI です。技術的保護手段を破ったり回避したりするコードは**一切含まれていません**。
> お住まいの地域の法律、プラットフォームの規約、著作権を守ってご利用ください。利用に関する責任は利用者ご自身にあります。
> 本アプリはサードパーティ製の**プラグイン**を読み込んで対応サイトを増やせます。プラグインは第三者が作成・公開するもので、
> **本プロジェクトの一部ではなく**、本プロジェクトの管理下にもありません。詳しくは[プラグインのドキュメント](docs/dev/plugins.md)をご覧ください。

## DownVid を選ぶ理由

<table>
<tr>
<td width="33%" valign="top">

**⚡ 貼り付けるだけ**

リンクだけでも、共有メッセージ全体でも、ドラッグしたファイルでも構いません。リンクは自動で抽出され、結果は画質順に並び、ワンクリックでダウンロードできます。

</td>
<td width="33%" valign="top">

**🎯 オリジナル画質**

再エンコードも二次圧縮もしません。YouTube の 8K / 60fps も Bilibili の 4K も、プラットフォームが配信するファイルをそのまま保存します。

</td>
<td width="33%" valign="top">

**🚀 マルチ接続**

aria2 による分割ダウンロードに対応し、デフォルトは 8 接続です。一時停止や再開をしても、最初からやり直す必要はありません。

</td>
</tr>
<tr>
<td width="33%" valign="top">

**🔒 ローカルで完結**

解析、ダウンロード、結合、字幕の処理はすべてお使いのマシン上で行われます。アカウントもクラウドもテレメトリもありません。

</td>
<td width="33%" valign="top">

**🧩 拡張可能**

対応していないサイトには、プラグインをインストールして対応できます。プラグインは「これは何か」に答えるだけで、データの転送は本アプリが行います。

</td>
<td width="33%" valign="top">

**🖥️ どの OS でも同じ**

macOS（Universal）、Windows x64、Linux x64 で UI も動作も共通です。アップデートもアプリ内で行えます。

</td>
</tr>
</table>

## 機能

| | 機能 | 詳細 |
|:--|:--|:--|
| 📥 | **ワンクリックダウンロード** | リンクまたは共有メッセージを貼り付けるだけ。結果は解像度、フレームレート、コーデックごとに表示 |
| 🎚️ | **画質 / 音声トラック / 字幕** | 動画、音声のみ、字幕の 3 モード。YouTube の複数音声と多言語字幕に対応 |
| ⏸️ | **レジューム** | 一時停止するとプロセスツリー全体を終了し、再開時は書き込み済みの位置から続行 |
| 🚀 | **並列ダウンロードによる高速化** | aria2 による分割と接続数の調整に対応。HLS / DASH はネイティブダウンローダーを使用 |
| 🗂️ | **キューと履歴** | 複数タスクのキュー、ドラッグでの並べ替え、失敗時の再試行に対応。履歴からファイルのフォルダーを開くことも可能 |
| 🧩 | **プラグイン** | サードパーティ製プラグインで対応サイトを拡張。権限はマニフェストごとに宣言 |
| 🌗 | **テーマと言語** | システム設定に合わせるか、手動で選択。简体中文、English、Türkçe に対応 |
| 🔄 | **アプリ内アップデート** | 確認、ダウンロード、インストールをアプリ内で実行。サイレントアップデートにも対応 |

## 対応サイト

以下のサイトはそのまま利用できます。その他の多くのサイトも、yt-dlp の汎用エクストラクターで利用できます：

`YouTube` `Bilibili` `Douyin` `Kuaishou` `Xiaohongshu` `Weibo` `Twitter / X` `Instagram` `TikTok` `Vimeo` `Twitch` `SoundCloud` `Youku` `Tencent Video` `iQIYI`

> サイトの仕様変更により、一時的に解析できなくなることがあります。通常は **Settings → Dependencies** で yt-dlp を更新すると解決します。
> 対応していないサイトでは、[プラグイン](docs/dev/plugins.md)をお試しください。

## インストール

| OS | アーキテクチャ | インストーラー | ポータブル版 |
|:--|:--|:--|:--|
| 🍎 **macOS 11+** | Universal<br /><sub>Apple silicon + Intel</sub> | [`.dmg`](https://github.com/Downvid/downvid/releases/latest) | [`.zip`](https://github.com/Downvid/downvid/releases/latest) |
| 🪟 **Windows 10/11** | x64 | [`-installer.exe`](https://github.com/Downvid/downvid/releases/latest) | [`.zip`](https://github.com/Downvid/downvid/releases/latest) |
| 🐧 **Linux** | x64 | [`.deb`](https://github.com/Downvid/downvid/releases/latest)<br /><sub>Debian / Ubuntu</sub> | [`.tar.gz`](https://github.com/Downvid/downvid/releases/latest) |

- **macOS**：本アプリは有料の Apple 証明書で署名されていません。初回起動時に macOS にブロックされた場合は、**システム設定 → プライバシーとセキュリティ → このまま開く**で許可してください。
- **Windows**：インストーラー版はショートカットを作成し、アプリ内のサイレントアップデートに対応しています。ポータブル版の zip は展開するだけで実行できます。
- **Linux**：tarball を展開し、`chmod +x downvid && ./downvid` を実行してください。

yt-dlp と FFmpeg は**同梱されていません**。システムにインストール済みのものがあればそれを利用し、不足しているツールは **Settings → Dependencies** からダウンロードできます。
詳しくは[インストールガイド](docs/installation.md)をご覧ください。

## ソースからビルド

<details>
<summary><b>必要な環境とコマンド</b></summary>

| 依存関係 | バージョン |
|:--|:--|
| Node.js | ≥ 22 |
| pnpm | ≥ 8 |
| Go | ≥ 1.27.3 |
| Rust | ≥ 1.85 |
| Tauri CLI | devDependency `@tauri-apps/cli` が提供 |

```bash
git clone https://github.com/Downvid/downvid.git
cd downvid
pnpm install
pnpm --dir app/frontend install

# Tauri エンドツーエンドビルド（3 つの Go サイドカー → バンドル）
bash crates/downvid-shell/build.sh
```

プラットフォームごとの注意点とトラブルシューティングは、[ビルドガイド](docs/build-from-source.md)をご覧ください。

</details>

## よくある質問

<details>
<summary><b>ダウンロードが遅い、または 99% で止まりますか？</b></summary>

**Settings → Dependencies** で aria2 が検出されているか確認してください。aria2 がないと高速化は無効になり、単一接続でのダウンロードになります。
また、YouTube は 8 接続を超えると速度を制限するため、本アプリでは上限を 8 にしています。

</details>

<details>
<summary><b>「署名が必要」というエラーや CAPTCHA で解析に失敗しますか？</b></summary>

Douyin などのサイトでは、サイト独自のスクリプトが生成する署名が必要です。本アプリは、お使いのマシンの Chrome / Edge の一時セッションを使って解析します。
Chromium 系ブラウザーがインストールされていない場合は、いずれかをインストールするか、**Settings → Cookies** で Cookie を設定してください。

</details>

<details>
<summary><b>macOS で「開発元を検証できません」と表示されるのはなぜですか？</b></summary>

本アプリは有料の Apple 証明書で署名されていないためです。
**システム設定 → プライバシーとセキュリティ**で一度許可してください。

</details>

<details>
<summary><b>会員限定コンテンツや有料コンテンツもダウンロードできますか？</b></summary>

すでにアクセス権をお持ちのコンテンツのみダウンロードできます。本アプリはペイウォールや DRM を回避しません。

</details>

その他の質問は[トラブルシューティング](docs/troubleshooting.md)をご覧ください。

## コントリビューション

Issue と PR を歓迎します。まず [AGENTS.md](AGENTS.md) をお読みください。
CI でチェックされるアーキテクチャの境界、テスト要件、コードスタイルが記載されています。

```bash
pnpm --dir app/frontend check   # type check
pnpm --dir app/frontend test    # UI unit tests
(cd app && go test ./...)       # Go unit tests
pnpm test                       # cross-language contract tests
```

### コントリビューター

DownVid をより良くしてくださったすべての方に感謝します：

<a href="https://github.com/Downvid/downvid/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Downvid/downvid" alt="コントリビューター" />
</a>

トルコ語版 README は [@Burakceliks](https://github.com/Burakceliks) さんによるものです。

## スポンサーとビジネスのお問い合わせ

**本アプリは完全なオープンソースで、広告は一切なく、今後も入れることはありません。** お役に立ちましたら、継続的なメンテナンスをご支援ください：

<table>
<tr>
<td align="center" width="240" valign="top">
  <img src="app/frontend/src/assets/donate.jpg" alt="WeChat の QR コード" width="168" /><br /><br />
  <b>WeChat で支援</b>
</td>
<td align="center" width="240" valign="top">
  <a href="https://afdian.com/a/xynrin"><img src="https://pic1.afdiancdn.com/static/img/welcome/button-sponsorme.png" alt="Afdian" width="168" /></a><br /><br />
  <b><a href="https://afdian.com/a/xynrin">Afdian</a></b>
</td>
</tr>
</table>

- 💖 **その他の支援方法**：[xynrin@icloud.com](mailto:xynrin@icloud.com?subject=%5BDownVid%5D%20Sponsorship)
- 💼 **ビジネスのお問い合わせ**：[xynrin@icloud.com](mailto:xynrin@icloud.com?subject=%5BDownVid%5D%20Business)

## DownVid について

DownVid は、[DownVid](https://github.com/Downvid) organization がメンテナンスしている、オープンソースでクロスプラットフォームな yt-dlp のデスクトップ GUI です。
**広告は含まれておらず、今後も入れることはありません**。バナーも、同梱プラグインも、テレメトリもありません。
スポンサーからの支援はメンテナンスに充てられます。ビジネスのお問い合わせは、公式サイトや README へのプロジェクト単位の掲載に関するもので、アプリ内に掲載することは決してありません。

<table>
<tr>
<td width="50%" valign="top">

**技術スタック**

- **Rust** — コアロジックと Tauri デスクトップシェル（`downvid-core` + `downvid-shell`）
- **Tauri v2** — デスクトップシェル（システム WebView を利用）
- **Go 1.27** — 3 つの Go 子プロセス（依存サイドカー、組み込みパーサー、プラグインホスト）と CLI / ヘッドレスサーバー。相互に import しない 14 個の内部パッケージ
- **Svelte 5 + TypeScript** — runes を使った UI
- **Tailwind v4** — CSS ファーストとセマンティックカラートークン
- **yt-dlp + FFmpeg** — 解析、ダウンロード、多重化
- **aria2c**（任意） — 分割ダウンロードによる高速化

</td>
<td width="50%" valign="top">

**レイヤー構成**

```text
app/frontend         Svelte UI and browser preview
crates/downvid-core  Rust core: parsing, download, direct URLs, history, settings, updates
crates/downvid-shell Tauri shell: command layer and the three Go child-process bridges
app/internal/*       Go business logic (14 packages, unit-tested)
  parse / pluginhost built-in parser and plugin host (downvid-parse / downvid-plugins)
  download / fetch   yt-dlp args, progress lines, process tree and direct segmented download
  deps / sidecar     dependency detection and install
backend/             dependency sidecar downvid-deps (separate binary)
```

</td>
</tr>
</table>

<details>
<summary><b>リポジトリ構成</b></summary>

```text
.
├── app/                  Go side: frontend, 14 internal packages and cmd entry points
│   ├── frontend/         UI (standalone pnpm package, Svelte 5)
│   ├── internal/         Go business logic, 14 independent packages
│   └── cmd/              CLI, headless server and three sidecar entry points
├── crates/               Rust core (downvid-core) + Tauri shell (downvid-shell)
├── backend/              dependency sidecar (yt-dlp, ffmpeg, aria2)
├── shared/               constants shared by app, site and docs
├── docs/                 architecture, build, plugin and troubleshooting docs
├── scripts/              release, lint and generation scripts
├── tests/                cross-language contract and release tests
└── website/              marketing site (buildless static site)
```

</details>


## Star History

<a href="https://star-history.com/#Downvid/downvid&Date">
  <img src="https://api.star-history.com/svg?repos=Downvid/downvid&type=Date" alt="Star History" width="100%" />
</a>

## ライセンス

**MIT** ライセンスで公開され、[DownVid](https://github.com/Downvid) organization がメンテナンスしています。
解析とダウンロードには [yt-dlp](https://github.com/yt-dlp/yt-dlp) と [FFmpeg](https://ffmpeg.org/) を、高速化には [aria2](https://aria2.github.io/) を利用しています。
著作権とライセンスに関する表記の全文は [LICENSE](./LICENSE) をご覧ください。

<div align="center">
<br />
<a href="https://github.com/Downvid/downvid">DownVid</a> · Made with care by <a href="https://github.com/yxxbc">yxxbc</a>
</div>
