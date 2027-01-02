# QuietNext 扩展系统（内置 / 外部 .qxext）

QuietNext 的「设置 › 插件与扩展」与 `⌘⇧P` 插件面板把扩展分成两组：

- **内置扩展**：直接编译进主程序，随主程序发布。目前包含 **B 站视频字幕**（输入视频链接/短链与 Cookie，提取字幕后新建文档）。
- **外部扩展**：通过特定格式的 **`.qxext`** 文件加载，不编译进主程序。主程序启动时只扫描已安装扩展的 `manifest.json`，**不会加载或执行任何外部原生库**；只有在列表中打开该扩展的启用开关（或首次点开扩展界面触发按需加载）时，才会用 `libloading` 加载对应的 Rust 原生动态库并运行。关闭开关会立即卸载运行库。扩展默认关闭，启用状态保存在 `Preferences.extensions_on`。

## `.qxext` 文件格式

`.qxext` 是标准 ZIP 压缩包，布局如下：

```text
manifest.json
bin/quietnext_xiangqi_qext.dll      # windows-x64 示例
bin/libquietnext_xiangqi_qext.so    # linux-x64 示例
bin/libquietnext_xiangqi_qext.dylib # macOS 示例
engine/…                            # 可选资源：引擎可执行文件、NNUE 权重、许可证
README.txt                          # 可选
```

`manifest.json` 字段（`src/extensions.rs::ExtensionManifest`）：

| 字段 | 必填 | 说明 |
|---|---|---|
| `format` | 是 | 扩展包格式版本，目前固定 `1` |
| `abi` | 否 | 原生 ABI 版本，默认 `1`，必须与宿主 `EXTENSION_ABI` 一致 |
| `id` | 是 | ASCII 字母/数字/`._-` 组成的唯一 ID，例如 `quietnext.xiangqi` |
| `name` | 是 | 显示名称（可中文） |
| `version` | 是 | 版本号，安装文件名会写成 `<id>-<version>.qxext` |
| `author` | 否 | 作者 |
| `description` | 否 | 扩展说明 |
| `icon` | 否 | `assets/icons/<name>.svg` 的图标名，默认 `view-grid` |
| `ui` | 否 | 宿主内置界面类型：`xiangqi` 表示打开中国象棋界面；留空则仅加载库、无内置界面 |
| `library` | 是 | 平台 → 包内动态库相对路径，平台键：`windows-x64` / `windows-arm64` / `macos-x64` / `macos-arm64` / `linux-x64` / `linux-arm64` |

校验在安装/扫描阶段完成（`parse_manifest`），不执行任何外部代码。

## 外部扩展符合 Rust 运行的规则（Extension ABI v1）

外部扩展必须是用 **Rust `cdylib`** 编译出的动态库，导出稳定的 **C ABI** 符号，内部可以使用 Rust 标准库与 crates.io 依赖。由于 Rust 没有稳定 ABI，跨扩展边界只能使用 `extern "C"` + 明确的指针/内存所有权规则：

```toml
[lib]
crate-type = ["cdylib"]
```

```rust
#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_abi_version() -> u32 { 1 }

/// 返回 NUL 结尾 UTF-8 JSON 清单（可选，便于自检）。
#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_manifest() -> *const std::ffi::c_char { /* 静态 CString */ }

/// 创建扩展实例；返回值由宿主透传给后续 call/destroy。
#[unsafe(no_mangle)]
pub extern "C" fn qx_ext_create() -> *mut std::ffi::c_void { /* Box::into_raw */ }

/// 处理一条 JSON 命令，返回新分配的 NUL 结尾 UTF-8 JSON 字符串。
/// 出错或非法输入时也应返回 JSON，而不是 panic。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_call(ctx: *mut std::ffi::c_void, cmd: *const std::ffi::c_char) -> *mut std::ffi::c_char { /* ... */ }

/// 释放 qx_ext_call 返回的字符串（CString::from_raw）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_free(ptr: *mut std::ffi::c_char) { /* ... */ }

/// 销毁 qx_ext_create 创建的实例（Box::from_raw）。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qx_ext_destroy(ctx: *mut std::ffi::c_void) { /* ... */ }
```

约定：

