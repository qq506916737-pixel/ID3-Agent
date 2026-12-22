# ID3Genius · Windows 桌面版

**启动 [ID3Genius-0.5.0-x64.exe](release/ID3Genius-0.5.0-x64.exe)**。本机已安装 WebView2。程序为单文件便携 EXE，内置前端、纯 Rust 多路分层识别引擎、Chromaprint、纯 Rust ShazamIO、SpotAPI-Rust 与 7 源免 Key 公开搜索，无需 Python、FFmpeg、本地 Web 服务或额外模型目录。

## 0.5 分层多路识别、最高权重自动直写与全量 ID3 展示

0.5 版按照完整的 **L0–L6 多路分层证据框架**重构了识别、补全与交付闭环：无需用户人工逐首确认，系统对所有 ID3 字段按证据权重自动选出最高分并**直接原子写入音频文件**，写后立即实盘回读并在界面完整展示音频文件内的全部 ID3 信息。

1. **L0 全量解析与目录专辑预聚类**：Lofty 读取全部 **35 项结构化 ID3 字段**、内嵌封面（自动解析 PNG/JPEG 像素宽高）、内嵌歌词以及文件底层**全部原始二进制数据帧**（`TIT2`、`TDRC`、`TDOR`、`APIC`、`USLT`、`UFID`、`TXXX`、`PRIV`、`POPM` 等）；同时预扫描同目录兄弟歌曲形成专辑共识。
2. **L1 双声纹与双目录并发识别（`t = 0` `tokio::join!`）**：
   - **路径 1**：Chromaprint → AcoustID 第一声纹 + iTunes / MusicBrainz 双目录 + 可选 Groq / 自定义 LLM 联网核验；
   - **路径 2**：纯 Rust ShazamIO 多窗口声纹（12s × 1–5 窗、偏斜过滤、`track_about` 提取 ISRC / 流派 / 厂牌 / 封面 / 歌词）+ 共享缓存目录核验。
3. **L2 跨库 ID 枢纽互证与地区别名本地化**：利用 ISRC 与 MusicBrainz UUID 并行回查 **MusicBrainz**（`ws/2/isrc`、`ws/2/recording` 含 `work-rels` 词曲作者关系与 `aliases` 官方地区艺人别名）与 **Deezer ISRC 枢纽**，达成双向锁定时升级至最高证据级 `E1`。
4. **L3 8 维加权距离与发行版原子锁定**：结合 ID 命中、标题、艺人、时长、原专辑/同目录聚类投票、偏好发行类型（原版专辑 > EP > 单曲 > 精选集）与地区偏好计算归一化距离 `d` 与次优分差 `margin`，原子锁定整组专辑发行元组并分离原始发行日（`TDOR`）与本版日期（`TDRC`）。
5. **L4 高清封面与时间戳歌词补全**：并发从 Cover Art Archive / iTunes 600px / Deezer 拉取封面（校验 JPEG/PNG 魔数），并从 **LRCLIB**（±2.5 秒时长核验，优先带时间戳的同步 `.lrc` 歌词）及 Shazam 补全内嵌歌词。
6. **L5 字段级最高权重自动拍板 & L6 安全原子直写**：
   - 所有字段按 **E1（92–99，ID 互证）> E2（80–91，声纹+目录核验）> E3（66–79，权威目录/专项库）> E4（48–84，有效本地原标签）** 自动取最高权重值，零人工确认，且不会清空用户原有的合法备注或已有同步歌词；
   - 写前自动将原标签备份至 `%LOCALAPPDATA%\local.id3genius.desktop\results.sqlite` 的 `tag_backups` 表 → 同盘临时副本写入标签与封面/歌词（默认 **ID3v2.3 UTF-16** 兼容 Windows/iTunes/车机，可在设置切换 ID3v2.4 UTF-8，并自动清理易导致乱码截断的旧版 30 字节 ID3v1）→ 校验 MPEG 音频流时长与采样率不变 → 原子替换原文件并实时回读展示。

## 软件界面全量 ID3 检视

右侧详情面板分为三个标签页：
- **全部 ID3**：直接展示音频文件实盘内嵌的高清封面（`APIC`）、四大分组共 34 项文本与 UUID 标识字段（可一键展开空白槽位）、完整内嵌歌词全文（`USLT`），以及文件底层**全部原始 ID3 数据帧清单**；
- **权重决策**：逐字段展示系统自动决策的最高权重得分、证据等级（`E1–E4`）、写入前后对比与各候选来源打分明细；
- **识别依据**：展示 L2/L3 ID 枢纽与距离分差、Agent 双路径裁决、AcoustID、Rust ShazamIO 多窗口详情与目录候选。

## 设置与联网

右上角 **识别设置** 可调整自动写入与各数据源开关：

| 设置项 | 默认与用途 |
| --- | --- |
| 自动最高权重直写 MP3 | **默认开启**（支持 ID3v2.3 / ID3v2.4 切换，写前自动备份原标签并清理旧版 ID3v1）。关闭后退回只读预览模式。 |
| 自动内嵌封面与歌词 | **默认开启**。从 Cover Art Archive / iTunes / Deezer 下载封面写入 `APIC`，从 LRCLIB / Shazam 获取歌词写入 `USLT`。 |
| 目标地区偏好 | 默认 **中国香港（HK）**。控制 iTunes 地区、发行国家偏好以及 MusicBrainz 官方地区艺人别名（HK/TW 繁体、CN 简体）。 |
| Rust ShazamIO（路径 2） | **默认开启**，无需 API Key。支持窗口时长（默认 12 秒）、多窗口数（默认 3）、偏斜过滤（默认 0.005）与代理。 |
| AcoustID（路径 1） | 默认开启，填应用密钥（或环境变量 `ACOUSTID_APP_KEY`）后联网查询录音 MBID。 |
| Groq / 自定义模型 | 检测到 `GROQ_API_KEY` 时自动启用 Groq GPT-OSS 120B 网页搜索与双路近距冲突三选一裁决；也支持本机或 HTTPS OpenAI 兼容模型 + Brave Search。 |

## 开发与构建

前提为 Windows x64、WebView2、Visual Studio 2022 C++ x64 工具链、Rust stable MSVC、Node.js 及 npm。运行 `./build.ps1` 自动执行前端类型检查与打包、Rust 全量发布测试并生成 `release/ID3Genius-0.5.0-x64.exe`。

- [系统设计与字段优先级规范](design/architecture.md)
- [项目状态与验证记录](design/PROJECT_STATUS.md)
- [ShazamIO Python vs Rust 59/59 一致性报告](design/shazam-parity-report.json)
