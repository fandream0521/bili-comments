# v0.2.0 发布前验证

验证环境为 Windows x64、Rust 1.96.1、Node.js 22.21.0。使用本地 Release 构建。本次从 0.1.0 系列开发预览进入 0.2.0，包含预览阶段的兼容性改动。在线版本以 GitHub Releases 为准。

## 验收范围

- 通过格式、后端独立检查、工作区严格 Clippy、架构和版本核对、采集脚本回归测试。常规 Release 测试覆盖后端 100 项、前端 30 项。另有 18 项按需测试，单独执行了其中 7 项，包括 1 项真实模型联调和 6 项大规模测试。
- 桌面端对模型设置、远程分析、样本预览、报告与历史记录分别在 900×575 和 1240×780 明暗主题下进行 CPUI 离屏渲染。核对勾选后实际请求编号、纯图片排除、筛选变化、失败重试、换号后丢弃待返回结果。离屏测试不覆盖真实鼠标及所有 DPI。
- 数据层验证按身份隔离、全文字面搜索、跨页、删除、原评论变化、清理关联报告、默认恢复、扩展恢复和没有报告表的旧备份。
- 用独立的临时应用数据目录启动正式构建，分别执行 0.0.2 和 0.1.0-alpha.4 → 0.2.0 → 原版本 → 0.2.0。检查窗口响应、合成评论、120 份待审资料、草稿、角色偏好和新增报告。两条路径均通过 SQLite 完整性检查。旧版无法管理报告，实际降级前应保留升级前备份，避免用旧版执行清理或恢复。
- 本轮未使用 B 站登录态，未联网回归采集、搜索、图片或外部知识源。没有发布评论。现有的访问限制和暂停机制保持不变。

## 模型联调

通过程序后端和本机已有的 DeepSeek 环境配置发送虚构评论与虚构资料。一次复测遇到分类数组后附有其他内容，已兼容单份 JSON 外的说明文字并增加回归测试。多个结果、编号冲突、无效标签及缺失证据仍会触发失败或提示。回复草稿只接受完整 JSON 对象或其 Markdown 代码块，额外说明需要人工复核。

修复后 `deepseek-flash` 联调通过，整组约 4.75 秒。连接测试约 1 秒，分析报告引用全部 3 个样本。关于虚构展厅的好评、差评、询问分别归为正面、负面、中性。知识草稿给出的开放时间与审核通过的资料一致，引用编号有效。小样本只验证工作流程，不能据此推算模型准确率或响应时间保证。

下面的命令会向模型供应商发出请求，可能计费。需预先配置 `DEEPSEEK_API_KEY`。常规测试不会自动运行此项。

```powershell
$env:BILI_LIVE_MODEL_TEST = '1'
try {
  cargo test -p bili-backend --lib --release --locked --offline services::analysis::tests::live_model_workflow -- --exact --ignored --nocapture
} finally {
  Remove-Item Env:BILI_LIVE_MODEL_TEST
}
```

## 本地性能

使用独立临时 SQLite 文件。第一组有 100 个视频、100 万条评论、20 万个讨论、10 万名用户。第二组同样有 100 万条评论，单个 UID 含 10 万条发言。测量后台查询至返回的时间，不包含界面绘制、图片加载或 B 站请求。单次结果受缓存和其他系统负载影响。

| 场景 | 耗时 |
| --- | ---: |
| 百万条评论首屏，含样本索引 | 930 毫秒 |
| 评论第二页、末页 | 各 1 毫秒 |
| 修改点赞后重新读取 | 946 毫秒 |
| 关键词首次查询、再次查询 | 310、4 毫秒 |
| 用户目录首屏、第二页、末页 | 1330、1、7 毫秒 |
| 单 UID 十万条发言首屏、第二页、末页 | 275、1、1 毫秒 |
| 个人互动统计首次、缓存命中 | 736、1 毫秒 |
| 个人发言按赞排序、正文搜索、限定视频 | 211、279、154 毫秒 |

前两组测试进程的工作集峰值分别约 72.1 MiB、18.2 MiB，含生成数据，不含桌面程序或 WebView2。另用 40 万条合成评论建立分类任务，耗时约 1.11 秒，初次汇总约 745 毫秒。该测试没有向模型发送 40 万条评论。

另建一份百万行数据库验证全量统计，耗时 1139 毫秒。重复写入单个视频的 1 万条记录耗时 112 毫秒，新增 0 条，完整性检查通过。10 万条分类任务保存一批后重新打开并读取下一批约 3.2 毫秒，汇总图表约 330 毫秒。40 万条评论本地扫描命中 400 个模拟提及候选，约 31 毫秒，重复扫描没有新增。该结果只适用于本地文字匹配，未验证站内真实提及通知。

## 复核命令

常规流程见 [AGENTS.md](../AGENTS.md)。下列测试分别执行，避免同时生成多个百万行数据库。

```powershell
node tests/architecture.cjs v0.2.0
cargo test -p bili-backend --release --locked --offline million_comments -- --ignored --nocapture
cargo test -p bili-backend --release --locked --offline v2_mention_volume -- --ignored --nocapture
$env:V23_ROWS = '100000'
cargo test -p bili-backend --release --locked --offline v2_restore_volume -- --ignored --nocapture
cargo test -p bili-backend --release --locked --offline million_paged -- --ignored --nocapture
cargo test -p bili-backend --release --locked --offline prolific_author -- --ignored --nocapture
cargo test -p bili-backend --release --locked --offline v2_sentiment_volume -- --ignored --nocapture
```

本地分发文件为 `bili-comments-v0.2.0.exe` 和同名附加 `.sha256` 的校验文件。公开发布时需独立核对标签、CI 构建及下载产物的 SHA-256。