- 使用 Rust 2024 edition 时需要 `#[unsafe(no_mangle)]` 与 `unsafe {}` 包裹指针操作。
- 所有跨 FFI 的 panic 都必须阻止（建议 `catch_unwind`），不能让 panic 穿越 `extern "C"` 边界。
- 字符串统一 UTF-8 NUL 结尾 JSON；`qx_ext_call` 返回的内存由宿主调用 `qx_ext_free` 释放。
- 宿主保证同一实例的调用在单线程（UI 线程）串行发生；扩展内部可自行使用线程，但必须在 `qx_ext_destroy` 时安全结束或 detach。
- 宿主加载顺序：`qx_ext_abi_version` 检查版本 → 取符号 → `qx_ext_create` → `call` … → `destroy` → 卸载动态库。
- 外部扩展不得依赖未随包提供的第三方 DLL；Rust 静态链接的标准库与系统库可正常使用。
- 动态库在启用扩展前不会 `dlopen/LoadLibrary`，因此不会触发扩展静态初始化、后台线程或任何外部副作用。

## 打包与加载

参考实现：`extensions/xiangqi`（皮卡鱼中国象棋外部扩展）。

```sh
# 1. 编译 Rust cdylib
cargo build --manifest-path extensions/xiangqi/Cargo.toml --release --offline

# 2. 打包成 .qxext（可跨平台把各平台库放进同一个包；--asset 随包携带引擎与权重）
python extensions/package_qxext.py \
  --manifest extensions/xiangqi/manifest.json \
  --library bin/quietnext_xiangqi_qext.dll=extensions/xiangqi/target/release/quietnext_xiangqi_qext.dll \
  --asset engine/Pikafish-Windows-x86-64-universal.exe=extensions/xiangqi/engine/Pikafish-Windows-x86-64-universal.exe \
  --asset engine/Pikafish-Linux-x86-64-universal=extensions/xiangqi/engine/Pikafish-Linux-x86-64-universal \
  --asset engine/Pikafish-MacOS-universal=extensions/xiangqi/engine/Pikafish-MacOS-universal \
  --asset engine/pikafish.nnue=extensions/xiangqi/engine/pikafish.nnue \
  --asset engine/licenses/NNUE-License.txt=extensions/xiangqi/engine/licenses/NNUE-License.txt \
  --asset engine/licenses/AI-Engine-Introduction.txt=extensions/xiangqi/engine/licenses/AI-Engine-Introduction.txt \
  --asset engine/licenses/Authors-and-Contributors.txt=extensions/xiangqi/engine/licenses/Authors-and-Contributors.txt \
  --asset engine/licenses/Update-Log.txt=extensions/xiangqi/engine/licenses/Update-Log.txt \
  --out extensions/xiangqi/dist/QuietNext-Xiangqi-1.1.0.qxext
```

在应用的「设置 › 插件与扩展」或 `⌘⇧P` 面板中：

1. 点击 **加载外部扩展 (.qxext)…** 选择 `.qxext` 文件（宿主只解析并复制到应用数据目录 `quietnext/extensions/`，不运行）。
2. 打开该扩展左侧的开关：此时才加载原生库并执行；关闭开关立即卸载。
3. 对带 `ui: "xiangqi"` 的扩展，点击详情中的 **打开皮卡鱼中国象棋** 进入棋盘界面。

宿主安装的扩展包位于应用数据目录（Windows: `%LOCALAPPDATA%/quietnext/extensions`；macOS/Linux 对应 `data_local_dir()/quietnext/extensions`），运行库与随包资源解压缓存位于 `quietnext/extension-cache/<id>/<hash>/`。加载扩展时宿主会解压包内全部文件，并调用可选的 `configure` 命令把缓存目录 `asset_dir` 与平台标识 `platform` 传给扩展；不识别该命令的旧扩展可忽略。

## 中国象棋扩展（皮卡鱼中国象棋）

