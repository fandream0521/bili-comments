# 桌面程序架构

项目在 Windows 上构建为一个 EXE。Cargo 工作区把桌面程序和本地后端分成两个包，前端调用链接到同一进程的 Rust 库，无需额外服务、端口或本地 HTTP 通信。保留原来的 SQLite 表和用户数据目录。

## 代码入口

| 职责 | 文件 | 边界 |
|---|---|---|
| 桌面启动和资源 | [frontend/src/main.rs](../frontend/src/main.rs)、[frontend/assets](../frontend/assets) | 初始化外观、图标和 CPUI 窗口 |
| 窗口状态和路由 | [ui.rs](../frontend/src/ui.rs)、[navigation.rs](../frontend/src/ui/navigation.rs) | 管理页面、筛选、历史、滚动位置和当前勾选 |
| 任务轮询和账号切换 | [lifecycle.rs](../frontend/src/ui/lifecycle.rs) | 在页面绘制前接收消息，统一丢弃旧身份的工作区和在途结果 |
| 业务模型 | [domain.rs](../backend/src/domain.rs)、[calendar.rs](../backend/src/calendar.rs) | 评论、作者、视频、日期和统计区间。日期以北京时间为准 |
| 业务流程 | [services](../backend/src/services) | 评论查询、用户筛选、统计、知识导入、审核、草稿校验、分类和存储目录 |
| 数据持久化 | [store.rs](../backend/src/store.rs)、[store](../backend/src/store) | 封装连接、SQL、事务、版本、权限、索引与备份 |
| 外部数据 | [media.rs](../backend/src/media.rs)、[materials](../backend/src/materials.rs)、[quests.rs](../backend/src/knowledge/quests.rs)、[capture.rs](../backend/src/capture.rs) | 负责协议、下载、解析、限制和格式校验。图片传给窗口时是缩略图像素 |
| 回复 | [reply](../backend/src/reply)、[replies.rs](../frontend/src/ui/replies.rs) | [原生编辑器](../frontend/src/ui/replies/composer.rs) 负责预览和确认。[人工提交服务](../backend/src/services/publishing.rs) 在账号自己的 WebView2 中访问站内接口。只读检查与一次性确认分离，写入前通过 SQLite 事务占用目标，超时或中断保留占用。自动调度仍只使用演练库 |

## 知识库检索

[检索服务](../backend/src/services/knowledge/search.rs) 复用只读 Worker。每次手动检索在同一 SQLite 快照里读取已审核词表和全文候选。[数据层](../backend/src/store/knowledge/retrieval.rs) 在每路查询限制结果数之前校验身份、共享、已生效版本、视频、章节与过期时间。词表扩展只读本账号已启用的纯文本「检索词表」。精确检索和历史引用仍保留原有资料访问方式。

混合模式融合精确词组、短词、同义词三路 FTS5 排名，每路最多 80 条。按账号、资料、版本和片段号归并，优先完整匹配，再结合加权倒数排名和正文命中数排序。重复片段折叠在展示层，不合并授权或改写引用。新增查询、离开页面、审核或切换身份会丢弃过时任务。[界面](../frontend/src/ui/knowledge/lookup.rs) 从结果中选择原始片段，使用时继续逐条验证引用。

运行 `cargo test --release --offline --locked -p bili-backend services::knowledge::search -- --nocapture` 可比较 10 份合成资料的 50 个固定问题。该测试覆盖格式、权限、排序及词表扩展，不代表真实站点或大型知识库效果。

[语义检索](../backend/src/services/knowledge/search/semantic.rs) 从当前身份可读的已审核片段统计总数，按 `kb_chunks.rowid` 分页，每次最多 128 行。推理期间不持有评论库事务。每页保留最佳候选，优先保留不同正文。返回前在新快照核对每条命中的原文、权限和版本。切换账号会停止旧任务并释放内存。

[本机向量缓存](../backend/src/store/vectors.rs) 使用独立 SQLite 文件。SHA-256 键包含模型及切分版本、查询身份、资料所属身份、标题、说话人和正文。更换权重、分词或分段方式时需同步更新键版本。每个键保存一组 512 维小端浮点向量，读取时验证摘要和维度，损坏的记录会重新计算。每页独立提交。可见性始终由评论库授权决定。缓存不进入评论库备份。对于超过 4,096 个片段的查询只按页加载，不常驻整库向量。

融合模式合并两路各至多 80 条的候选。对来源、文档、版本和片段编号相同的结果累加 `权重 / (5 + 从零开始的排名)`。语义权重为 1.2，关键词权重为 1，最后再次折叠重复正文。

[编码器](../backend/src/services/knowledge/search/bge.rs) 专用于 BGE-small-zh-v1.5 中文权重，使用 ndarray 在 CPU 上执行四层 Transformer，取归一化的首位向量。中文按字符处理，ASCII 字母和数字按 WordPiece 切分。其他语言的分词未做完整兼容性验证。正文按 420 字切分，相邻部分重叠 40 字，添加最多 48 字的标题和 32 字的说话人或小节。取各段最高余弦相似度，保留至少 0.30 的候选，再折叠重复并取最多 80 条。详见[评测说明](semantic-search.md)。

