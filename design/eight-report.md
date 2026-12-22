# 8 个无艺人标签文件的真实测试

2026-12-17 · ID3 Agent 0.2.0 · Windows x64 · 只读 · iTunes HK

## 结论

8 个文件中，3 首音乐视频和 1 期长节目找到了有依据的标题及署名，1 首版权音乐只确认了标题。3 个文件没有足够证据。未确认任何文件的具体专辑发行版。**这组样本可以证明实际执行过搜索，也能揭示误匹配风险。没有独立人工标注的录音和发行版全集，无法据此计算准确率。**

[旧版导出记录](ID3-1797476064.json) 对应 8 个不同路径。程序重新读取这些文件，实际扫描标识全部与旧记录相同。旧版结果为 8 个 unresolved。6 个文件没有标题，2 个只有视频标题，全部没有艺人。最终批量测试通过应用使用的同一 Rust Network::resolve 执行，绕过缓存并发处理 3 个文件。模型为 Groq 的 openai/gpt-oss-20b。8 个独立请求 ID、17 次 browser.search、129 条保留的来源记录，耗时 91.10 秒。来源线索可能重复，包含无关页面，只有经规则核对的条目才进入结果。3 个文件遇到 MusicBrainz HTTP 503。MetaLabz 模型请求尝试 3 次后成功。

| 文件与时长 | 自动结果 | 核验 |
| --- | --- | --- |
| A State of Trance Episode 1110 · 2:01:34.877 | 2023-03-02: A State of Trance #1110，Armin van Buuren、Ruben de Ronde、Ferry Corsten | [节目官网](https://www.astateoftrance.com/asot-1110/) 与 [MusicBrainz](https://musicbrainz.org/release/b2a6e5ed-9c3e-4f84-91b2-007d6597a6b3) 的期号相符。录音差 0.469 秒。这里是节目署名，不能当成所有分曲的演唱者。 |
| BLACK BOX - VALORANT · 3:59.804 | BLACK BOX - Valorant，艺人留空 | [韩国版权委员会](https://gongu.copyright.or.kr/gongu/wrt/wrt/view.do?menuNo=200020&wrtSn=13304308) 标注 3:59。外部复核发现 [Pixabay](https://pixabay.com/music/dance-black-box-valorant-12393/) 署名 BLACKBOX，4:00。后者作为人工调查补充，不计入程序自动结果。 |
| Background Check · 0:29.806 | 未确定 | 短片段、多首同名录音。不同搜索轮次提议了不同艺人，未能对应时长。 |
| Burn It All Down · 3:32.114 | League of Legends Music & PVRIS | [视频](https://www.youtube.com/watch?v=1Z6CHioIn3s) 212 秒，[目录单曲](https://music.apple.com/us/album/burn-it-all-down-single/1833372824) 201.840 秒。视频差 0.114 秒。 |
| Die For You · 3:38.096 | VALORANT Music & Grabbitz | [视频](https://www.youtube.com/watch?v=h7MYJghRWt0) 218 秒，[目录单曲](https://music.apple.com/us/album/die-for-you-single/1833372288) 212.927 秒。视频差 0.096 秒。 |
| MetaLabz.gg Space · 30:39.840 | 未确定 | 本地抽查有英语谈话，找到多个同名空间活动，缺少可唯一关联的时间和场次。 |
| POP STARS · 3:22.945 | POP/STARS，K/DA、Madison Beer、i-dle、Jaira Burns、League of Legends Music | [视频](https://www.youtube.com/watch?v=UOxkGD8qRB4) 203 秒，[商店条目](https://music.apple.com/hk/album/pop-stars-feat-jaira-burns-league-of-legends-music/1831861471?i=1831861474) 191.100 秒。视频差 0.055 秒。采用商店署名，官方视频使用 (G)I-DLE 的旧写法。 |
| cat1 · 4:22.191 | 未确定 | 检索到同名音效和多个候选作者，未取得可靠音频对应。模型在不同轮次给出不同人名，均未采纳。 |

## 验证范围

- [CSV](eight-final.csv) 与 [JSON](eight-final.json) 直接来自最终实测。JSON 中 result.research.proposal 为未验证提议，result.tags 为最终输出。[交叉校验](eight-verified.json) 包含请求、来源数量、文件一致性和导出比对。[输入哈希](eight-before.json) 用于确认八首原文件保持不变。
- 当前二进制单独通过桌面窗口重查 Burn It All Down。界面显示真实请求 ID `chatcmpl-3295d7fc-efe1-4304-b31b-f4c515d449dd`、1 次网页搜索、10 个来源和视频地址。该次不计入整批统计。
- 仅为独立核验，在本机将部分音频片段交给本地 Whisper base.en，三首 MV 的语音片段与作品相符，长谈话可与音乐区分。无清晰人声时可能产生幻觉。该步骤不参与程序匹配，未上传文件、音频样本或转写正文。未启用 AcoustID。搜索和模型请求会发送文件名及歌曲线索。
- 19 项离线测试通过。启动时在 Rust 读取系统环境变量 GROQ_API_KEY。没有使用未获鉴权的智谱接口，也不依赖 Brave 密钥。源站结果和限流可能变化，此次为一次可追溯的实测，不能保证每次命中相同。

## 重跑

在项目根目录的 VS x64 Developer PowerShell 下执行以下命令。重跑会消耗 Groq 额度并更新 eight-final 文件。若要保留本次结果请先复制报告。

```powershell
$env:ID3_TEST_MANIFEST = (Get-Item -LiteralPath '.\design\ID3-1797476064.json').FullName
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'ID3Agent\target'
cargo test --manifest-path src-tauri/Cargo.toml --release --locked selected_batch -- --ignored --nocapture
```

