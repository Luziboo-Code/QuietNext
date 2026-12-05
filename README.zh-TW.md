<h1 align="center">QuietNext</h1>

<p align="center">
  <b>本地優先、原生快速的多維筆記與知識庫</b><br>
  以 Rust + GPUI 原生繪製的工作區，把富文字文件、Markdown、資料表、白板、行事曆與提醒放在同一處，全部保存在你自己的電腦上。
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · 繁體中文
</p>

<p align="center">
  <a href="https://github.com/Luziboo-Code/QuietNext/releases/latest"><img src="https://img.shields.io/github/v/release/Luziboo-Code/QuietNext?label=release&color=2f6feb" alt="最新版本"></a>
  <a href="https://github.com/Luziboo-Code/QuietNext/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Luziboo-Code/QuietNext/ci.yml?branch=main&label=CI" alt="CI 狀態"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey" alt="支援 Windows、macOS 與 Linux">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/Luziboo-Code/QuietNext?color=green" alt="MIT 授權"></a>
</p>

---

## 簡介

QuietNext 是一款以 **Rust + GPUI** 原生繪製的本地筆記應用。富文字文件、Markdown、多維資料表、白板、行事曆與提醒共用同一個工作區，所有內容都存在你自己的電腦上。

不需要帳號，預設不連網，也不依賴 Electron 或 WebView。側欄中的每個資料夾都是磁碟上真實的資料夾，每篇文件都是可以獨立備份與同步的檔案。

## 功能

- **寫作**：富文字與 Markdown 並存，支援標題、清單、待辦、引用、醒目區塊、分欄、表格、程式碼區塊、LaTeX 公式、圖片、附件與封面；Markdown 快速輸入與 `/` 插入選單。
- **AI 助手**：右側面板對話、潤色與改寫，可引用目前文件與選取文字、載入 `SKILL.md` 技能，並把回答插入游標處。回覆達到長度上限會自動續寫。
- **每日**：首頁工具列的「每日」按鈕全螢幕顯示每日一句或每日一篇，內容在 設定 › 每日 調整。
- **資料表**：表格、看板、畫廊、時間軸四種檢視，自訂屬性與欄位類型，可匯入匯出 CSV。
- **白板**：內建基於 Excalidraw 的白板，可作為頁面中的區塊，或存成獨立的 `.excalidraw` 檔案。
- **附件預覽**：PDF 以 Windows 內建 PDF 引擎整頁算繪，Office 文件使用系統縮圖。
- **整理與同步**：真實資料夾與巢狀目錄；WebDAV / S3 同步，支援上傳、下載、雙向同步與每五分鐘自動同步；衝突可保留雙方、以本機為準、以雲端為準或較新者優先。
- **覆蓋雲端 / 覆蓋本機**：分別用本機整個文件庫取代雲端，或用雲端內容覆蓋本機，執行前都會先確認並備份。
- **重複文件檢查**：設定 › 文件庫 › 重複文件 找出標題與正文完全相同的文件，每組保留最早建立的一篇，其餘移到回收站。
- **加密、隨機開啟、行事曆、多語介面、內建與自訂主題。**

## 下載

**https://github.com/Luziboo-Code/QuietNext/releases/latest**

| 平台 | 安裝包 | 系統需求 |
|---|---|---|
| Windows x64 | `QuietNext-<version>-windows-x64-setup.exe` | Windows 10 1809 或更新 |
| macOS | 由原始碼建置 | macOS 13 或更新 |
| Linux | 由原始碼建置 | 現代 x86_64 桌面環境 |

## 資料與隱私

- 預設文件庫位於 `文件/QuietNext`，可在首次啟動時變更。
- 中繼資料、版本歷史與同步設定保存在文件庫內的 `.quiet/`。
- 沒有遙測，不會上傳文件內容。
- WebDAV / S3 憑證只保存在本機。

## 開發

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

更多說明見 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) 與 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 授權

程式碼以 [MIT](LICENSE) 授權發布。第三方程式碼、字型與圖示見 [THIRD_PARTY.md](THIRD_PARTY.md)。部分圖示與品牌資源不在 MIT 範圍內，轉散布前請先閱讀該文件。

---

<p align="center">
  <sub>QuietNext · local-first notes, structured data and visual thinking.</sub>
</p>