## 知识库问答

[问答服务](../backend/src/services/knowledge/qa.rs) 复用现有检索及模型连接。查询使用空 BV。候选与上轮引用在同一读事务里复核当前版本、身份、共享和有效期，保留未授权模型处理的本机阅读结果。数据层复用节点查询，问答只要求模型授权，公开草稿仍要求公开引用和模型授权同时生效。

[自动选材](../backend/src/services/knowledge/qa/selection.rs) 读取检索结果的正文命中词数、同义词命中状态及本机向量相似度，不解析界面文案。前端在输入停顿 650 毫秒后启动一次可取消查询。每次收到当前查询结果时才应用默认勾选，手动改选后重绘不会覆盖。输入、检索模式及范围发生变化时旧选材和预览失效。

选材保留当前检索排序。只考虑允许模型处理的片段，过滤个人词表和重复正文，按资料所属账号及文档标识限制同一来源最多两条。只从上轮补入的引用没有本轮命中信号。推荐与发送预览用同一序列化函数核算 64 KiB 输入上限。具体阈值与样本评测见[检索评测](semantic-search.md)。

[问答页](../frontend/src/ui/knowledge/qa.rs) 将选材、预览、等待与原文定位分为互斥状态。每次预览固定目标和待发 JSON。确认时消耗预览，重新验证原文及授权，随后才取模型密钥。只发送上一问、本轮问题和所选片段的编号、标题、章节、说话人、选项标记及正文。响应返回后再核对权限，每条结论须指向有效编号并引用该条正文中的连续文本。只校验引文存在性，无法校验推论真伪。

运行 `cargo test -p bili-backend --release --locked --offline services::knowledge::qa` 可用内存库和本机模拟接口检验预览一致性、越权、版本变化及引文异常。桌面状态测试覆盖切页取消和切换账号。无需模型密钥，不写入对话表。

## 知识库版本历史

[历史服务](../backend/src/services/knowledge/history.rs) 根据当前账号和资料标识读取版本号、保存时间，选择后才读取该版正文。对比结果保存片段下标，前端滚动和分页不重复计算差异。剧情按节点号匹配。普通资料用相同内容的出现次序配对，再取递增子序列作为对齐位置，避免构造二维比较表。

[恢复事务](../backend/src/store/knowledge/versions.rs) 在写入前核对最新版本、已审核版本与预览内容。沿用导入路径追加正文、来源和最新版本指针，不修改已审核版本、授权或检索索引。继续使用已有知识库表与备份流程。

## 新功能放在哪里

页面只需读写一项已有数据时，可以调用后端公开的 Store 方法。涉及多个数据源、跨表约束、网络请求或多步处理时，将流程放在 backend/src/services。后端接收普通 Rust 值并返回数据、错误或任务。前端负责用户确认、展示文案和刷新。数据库连接和网络客户端留在后端。

以统计页为例，前端提交视频、天数和日期组成的 Scope。后端在独立只读连接的同一事务中查询图表和用户排行。前端一次只等待一份结果，筛选条件已变时丢弃旧结果。内存库使用同步读取，避免新连接指向另一个空库。

## 任务和数据一致性

- 知识导入在后台顺序读取，单批 20 项。每批绑定发起账号，提交后才通知工作线程读取下一批。停止时已提交的批次保留。剩余勾选只在本次运行的当前账号内保留。
- 批量审核使用独立的可写连接。所有选中版本在同一事务中校验并建立索引，取消或者出错时一起回滚。导入和审核使用不同的提交边界。
- 分类任务按批写入，暂停在当前批完成后生效。起草前核对账号、角色、评论上下文和引用权限，接收结果时再次校验。关闭页面不等于停止已经发出的网络请求。
- 旧版采集、搜索和登录保留原有 WebView2 线程模型。后端仍使用 Windows 原生接口。界面没有直接依赖 WebView2、HTTP 或 SQLite。
- 新增可能影响本地数据的任务时，在 lifecycle.rs 同时考虑任务轮询、身份切换和数据维护互斥，并为切换中的迟到结果补充测试。

### 采集质量与补采队列

[采集质量界面](../frontend/src/ui/audit/coverage.rs) 保留当前筛选、页码和跨页勾选。后端 [coverage 服务](../backend/src/services/coverage.rs) 区分统计差额和当前身份的楼层缺口，提交时在同一 SQLite 事务内复查资格并写入队列。列表和提交使用相同规则。此操作不创建采集任务，不更新同步时间或重置断点。手动启动时沿用原有队列、访问暂停和额度检查。

### 评论分页、导出与增量查重

