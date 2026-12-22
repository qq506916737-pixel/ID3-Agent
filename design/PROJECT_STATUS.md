# ID3 Agent 项目状态、架构与验证记录

> 整理日期：2026-12-17  
> 当前版本标识：**0.5.0**（L0–L6 分层多路识别 + 最高权重自动原子直写 + 全量 ID3 帧展示，已发布单文件便携 EXE）  
> 工作目录：`D:\Users\admin\Desktop\Ghidra-project\ID3-Agent`  
> 当前产品状态：**已完成全自动识别与安全原子直写闭环**（默认自动将最高权重完整 ID3 写入音频文件，写前备份原标签并校验音频流；设置中亦可切回只读预览模式）

## 1. 核心能力总览

| 能力 | 状态 | 说明 |
| --- | --- | --- |
| Tauri 2 + React 19 + Pure Rust 桌面应用 | 已完成 | 单文件便携 EXE（23.58 MB），零 Python / FFmpeg / ONNX 模型目录依赖 |
| L0 全量 ID3 帧扫描与目录专辑预聚类 | 已完成并测试 | Lofty 完整解析 35 项结构化字段、APIC 封面像素尺寸、USLT 歌词与全部底层原始帧；稳定路径 ID + 物理快照 `stamp` 分离；`FolderClusters` 统计同目录专辑共识 |
| L1 双路径并发识别（`t=0`） | 已完成并实测 | 路径 1（Chromaprint/AcoustID + iTunes/MB + Groq/自定义 LLM）与路径 2（纯 Rust ShazamIO 多窗口，`59/59` Python 一致性）全并行运行 + 跨路径共享目录查询缓存 |
| L2 跨库 ID 枢纽互证与地区别名本地化 | 已完成并实测 | ISRC 并行回查 MusicBrainz（`ws/2/isrc`、`ws/2/recording?inc=...work-rels+work-level-rels+aliases`）与 Deezer ISRC 枢纽，锁定 E1 最高证据、补齐作曲/作词并按地区选择官方中文/英文艺人别名 |
| L3 8 维加权距离与发行版原子锁定 | 已完成并测试 | `compute_release_distance` 综合 ID/标题/艺人/时长/专辑共识/原版偏好/地区/目录投票计算归一化距离 `d` 与次优分差 `margin`；分离 `TDOR`（原始发行日）与 `TDRC`（本版发行日） |
| L4 高清封面与时间戳歌词补全 | 已完成并实测 | 并发下载 Cover Art Archive / iTunes 600px / Deezer 封面（白名单 HTTPS + JPEG/PNG 魔数校验）与 LRCLIB ±2.5s 同步 LRC / Shazam 歌词 |
| L5 字段级最高权重自动决策 | 已完成并测试 | 35 项字段 + 封面按 **E1(92–99) > E2(80–91) > E3(66–79) > E4(48–84 有效原标签)** 自动拍板，无需人工确认；输出完整 `FieldDecision` 溯源链 |
| L6 备份后原子直写 MP3 & 实盘回读 | 已完成并实测 | 原标签自动写入 SQLite `tag_backups` 表 → 临时副本写入全量 ID3v2.3/2.4 帧并清除旧版截断 ID3v1 → 校验 MPEG 时长(≤10ms)/采样率不变 → 原子替换 → `scan_one` 实盘回读推送 UI |
| 全量 ID3 桌面展示界面 | 已完成 | 右侧三页签：**全部 ID3**（封面大图 + 4 分组 34 项字段 + 歌词全文 + 全部底层原始 ID3 帧）、**权重决策**（每字段得分与候选打分明细）、**识别依据**（ID 枢纽、距离分差、双路径裁决与 Shazam 多窗口） |
| 0.5.0 发布包 | 已构建并校验 | `release/ID3-Agent-0.5.0-x64.exe`（24,730,112 字节） |

## 2. 模块结构（v0.5.0）

