# GalTranslator Native · 游戏双语翻译器（原生版）

纯原生 Rust + Win32/WinRT 的 Windows 桌面程序，用来替换原版 Electron / Express / WASM-SQLite 的 `gal-translator`。单文件 `.exe`，无 Chromium、无 Node.js、无 PowerShell 宿主。

目标平台：`x86_64-pc-windows-msvc`（Windows 11，建议 `rustc 1.83+`）。

## 功能

- 框选屏幕区域，按帧指纹跳过静止画面，Windows OCR（`Windows.Media.Ocr`）识别日文
- 文本归一化、最短字数过滤、连续 N 帧稳定判定、与上一句 Dice 去重
- OpenAI 兼容翻译（DeepSeek / 通义 / 智谱 / Moonshot / OpenAI / 自定义），术语表与前文窗口
- SQLite 缓存与双语历史，导出 TXT / CSV / SRT
- 透明点击穿透叠加层、悬浮历史窗、控制面板、托盘、全局热键
- `127.0.0.1:8790` 接收 Textractor 等外部 Hook：`POST /api/source/text`

默认热键：`Alt+T` 开始/停止识别，`Alt+O` 叠加层，`Alt+F` 强制重译，`Alt+S` 朗读原文，`Alt+H` 历史窗。

## 数据兼容

默认可直接打开原版数据目录 `%APPDATA%\GalTranslator\data\gal-translator.db`。设置、API Key、术语表、缓存、历史均可沿用。详见 [docs/data-format.md](docs/data-format.md)。

数据目录也可在 `config.json` 或设置页修改。示例见 [config.example.json](config.example.json)。

## 构建

在 Windows 上安装 [Rust](https://rustup.rs/)（MSVC 工具链）后：

```bat
cargo build --release
```

产物：`target\release\gal-translator-native.exe`。

发布配置已启用 `opt-level = "z"`、`lto`、`codegen-units = 1`、`strip`、`panic = "abort"`。

### 日语 OCR

Windows 设置 → 时间和语言 → 语言和区域 → 添加「日本語」，并勾选光学字符识别。未安装时可在设置里改用 Tesseract CLI（需自行安装并把 `tesseract` 加入 PATH）。

### Hook

```bat
curl -X POST http://127.0.0.1:8790/api/source/text -H "Content-Type: application/json" -d "{\"text\":\"こんにちは\"}"
```

## 测试

```bat
cargo test
```

覆盖数据库迁移与旧库打开、OCR 归一化、稳定判定、提示词与术语注入、缓存、导出、Hook 解析、配置与设置。

## 限制

- 独占全屏无法叠加，请改用窗口化或无边框窗口
- 竖排与艺术字体 OCR 准确率有限，可用手动输入兜底
- 缓存 key 不含上下文；同句不同语境会复用首次译文，可用强制重译覆盖
