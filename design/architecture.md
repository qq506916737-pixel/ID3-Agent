# ID3 Agent 的架构、分层补齐与字段权重规范（v0.5.0）

## 1. L0–L6 多路分层自动补齐与原子直写架构

v0.5.0 采用「**录音身份先于发行版、唯一 ID 先于文本匹配、发行元组原子化、字段级最高权重自动拍板、写前备份与音频流完整性校验**」的六层架构：

```text
原始 MP3 文件 + 同目录兄弟文件
  │
  ├── [L0 全量解析与聚类预扫] (audio.rs / enrich.rs / desktop.rs)
  │     ├── Lofty 读取 35 项结构化标签 + APIC 封面宽高 + USLT 歌词 + 全部底层原始 ID3 帧
  │     ├── 双标识体系：稳定逻辑主键 path_id + 物理文件快照 stamp
  │     ├── FolderClusters：扫描同目录兄弟歌曲专辑共识与曲目总数
  │     └── SQLite v5.0 缓存检查（未命中则进入 3 并发流水线）
  │
  ├── [L1 双路径并发识别 · t = 0 tokio::join!] (providers.rs / shazam.rs / adjudicate.rs)
  │     ├── Path 1：Chromaprint → AcoustID + simplecc 线索 + iTunes/MB 双目录 + 可选 Groq/LLM 网页核验
  │     ├── Path 2：纯 Rust ShazamIO 多窗口声纹 (12s×1–5) + max_skew(0.005) + track_about + 目录核验
  │     └── Agent 路径级裁决（一致融合 / 冲突四级仲裁 / 单路故障隔离）
  │
  ├── [L2 跨库 ID 枢纽互证与地区别名本地化] (enrich.rs)
  │     ├── ISRC 并行回查 MusicBrainz ws/2/isrc/{isrc} 与 Deezer api.deezer.com/track/isrc:{isrc}
  │     ├── MB recording/{mbid} 深度补全：work-rels 作曲(TCOM)/作词(TEXT) + aliases 官方地区艺人别名
  │     └── 多源 ID 双向吻合时锁定最高证据等级 E1
  │
  ├── [L3 8 维加权距离与发行版原子锁定] (enrich.rs)
  │     ├── 综合 ID(5.0)、曲名(3.0)、艺人(3.0)、专辑共识(2.5)、时长(2.0)、目录聚类(1.5)、发行类型(1.2)、地区(0.8)
  │     ├── 原版专辑优先（Album > EP > Single > Compilation），区分原始发行日 TDOR 与本版发行日 TDRC
  │     └── 满足 d <= 0.34 且次优不同版本分差 margin >= 0.03 时原子锁定整组专辑字段
  │
  ├── [L4 多媒体并发补全] (enrich.rs / providers.rs)
  │     ├── 封面 APIC：CAA Release(93) > iTunes 600px(90) > CAA Release-Group(88) > Deezer(86) > Shazam(76)
  │     └── 歌词 USLT：LRCLIB ±2.5s 同步 LRC(91) > 原同步 LRC(84) > LRCLIB 纯文本(81) > Shazam(78)
  │
  ├── [L5 字段级最高权重自动拍板] (enrich.rs)
  │     └── 35 项字段 + 封面独立按 0–100 权重自动选最高分（无需用户确认），生成完整 FieldDecision 溯源链
  │
  └── [L6 备份后原子直写与实盘回读] (audio.rs / desktop.rs / Detail.tsx)
        ├── 原文件 Tags 自动写入 SQLite tag_backups 表
        ├── 同目录临时副本写入全量 ID3v2.3/2.4 帧、封面与歌词，自动移除易截断的尾部 ID3v1
        ├── 回读校验 MPEG 音频时长（误差 <= 10ms）与采样率完全一致 → 原子替换原文件
        └── scan_one 实盘重读 → 前端实时展示文件内全部 ID3 字段、内嵌封面、歌词全文与底层全部原始帧
```

## 2. 证据等级与字段最高权重取舍矩阵

系统无需人工审批，按以下四级证据权重（`0–100`，写入门槛 `>= 40`）为每个字段自动选取最高权重值：

| 等级 | 权重区间 | 判定条件 |
| --- | --- | --- |
| **E1 · ID 双向互证** | `92 – 99` | 两个及以上独立数据源通过唯一 ID（ISRC ↔ MusicBrainz / Deezer，或双路径一致 + MBID/ISRC）交叉锁定 |
| **E2 · 声纹 + 目录核验** | `80 – 91` | AcoustID（`score ≥ 0.90`）或 ShazamIO-Rust 声纹命中并经权威目录时长核验，或 LRCLIB 精确时长同步 LRC |
| **E3 · 权威目录 / 专项库** | `66 – 79` | 权威目录文本与时长吻合候选、多版共识字段、Shazam 厂牌/单路封面或无时间戳纯文本歌词 |
| **E4 · 有效本地原标签** | `48 – 84` | 原 MP3 内已存在的合法 ID3 帧（普通字段基准 `48`，≥500px 本地高清封面 `72`，已带时间戳的本地同步歌词 `84`；无效曲号直接置 `0` 淘汰） |
| **E5/E6 · 文件名 / 未核实模型线索** | `< 40` | 禁止直接写入音频文件，仅用于触发 L1 目录检索 |

### 核心字段取舍细则

- **艺人（`TPE1`）**：MusicBrainz 官方地区语言别名（`95–99`，HK/TW 取繁体别名、CN 取简体别名）> 地区目录核验艺人（`86–90`）> Shazam 罗马音名（在中文区降权至 `70–72`，仅作声纹身份佐证，避免英文拼音覆盖中文歌手名）> 本地原艺人（`48`）。
- **专辑发行元组（`TALB` / `TPE2` / `TRCK` / `TPOS` / `TDRC` / `TDOR` / `TPUB` / `BARCODE` / `CATALOGNUMBER` / `MBAlbumId`）**：由 L3 胜出发行版按 `(1 - d)` 映射权重（`70–96`）原子整组注入，严禁跨不同专辑版本混拼曲号与日期。
- **录音码与创作者（`TSRC` / `TCOM` / `TEXT` / `UFID`）**：录音/作品级属性，可与任意已锁定发行版安全融合（如 Shazam/MB 提供 ISRC `97–98`，MB Work 关系提供作曲与作词 `92`）。
- **保留用户既有扩展信息**：对于联网未返回更高权重值的字段（如用户原有的 `COMM` 备注、`TENC` 编码器信息或第三方 `PRIV`/`POPM`/ReplayGain 帧），E4 本地权重自动胜出并在克隆 `Id3v2Tag` 时完整保留。

## 3. Tauri IPC 接口

| 入口 | 入参 | 返回和行为 |
| --- | --- | --- |
| `startup_paths` | 进程参数 | 返回启动参数中的目录或 MP3 路径 |
| `import_music` | `folder`、`recursive`、`dropped` | 后台线程全量扫描 MP3（含封面、歌词与全部原始 ID3 帧） |
| `resolve_batch` | `ids`、`settings`、`refresh`、`updates` | 最多 3 首并发执行 L0–L6；启用 `auto_write` 时自动备份并原子直写 MP3，通过 `Channel<Update>` 实时回推更新后的完整实盘 `Song` 与 `Resolution` |
| `cancel_batch` | 无 | 停止未完成队列，保留已完成识别与写入结果 |
| `forget` | `ids` | 从工作台列表移除所选条目 |
| `export_report` | `rows`、`format` | 导出含 19 项前后对比字段、写入状态、双路径裁决与 Shazam 诊断列的防公式注入 CSV 或全结构 JSON |
