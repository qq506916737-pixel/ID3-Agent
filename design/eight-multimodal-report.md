# 8 个文件的四路识别真实测试

2026-12-17 · ID3 Agent 0.3.0 · Tauri 2 + Rust · 只读

## 结果

本次按四路通用流程重新处理了之前的 8 个文件。

~~~text
文件名和原始 ID3
        ↓
本地音频指纹
        ↓
AcoustID + MusicBrainz
        ↓
YAMNet 音频事件分类
        ↓
Whisper 本地语音线索
        ↓
Groq GPT-OSS 120B + browser.search
        ↓
音乐目录与官方来源核验
        ↓
字段级 ID3 结果
~~~

| 统计项目 | 结果 |
| --- | ---: |
| 测试文件 | 8 |
| 本地内容分析成功 | 8/8 |
| AcoustID 请求成功 | 8/8 |
| AcoustID 返回录音候选 | 5/8 |
| AcoustID 无命中 | 3/8 |
| Groq 真实搜索请求 | 8/8 |
| 最终获得标题和艺人或节目署名 | 5/8 |
| 仍然未确定 | 3/8 |
| 原始 MP3 修改 | 0 |
| 离线测试 | 19 项通过 |

## 每个文件

| 文件 | 本地内容 | AcoustID | 最终结果 |
| --- | --- | --- | --- |
| A State of Trance Episode 1110 | music，语音少量，英文转写 | 高分但没有 recording 明细 | 节目名、期号和主持人由 MusicBrainz 与官网确认 |
| BLACK BOX - VALORANT | music，电子音乐 | 无命中 | 标题由版权目录和时长确认，艺人留空 |
| Background Check | music，鼓和打击乐 | 无命中 | 未确定 |
| Burn It All Down | music，低信号转写 | 高分，包含混音候选 | 官方 MV、PVRIS 署名和目录确认普通版本 |
| Die For You | music，电子音乐和 Dubstep | 高分，1 条录音候选 | 官方 MV、Grabbitz 署名和目录确认 |
| MetaLabz.gg Space | speech，英文转写 | 无命中 | 识别为语音内容，未确认具体场次 |
| POP STARS | music，流行和电子音乐 | 高分，K/DA 候选 | 官方 MV 和目录确认 POP/STARS |
| cat1 | other，Animal、Cat、Meow | 无命中 | 未确定，未把动物音频误写成歌曲 |

## 本机内容分析

YAMNet 在多个时间窗口输出 521 类事件，Whisper Base 在语音信号足够时输出本地线索。

| 文件 | 类型 | 主要事件 |
| --- | --- | --- |
| A State of Trance Episode 1110 | music | Music 0.6655 |
| BLACK BOX - VALORANT | music | Music 0.9658 |
| Background Check | music | Music 0.9547 |
| Burn It All Down | music | Music 0.7833 |
| Die For You | music | Music 0.8780 |
| MetaLabz.gg Space | speech | Speech 0.7012 |
| POP STARS | music | Music 0.8714 |
| cat1 | other | Animal 0.3795、Cat 0.3009、Meow 0.1841 |

这些结果帮助 Agent 选择搜索路径。它们没有被直接写成歌曲标签。

## 关键外部证据

- [A State of Trance 官方节目页面](https://www.astateoftrance.com/asot-1110/)
- [A State of Trance MusicBrainz 发行记录](https://musicbrainz.org/release/b2a6e5ed-9c3e-4f84-91b2-007d6597a6b3)
- [BLACK BOX - Valorant 版权目录](https://gongu.copyright.or.kr/gongu/wrt/wrt/view.do?menuNo=200020&wrtSn=13304308)
- [BLACK BOX - VALORANT Pixabay 记录](https://pixabay.com/music/dance-black-box-valorant-12393/)
- [Burn It All Down 官方 MV](https://www.youtube.com/watch?v=1Z6CHioIn3s)
- [Die For You 官方 MV](https://www.youtube.com/watch?v=h7MYJghRWt0)
- [POP/STARS 官方 MV](https://www.youtube.com/watch?v=UOxkGD8qRB4)

## 输出文件

- [最终多模态 JSON](eight-multimodal.json)
- [最终多模态 CSV](eight-multimodal.csv)
- [AcoustID 独立结果](acoustid-trials.json)
- [本地内容独立结果](content-trials.json)
- [测试前文件快照](eight-before.json)

8 个原文件的路径、大小和 SHA-256 与测试前一致。测试没有启用 ID3 回写。AcoustID 应用密钥只在测试进程中使用，没有写入程序或报告。

