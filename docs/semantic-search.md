# 本机语义检索评测

本次问题集用于检查在实际资料中能否找回指定证据，未评估生成回答的准确率。问题由开发时参照原文编写，没有独立盲测。没有使用个人评论库或调用远端模型。模型安装方式见 [README](../README.md)。

## 本机观测

以相同的 50 个完整中文问题搜索 10 份资料，共 664 个片段。每题对应一个预先指定的 Markdown 起始行或任务对白节点。前五条按折叠重复后的可见顺序统计。其他段落即使也能解释问题，仍记为未命中。

| 模式 | 首条命中 | 前五条命中 | 后续查询中位耗时 |
| --- | ---: | ---: | ---: |
| 精确检索 | 0/50 | 0/50 | 0.10 ms |
| 混合检索 | 35/50 | 42/50 | 1.02 ms |
| 本机语义检索 | 40/50 | 45/50 | 21.48 ms |

同一台 Windows 电脑，Release 构建，测试使用内存数据库。语义检索首次加载模型并计算全部片段花费 5.74 秒。后续 49 次复用内存向量，第 95 百分位耗时约 24.32 ms。时间包含后端查询及结果核验，不含 UI 等待和绘制。样本规模、文本长度和处理器都会影响耗时。

精确检索要求连续词组命中，问题集以自然语言改写为主，没有专门改写成关键词。因此这组数字不能推断它查固定台词或数字的效果。语义检索也有误排，例如询问安柏如何介绍自己的职务时，目标对白只排到第 31 位。查人名、固定台词或数值时，可切换回混合或精确检索。保留混合检索作为默认选项。

## 复现

1. 安装指定模型。将 `GI_EBOOK_SAMPLE` 指向 [GI-Ebook 固定快照](https://github.com/MIN-121/GI-Ebook/tree/e145c73f85b89ebd18f505a88569d86a0d3d7e25) 的样本目录，保存该版本的递归 Git 树为 `tree.json`，将安柏、丽莎、冒险家、与神性同行、风之翼、丛林树蛙、以理服人对应的 Markdown 原样保存为 `characters.md`、`lisa.md`、`artifacts.md`、`books.md`、`misc.md`、`creatures.md`、`weapons.md`。测试核对标题和字节长度。
2. 将 `GI_SAMPLES` 指向[剧情阅读器](https://genshin.klusure.com/)样本目录，沿用已有 `v2_kb_samples` 测试的 `_catalog.json.gz`、`_quest_354.json.gz`、`_quest_356.json.gz`、`_quest_7037.json.gz` 和编号为 234、307 的 `_text_编号-CHS.json.gz`。站点数据可能更新，正文变动会影响排名。
3. 执行 `cargo test -p bili-backend --release --locked --offline semantic_public -- --ignored --nocapture`。题目、目标和计分逻辑见[评测代码](../backend/src/services/knowledge/search/evaluation.rs)。模型和原始样本不随代码分发。
4. 执行 `cargo test -p bili-backend --release --locked --offline bge_reference -- --ignored` 核对首向量前八维和两组余弦值，参考值由独立 NumPy 实现计算。执行同一命令并将测试名换成 `semantic_disk`，验证临时文件库、后台任务和停用后的查询。

权重 SHA-256 为 `354763b9b1357bc9c44f62c6be2276321081ed2567773608c0d0785b61d5a026`，词表为 `45bbac6b341c319adc98a532532882e91a9cefc0329aa57bac9ae761c27b291c`。