| 模块 / 文件 | 职责 |
| --- | --- |
| `src-tauri/src/audio.rs` | Lofty 全量 35 字段/封面/歌词/原始帧读取、PNG/JPEG 尺寸解析、Chromaprint 声纹计算、带句柄释放与音频流校验的原子写入 `write_tags_atomic` |
| `src-tauri/src/enrich.rs` | L2 ID 枢纽（MB ISRC/Recording/Work/Aliases + Deezer ISRC）、L3 目录聚类 `FolderClusters` 与 8 维加权距离 `compute_release_distance`、L4 CAA/iTunes 封面与 LRCLIB 歌词、L5 `WeightedPool` 字段级最高权重自动决策 |
| `src-tauri/src/providers.rs` | 网络限流池、跨路径共享目录缓存 `lookup_cache`、合规 MB User-Agent、白名单安全封面下载、路径 1 编排与 `resolve_full` 入口 |
| `src-tauri/src/shazam.rs` | 路径 2 纯 Rust ShazamIO 编排（含完整歌词、厂牌、ISRC、封面提取与独立目录核验） |
| `src-tauri/src/adjudicate.rs` | Agent 路径级统一裁决（双路一致融合、四级冲突仲裁、受约束 LLM 三选一、故障隔离） |
| `src-tauri/src/matching.rs` | 线索解析、繁简归一、`same_work`、候选评分与 `Resolution` 完整溯源结构 |
| `src-tauri/src/research.rs` | Groq GPT-OSS 120B `browser_search`、自定义模型、YouTube 与版权目录核验 |
| `src-tauri/src/desktop.rs` | Tauri IPC、3 并发批量调度、SQLite `v5.0` 缓存与 `tag_backups` 自动备份表、自动写入与实盘回读推送、CSV/JSON 导出 |
| `src/types.ts` / `src/main.tsx` / `src/Detail.tsx` / `src/style.css` | 列表封面缩略图与写入状态展示、全量 ID3 三页签检视器（34 项结构化字段 + 封面 + 歌词 + 原始帧 + 权重明细）、自动写入与 ID3v2.3/2.4 设置面板 |
| `third_party/shazamio-core-rust/` | MIT 纯 Rust Shazam 多窗口声纹核心（62 项测试通过） |
| `third_party/shazamio-rust/` | MIT 纯 Rust ShazamIO 完整客户端（14 项单测 + 59/59 Python 一致性通过） |

## 3. 验证与实测结果（v0.5.0）

### 3.1 编译、静态检查与离线单测

| 套件 | 命令 | 结果 |
| --- | --- | --- |
| 前端 TypeScript + Vite | `npm.cmd run build` | 通过（`tsc --noEmit` 零错误，Vite 3.17s） |
| Rust 静态检查 | `cargo clippy --locked --all-targets -- -D warnings` | **0 warning** |
| `shazamio-core-rust` | `cargo test --release` | **62 passed, 0 failed** |
| `shazamio-rust` | `cargo test --release` + Python 一致性 | **14 passed / 59/59 一致** |
| `src-tauri` 离线单测 | `cargo test --locked --release` | **33 passed, 0 failed**（含原子直写全帧回读、ID3v1 清除、ISRC/MBID 校验、地区别名、加权距离、权重池与故障注入） |

### 3.2 真实 MP3 端到端自动直写实测（`live_auto_write_temp_copy`）

对临时副本 `一絲不掛.mp3` 运行完整 L0–L6 流程（原工作区样本文件保持不变），**12.04 秒**自动决策并直写 **27 个 ID3v2.3 帧**，实盘回读结果：

- **基础曲目**：`TIT2 = 一絲不掛`，`TPE1 = 陳奕迅`（MB 官方香港繁体别名），`TALB = Time Flies`，`TRCK = 3/6`，`TCON = 廣東歌/香港流行樂`
- **ID 枢纽与创作信息**：`TSRC = HKUM71000261`，`TCOM = Christopher Chak`，`TEXT = 林夕`，`TPUB = Cinepoly Records`，`UFID / TXXX MB Recording ID = 06e6771e-ce7b-4109-a81e-7110e7e30d4a`，`MB Album ID = 122fbd2f-00e4-438f-90ad-86cc5aa5000f`
- **多媒体嵌入**：`APIC` 高清封面 `500×439` JPEG（58,783 字节）+ `USLT` 内嵌歌词 34 行

## 4. 发布包信息

- 产物路径：`release/ID3-Agent-0.5.0-x64.exe`
- 构建时间：2026-12-17 17:11:01
- 文件大小：**24,730,112 字节（23.58 MB）**，单文件便携分发
- SHA-256：

```text
4A9FB493B492F995C83A52E8C5ED29515DC7BC629C51280D5C3964E8574A569D
```

## 5. 后续可选演进

1. **可视化一键撤销**：后端已在 SQLite `tag_backups` 表中自动记录每次写入前的原标签，后续可在界面增加「恢复到写入前标签」一键撤销按钮。
2. **多格式扩展**：将桌面扫描与写入层从 MP3 扩展到 FLAC / M4A / OGG / Opus（Lofty 与 `shazamio-core-rust` 均已原生支持）。
3. **大规模标注评测集**：构建 ≥ 300 首多语种、多艺人、无标签与错标签评测集，持续校准 L3 距离权重与 margin 阈值。