- [分页服务](../backend/src/services/comments/pager.rs) 为每个窗口复用一个只读查询线程。筛选、排序或翻页会更新请求序号，丢弃旧任务，并通过 SQLite 进度回调中断旧 SQL。切换账号时释放原查询器，内存测试库直接读取。
- [数据访问](../backend/src/store/paging.rs) 在短事务里读取匹配行的分组、排序字段和行号。每个讨论用 BV 与根评论 ID 区分。没有匹配主楼时以最早的匹配回复排序。缓存只在同一只读连接、相同条件和相同 SQLite data_version 下复用，不跨页持有事务。翻页读取整组匹配记录，同时保留最新 100 条的行号，另用固定容量的最小堆维护按获赞数、行号排列的前 100 条。只加载当前抽样方案的候选记录。
- 全库排序仍需要扫描匹配的元数据，内存随讨论数与匹配行数增长。单楼极大时该楼的所有匹配回复仍会读入内存。CSV 导出任务独立查询，写入临时文件，成功后改名。
- [采集进度](../backend/src/capture/progress.rs) 在采集线程用只读连接检查当前页的已有 ID，内存集合保留本轮已接纳但可能尚未写入的数据。断点、完整复查、额度和访问暂停规则继续由原有模块控制。

## 验证

在项目根目录执行以下命令。离线构建要求依赖已经缓存。

```powershell
cargo fmt --all --check
cargo check -p bili-backend --all-targets --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --release --locked --offline
node tests/architecture.cjs
node tests/read-media.cjs
cargo build -p bili-comments --release --locked --offline
```

常规测试使用内存库、临时文件、模拟服务和离屏渲染。需要联网、指定样本或大规模数据的测试保留单独的运行入口。`cargo --offline` 仅限制 Cargo 解析依赖时的联网行为。

历史开发计划引用的 src/ui 现位于 frontend/src/ui，原 src 下的业务模块位于 backend/src。新文件位置以本页和实际源码为准。

### 用户、搜索和采集管理

- [查询工作线程](../backend/src/services/tasks.rs) 供评论与用户分页分别使用。文件库各自保持独立的只读连接，后续请求通过代号和 SQLite 进度回调中断旧查询。数据版本变化时丢弃结果，查询之间不持有事务。
- [用户目录](../backend/src/store/directory.rs) 按视频和日期范围建立连接私有的临时聚合表，按默认顺序插入。可复用的汇总表保存各分类人数，其他排序按所选字段、总数、最后发言和数字 UID 确定顺序。每次只返回一页。昵称在建表时做 Unicode 小写转换。
- [个人发言查询](../backend/src/services/users/history.rs) 使用与用户目录分开的工作线程。按 UID、日期和数据库版本缓存个人汇总。视频、关键词或排序改变时，在连接私有的临时表按排序写入行号，页内只关联最多 30 条正文与媒体。打开互动视图后才统计全范围月份和直接回复对象。示例保存 BV、评论 ID 和主楼 ID，不依赖当前页下标。
- [个人导出](../backend/src/store/history.rs) 在独立快照中按同一条件重建发言顺序，和评论导出共用逐行 CSV 写入方法。切换账号或离开详情会请求取消，不将旧结果交给新用户。
- [评论查询](../backend/src/services/comments/pager.rs) 按完整筛选范围缓存至多八份排序索引。更换条件后仅保留最多 4096 条匹配行的小结果集。计数按视频和日期复用，标题和 BV 通过视频表判断，正文保留区分大小写的子串匹配。
- [定时设置](../backend/src/store/schedule.rs) 使用已有 preferences 表，按身份隔离。桌面端按单调时钟检查，触发前复核身份、设置、队列、完整复查断点和访问限制。通过原有 Batch 执行，增量方式仅对本轮预算生效。统计依据 task_history 与 snapshots，排除正在执行的临时暂停记录。
- [空间管理](../backend/src/services/storage.rs) 仅统计应用使用的文件及相关目录直接包含的文件。压缩独立打开既有 SQLite 文件，在 VACUUM 前后执行完整性检查。前端在作业运行期间显示独立进度界面，完成后刷新评论和用户视图。

## 评论分析与报告

- [分析面板](../frontend/src/ui/analysis.rs) 管理配置、样本预览、任务、结果和历史记录。预览固定筛选范围和样本，模型或筛选变化后重新确认。勾选顺序和显示编号与请求一致。身份切换丢弃待返回的结果、预览和进程内模型配置。
- [模型服务](../backend/src/services/analysis.rs) 解析单次调用的配置。DeepSeek 环境配置限定固定地址，手动接口只使用手工填写的密钥。[请求与引用](../backend/src/ai.rs) 限制重定向、超时和响应大小。分析、倾向分类、知识草稿分别构造请求并确认。
- [报告存储](../backend/src/store/reports.rs) 按身份和 ID 查询。每份报告保存经过处理的样本文字及定位字段，重新定位前核对当前记录。历史搜索在后台只读连接分页。身份隔离是应用内筛选，本机 SQLite 文件和备份未加密。
- 默认恢复仅替换评论相关表，扩展恢复仅在备份有兼容报告表时替换报告。按 BV 或 UID 清理时，在同一事务内删除包含匹配样本的报告。UID 清理通过当前库的评论映射作者，无法关联已从库中消失的作者。备份和导出仍须单独管理。