- 扩展 ID：`quietnext.xiangqi`，格式/ABI：`format=1, abi=1`，`ui="xiangqi"`。
- 规则与引擎位于外部 Rust 动态库 `quietnext_xiangqi_qext` 中：9×10 棋盘、标准走子规则（含马腿/象眼/炮架/过河兵/九宫/飞将/将军/将死/困毙）、中文棋谱（炮二平五等）、悔棋。
- **内置皮卡鱼引擎**：`.qxext` 包内携带官方 Pikafish 引擎（Windows / Linux / macOS 桌面可执行文件 + `pikafish.nnue` 权重 + 许可证文本）。启用扩展后，扩展在首次分析/出着时才启动 UCI 引擎进程；分析用 `MultiPV` 取前 4 条候选着法与评分，AI 出着取 `bestmove`，不可用时回退到内置 alpha-beta 分析。`Game::state` 中的 `pikafish` 表示引擎资源已就绪，`engine` 为 `pikafish` / `pikafish-ready` / `builtin`。
- **棋局与局面通用格式**：支持中国象棋 FEN（局面）与 PGN/ICCS 坐标记谱（棋局，`h2e2` 等）。命令：`fen`、`set_fen`、`pgn`、`set_pgn`、`analyze`。PGN 导出含 `[FEN "…"]`、着法编号与 ICCS/UCCI 坐标；导入支持标准 PGN 头、注释、FEN 起始局面与坐标着法重放校验。
- **局面编辑**：`edit_begin`、`edit_clear`、`edit_place {pos, piece}`、`edit_remove {pos}`、`edit_side {side}`、`edit_commit`。编辑时可在棋盘上放置/删除红黑棋子、选择先手并提交校验（必须双方各有一个将/帅，且不能把对方留在被将军状态）；棋局 PGN 与局面 FEN 都可保存/导入/修改。
- **棋库与云端同步**：保存的棋局（`.pgn`）与局面（`.fen`）写入当前文档库的 `.quiet/xiangqi/games/` 与 `.quiet/xiangqi/positions/`，因此会随「设置 › 同步」的 WebDAV / S3 双向同步一并上传下载；棋盘界面「棋库」标签可载入/删除记录，右侧「云端同步棋局/局面」直接触发一次双向同步。
- 宿主 UI 提供：棋盘（楚河汉界，「皮卡鱼象棋」字样、木质棋盘、红黑棋子、选中/落点/将军高亮）、左侧「棋谱 / 棋库」、右侧引擎分析与保存/导入/导出/编辑/同步按钮、顶部工具栏（新局、引擎执红、引擎执黑、分析模式、立即出着、悔棋、翻转）、编辑局面时的红黑棋子调色板。点击候选着法可直接落子。
- 通过 JSON 命令与扩展库交互：`{"cmd":"new"}`、`{"cmd":"state"}`、`{"cmd":"click","pos":[row,col]}`、`{"cmd":"undo"}`、`{"cmd":"ai","depth":2}`、`{"cmd":"analyze","depth":2}`、`{"cmd":"configure","asset_dir":"…","platform":"windows-x64"}` 等；返回 `{"ok":true,"state":{...}}`（分析命令附带 `lines` 与 `engine`）。
- 默认安装包内自带一份 `.qxext` 作为可选示例（首次启动复制为外部扩展文件，仍保持关闭，只有用户启用后才会加载运行）；也可以使用「加载外部扩展」选择任意同格式的 `.qxext`。

## 内置扩展：B 站视频字幕

- 提取字幕新建文档时，文档开头先插入一张**网页书签卡片**（视频链接、标题与视频封面缩略图），封面下载到 `.assets/bookmarks/`。
- 「导入浏览器书签」会为识别到的视频网站书签（哔哩哔哩、YouTube、Vimeo 及支持 `og:image` 的视频站点）并发抓取封面缩略图，保存为书签缩略图；失败时保留无图卡片。粘贴视频链接为书签时也会尝试下载同一封面。
- B 站插件设置中新增可选「媒体源」：**不附加**、**视频源**（在书签后插入视频播放器卡片，点击卡片直接在文档内嵌播放器中播放，不弹出窗口；Windows 使用 WebView2 贴合视频块位置并随页面滚动同步、滚出页面后自动收起；其它系统交给默认浏览器）、**音频源**（通过 B 站 playurl 接口提取音频流到 `.assets/media/…m4a` 并作为预览视图音频附件插入文档，点击文档内的播放按钮直接播放，不弹出窗口；Windows 使用系统 MediaPlayer，macOS 使用 AVAudioPlayer）。选项保存在 `Preferences.bilibili_media`。
