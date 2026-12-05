<h1 align="center">QuietNext</h1>

<p align="center">
  <b>ローカル優先、ネイティブで速いノートとナレッジベース</b><br>
  Rust + GPUI でネイティブに描画するワークスペース。リッチテキスト文書、Markdown、データテーブル、ホワイトボード、カレンダー、リマインダーを一か所にまとめ、すべて自分のコンピューターに保存します。
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <a href="README.zh-TW.md">繁體中文</a> · 日本語
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="最新リリース"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI のステータス"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="Windows、macOS、Linux">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="MIT ライセンス"></a>
</p>

---

## 概要

QuietNext は **Rust + GPUI** でネイティブに描画するローカル優先のノートアプリです。リッチテキスト文書、Markdown、データテーブル、ホワイトボード、カレンダー、リマインダーが同じワークスペースにあり、すべて自分のコンピューターに保存されます。

アカウントは不要で、既定ではネットワークに接続せず、Electron も WebView も使いません。サイドバーのフォルダーはディスク上の実在のフォルダーで、各文書は個別に保存・同期できるファイルです。

## 機能

- **執筆**：リッチテキストと Markdown が並存。見出し、リスト、ToDo、引用、コールアウト、段組み、表、コードブロック、LaTeX 数式、画像、添付、カバーに対応。Markdown ショートカットと `/` 挿入メニュー。
- **AI アシスタント**：右側のパネルで対話・推敲・書き換え。現在の文書と選択範囲を引用でき、`SKILL.md` スキルを読み込み、回答をカーソル位置に挿入します。長さ上限に達した回答は自動で続きを書きます。
- **デイリー**：ホームの「デイリー」ボタンで画面いっぱいに 1 日 1 文または 1 日 1 記事を表示。内容は 設定 › デイリー で調整します。
- **データテーブル**：テーブル、ボード、ギャラリー、タイムラインの 4 ビュー。カスタムプロパティとフィールド型、CSV の入出力。
- **ホワイトボード**：Excalidraw ベースのボード。ページ内のブロックとしても、独立した `.excalidraw` ファイルとしても使えます。
- **添付プレビュー**：PDF は Windows 内蔵の PDF エンジンで 1 ページ目を全体描画、Office 文書はシステムのサムネイルを使用。
- **整理と同期**：実在のフォルダーと入れ子。WebDAV / S3 同期（アップロード、ダウンロード、双方向、5 分ごとの自動同期）。競合は両方保持、ローカル優先、クラウド優先、新しい方を選択可能。
- **クラウドを上書き / この PC を上書き**：ライブラリ全体でクラウドを置き換えるか、クラウドでこの PC を置き換えます。どちらも実行前に確認し、バックアップを取ります。
- **重複文書の検出**：設定 › ドキュメント › 重複文書 でタイトルと本文が同じ文書を探し、各グループで最も古い 1 件を残して他はゴミ箱へ移動します。
- **暗号化、ランダム表示、カレンダー、多言語 UI、内蔵テーマとカスタムテーマ。**

## ダウンロード

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| プラットフォーム | パッケージ | 要件 |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 以降 |
| macOS | ソースからビルド | macOS 13 以降 |
| Linux | ソースからビルド | 現代的な x86_64 デスクトップ |

## データとプライバシー

- 既定のライブラリは `ドキュメント/QuietNext` にあり、初回起動時に変更できます。
- メタデータ、バージョン履歴、同期設定はライブラリ内の `.quiet/` に保存されます。
- テレメトリーはなく、文書をアップロードしません。
- WebDAV / S3 の認証情報はこの PC にのみ保存されます。

## 開発

```sh
git clone https://github.com/Luziboo-Code/QuietNext.git
cd QuietNext
cargo build --release --bin QuietNext
```

```sh
scripts/check.sh
cargo test --bin QuietNext
cargo clippy --all-targets -- -D warnings
```

詳しくは [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) と [CONTRIBUTING.md](CONTRIBUTING.md) を参照してください。

## ライセンス

コードは [MIT](LICENSE) ライセンスです。第三者製のコード、フォント、アイコンは [THIRD_PARTY.md](THIRD_PARTY.md) に記載しています。一部のアイコンとブランド資産は MIT の対象外です。再配布する前に必ずお読みください。

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
