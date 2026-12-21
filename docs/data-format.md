# 数据格式 · GalTranslator Native

本应用与原版 Electron `gal-translator` 共用同一套本机数据，便于直接替换。

## 目录

默认位置：

| 路径 | 说明 |
| --- | --- |
| `%APPDATA%\GalTranslator\config.json` | 数据目录与 Hook 端口 |
| `%APPDATA%\GalTranslator\data\gal-translator.db` | SQLite 主库 |
| `%APPDATA%\GalTranslator\data\backups\` | 启动前快照（最多 5 份）与损坏隔离 |
| `%APPDATA%\GalTranslator\data\exports\` | TXT / CSV / SRT 与术语表导出 |
| `%APPDATA%\GalTranslator\data\logs\gal-translator.log` | 运行日志（不含对话正文） |

`config.json`：

```json
{
  "dataDir": "",
  "hookHost": "127.0.0.1",
  "hookPort": 8790
}
```

`dataDir` 为空时使用 `%APPDATA%\GalTranslator\data`。仍可读原版留下的 `data-dir.json`。环境变量 `GT_DATA_DIR` 优先于配置文件。

## SQLite 架构（migration v1，`user_version = 1`）

与 `server-src/db/migrations.ts` 一致，只增不改。

### `settings`

| 列 | 类型 | 说明 |
| --- | --- | --- |
| `key` | TEXT PK | `app` 保存整份设置 JSON；`glossaryVersion` 保存术语表版本 |
| `value` | TEXT | JSON 或整数字符串 |

`app` 的 JSON 使用 camelCase，字段与原版 `AppSettings` 相同：`engine` / `ocr` / `prompt` / `capture` / `overlay` / `historyWindow` / `tts` / `hotkeys` / `gameTitle`。

### `glossary`

`id, source UNIQUE, target, note, enabled, created_at`

### `cache_translations`

`cache_key PK, source_text, translated_text, engine, model, prompt_version, glossary_version, hit_count, created_at`

缓存 key = `sha256(model|promptVersion|glossaryVersion|normalizeForCompare(原文))` 的前 40 位十六进制。不含上下文。

### `sessions`

`id, name, game_title, created_at, ended_at`

### `history`

`id, session_id, seq, source_text, translated_text, engine, model, cached, latency_ms, created_at`

## 导出

- **TXT**：原文、译文、`— 时间`，条目之间空一行
- **CSV**：UTF-8 BOM，表头 `序号,原文,译文,时间,缓存`
- **SRT**：按记录时间铺轴，单条最短 1.5 秒
- **术语表 CSV**：UTF-8 BOM，表头 `原文,译文,备注,启用`

## Hook 桥接

```
POST http://127.0.0.1:8790/api/source/text
Content-Type: application/json

{"text":"……"}
```

可选字段：`source`（`hook` / `manual`）、`speaker`。
