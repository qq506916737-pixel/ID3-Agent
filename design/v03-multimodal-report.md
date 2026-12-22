# ID3 Agent 0.3.0 的多模态真实测试

## 结论

这次按用户指定的通用四路架构对之前的 8 个文件做了真实测试。

~~~text
文件名和原始标签
    + Chromaprint → AcoustID → 录音候选
    + YAMNet → 音频事件分类
    + Whisper → 本地语音线索
    + Groq browser.search → 外部网页线索
                 ↓
        MusicBrainz / iTunes / 官方页面
                 ↓
             字段级裁决
~~~

### 新音频层结果

- 8/8 完成本地内容分析
- 8/8 完成 AcoustID 请求
- 5/8 返回 AcoustID 录音候选
- 3/8 无指纹命中
- 原始 8 个 MP3 的哈希没有变化

### 内容识别结果

| 文件 | 类型 | 主要结论 |
| --- | --- | --- |
| A State of Trance Episode 1110 | music | Music，少量英语语音 |
| BLACK BOX - VALORANT | music | Music，Electronic music |
| Background Check | music | Music，Percussion 和 Drum |
| Burn It All Down | music | Music，低信号语音 |
| Die For You | music | Music，Electronic music 和 Dubstep |
| MetaLabz.gg Space | speech | Speech，英文语音 |
| POP STARS | music | Music，Pop music |
| cat1 | animal | Animal、Cat、Meow |

### AcoustID 结果

| 文件 | 结果 |
| --- | --- |
| A State of Trance Episode 1110 | 最高分 0.9665，但没有可用 recording 明细 |
| BLACK BOX - VALORANT | 无命中 |
| Background Check | 无命中 |
| Burn It All Down | 最高分 0.9832，包含原版和混音候选 |
| Die For You | 最高分 0.9675，1 条录音候选 |
| MetaLabz.gg Space | 无命中 |
| POP STARS | 最高分 0.9600，K/DA 候选 |
| cat1 | 无命中 |

AcoustID 只产生录音候选。Burn It All Down 的测试证明了不能取第一条候选。Agent 继续用视频时长、艺人署名和音乐目录排除了混音版本。

## 最终识别结论

结合本次新的音频层与前一轮已经验证过的真实 Groq 搜索证据，5 个文件得到可靠的标题或署名，3 个文件继续保持未确定。

| 文件 | 最终结论 |
| --- | --- |
| A State of Trance Episode 1110 | 2023-03-02: A State of Trance #1110，Armin van Buuren、Ruben de Ronde、Ferry Corsten |
| BLACK BOX - VALORANT | BLACK BOX - Valorant，艺人留空 |
| Background Check | 未确定。29.806 秒，多首同名候选，没有同一录音证据 |
| Burn It All Down | Burn It All Down，League of Legends Music & PVRIS |
| Die For You | Die For You，VALORANT Music & Grabbitz |
| MetaLabz.gg Space | 未确定。音频是语音内容，但缺少唯一场次 |
| POP STARS | POP/STARS，K/DA、Madison Beer、i-dle、Jaira Burns 和 League of Legends Music |
| cat1 | 未确定。音频主要是动物声和猫叫 |

因此，剩下的 3 个文件在加入指纹和音频内容识别后仍然无法自动准确识别。Agent 保持 unresolved，避免把同名歌曲、节目或音效写入错误的艺人和专辑。

## 真实模型调用说明

新版应用使用 Groq GPT-OSS 120B。最终联测中，部分文件真实执行了 browser.search 并保存请求 ID和网页来源。连续测试时 Groq 对部分请求返回 HTTP 400 或限流，应用将其记录为失败，不把模型猜测当成结果。之前的 GPT-OSS 20B 实测已经为 A State of Trance、BLACK BOX、Burn It All Down、Die For You 和 POP/STARS 保存了真实网页证据。

这说明当前系统有两个独立质量维度。音频层能够稳定提供声音类别和指纹状态，外部模型服务的限流或请求错误会影响网页补充结果。最终状态会区分这两种情况。

## 证据

- [AcoustID 官方 Web Service](https://acoustid.org/webservice)
- [YAMNet 官方说明](https://www.tensorflow.org/hub/tutorials/yamnet)
- [YAMNet ONNX 模型](https://huggingface.co/zeropointnine/yamnet-onnx)
- [Whisper Base ONNX 模型](https://huggingface.co/onnx-community/whisper-base)
- [Burn It All Down 官方 MV](https://www.youtube.com/watch?v=1Z6CHioIn3s)
- [Die For You 官方 MV](https://www.youtube.com/watch?v=h7MYJghRWt0)
- [POP/STARS 官方 MV](https://www.youtube.com/watch?v=UOxkGD8qRB4)

## 输出

- [音频和指纹加 Agent 结果](v03-batch.json)
- [音频和指纹加 Agent CSV](v03-batch.csv)
- [AcoustID 单独测试](acoustid-trials.json)
- [内容模型单独测试](content-trials.json)
- [前一轮 8 文件真实网页证据](eight-multimodal.json)

测试仍然是只读模式。没有自动写回 ID3。
