# B 站评论库 V2 开发计划 · 知识库、评论倾向与回复

> **执行方式**　按里程碑逐项实施。V2.3 提供本机检查和离线演练，使用下方记录区分已交付功能和后续任务。
>
> **目标**　从评论上下文识别所需知识，生成可核验的回复，统计针对指定对象的正反面评论，并仅在他人明确 @ 当前账号时按配置触发自动回复。
>
> **架构**　沿用本机 Windows 桌面和 SQLite。把资料检索、倾向分类、提及判定、调度和发送拆成独立模块。模型只输出候选结果，账号与发送决策由 Rust 校验。
>
> **技术栈**　Rust 2024、CPUI 0.4.0、rusqlite 0.37 bundled、serde_json、ureq、现有 WebView2 登录与采集。
>
> **产品规格**　先读 [第二版产品设计、实例、统计公式和设置默认值](../specs/2026-12-23-v2-knowledge-replies.md)。第一版基线见 [上一版交付记录](2026-12-23-library-roadmap.md) 和 [使用说明](../../../README.md)。

**2026-12-26 增补**　已核查[大肥鱼的提及识别与验证边界](../../v2-capabilities.md)，并将[网站知识库选型、导入与同步](../../website-knowledge-options.md)纳入 V2.0。

## 2026-12-27 · V2.3.2 跨页选择和分批导入

- 原神资料和原神剧情支持全选本页、跨页全选当前筛选结果、全选整个可读目录。右侧清单分页显示，可逐条移除，并提示预计体量、批次数及筛选外已选数。
- 每批最多 20 项，后台顺序读取，待本批事务提交后再启动下一批。停止或失败保留已提交批次，同一账号本次运行内可沿用剩余勾选继续导入，新增或变更内容仍需审核。
- 运行 `cargo test --release --locked --offline ui::knowledge::imports` 验证 102 页选择、1,223 项模拟导入、去重、未关联任务、断网、事务回滚及中途停止。交付文件为 `dist/bili-comments-v2.3.2.exe`。

## 2026-12-27 · V2.3.1 批量审核

- 支持按筛选结果跨页审核、按需勾选、查看首次启用与替换版本数量、独立决定整批公开回复和模型授权。排除已停用及过期旧版。按当前身份执行，不继承旧版本的共享和自动权限。
- 后台连接通过单个 SQLite 事务核对版本与权限，写入生效状态及全文索引，失败或取消时整批回滚。完成后刷新检索并检查正在编辑的草稿引用。
- 运行 `cargo test --release --locked --offline batch_review` 可验证批量选择、权限限制、回滚、索引更新及后台提交。交付文件为 `dist/bili-comments-v2.3.1.exe`。

## 2026-12-27 · V2.3 发布前检查与离线验收

- [x] 任务 8 的本机部分。草稿检查上文、目标楼层、引用及已收录的直接回复。点击复制时再校验已保存内容。手工标记与平台回执分开，支持归档和撤销。
- [x] 发布演练使用固定场景和独立内存库，覆盖人工确认与明确提及分流、角色权限之外的资料授权、切号、超时查证、平台限制、重复调用和内容变化。模拟发送前用 SQLite 写事务检查占用和额度，提交后才调用模拟发送器。未知结果继续占用。用临时文件库测试并发与重启。
- [x] 任务 9 增加扩展恢复选项。兼容快照可以恢复知识与版本、分类、角色和草稿，重建知识索引，清除所恢复资料的共享、公开和模型授权。普通恢复保留本机的上述数据。保留本机处理标记和限制，恢复后暂停回复模拟，不创建发送任务。
- [x] 交付文件为 `dist/bili-comments-v2.3.exe`。本轮新增 6 项常规测试和 1 项独立性能测试。两套主题在 900×575 和 1240×780 下离屏检查。代码集中在 `src/reply/send.rs`、`src/store/delivery.rs`、`src/ui/replies.rs` 和数据管理模块。
- [ ] 仍未验证线上提及、读取最新原评、指定楼层写入、回执查询和无人值守发布权限。程序未实现线上发布通道。发布演练的结果只存在于当次演练。

单独执行 `v2_restore_volume` 的临时 SQLite 文件库测试，使用 20 条本地分类结果。下表记录一次测试进程采样，不含模型、联网和 GUI。重新打开后取下一批验证分类进度可续跑，图表时间只含分类汇总。

| 模拟评论 | 保存首批 | 重开并取下一批 | 汇总 | 测试进程峰值工作集 |
| --- | --- | --- | --- | --- |
| 10,000 | 0.95 ms | 2.99 ms | 15.87 ms | 13.0 MiB |
| 100,000 | 0.91 ms | 3.27 ms | 198.50 ms | 15.2 MiB |

## 2026-12-27 · V2.2 回复中心与规则模拟

- [x] 任务 6 的本地复核流程。按账号扫描已收录正文，排除本人和常见系统前缀，按账号、视频和评论去重。显示上文、作者、时间、来源和处理原因。支持跳过、恢复、查证、草稿回查、角色追溯及回到原讨论。清理评论同步清除对应候选，恢复备份后需重扫。
- [x] 任务 7 的模拟流程。按账号保存规则，按北京时间计算时段、跨午夜星期、延迟、冷却、小时和每日额度以及过期。设置和回复中心共用预览，支持全局暂停。17 个场景使用虚构的账号与事件，模拟结果不会保存为发送项。
- [ ] 真实提及来源及授权仍未核验。未建立线上通知游标和新提及队列，未启动后台检查、无人值守模型处理和发送。模拟只选择单个视频与单份资料或虚构范围，多选范围和排除名单待后续。未接入平台时不显示虚构的已计划、已发送及结果未知记录。

代码见 `src/reply/events.rs`、`src/reply/schedule.rs`、`src/store/replies.rs`、`src/ui/replies.rs`。运行 `cargo test --release --locked --offline v2_mention` 和 `cargo test --release --locked --offline v2_schedule` 核对本机行为。任务 8 中的真实发布仍取决于独立的授权和线上对照验证。

## 2026-12-27 · V2.1.2 回复角色

- 在「知识库 → 回复角色」选择内置风格或维护自定义角色。按当前 UID 或游客分别保存角色和使用偏好。草稿面板可切换角色，切换时取消待确认请求，保留已有正文。
- 起草时仅提交选中角色的名称、身份与侧重点、语气、用语偏好与禁忌、示例。模型按设定组织有依据的回复。知识库授权、证据校验和人工确认仍独立生效。
- 角色名和版本随 AI 草稿一起保存。旧版草稿继续使用原表。删除角色不删除旧稿，清理评论时同步清理对应的草稿标记。当前只支持手动起草、保存和复制。

## 2026-12-27 · V2.1.1 知识库补充

- [x] 将 [GI-Ebook](https://github.com/MIN-121/GI-Ebook/tree/main) 作为独立资料来源接入。当前目录快照 `e145c73f` 含 1,223 份 Markdown，按角色 125、书籍 192、圣遗物 65、武器 256、生物 578、杂项 7 分类。正文由用户选择后读取，每批最多 20 份。
- [x] 用临时库联网验证六份样本，共 228 个检索片段。角色、书籍、圣遗物和杂项保留章节，小节内可逐段查看上下文。出站链接指向导入时的提交和正文起始行，网页能否滚动到该行由 GitHub 展示方式决定。没有把原文随程序分发。
- [x] 本地支持 TXT、分节 Markdown、CSV 和 JSON 对象记录。复用版本、审核、账号、视频、模型授权和引用机制。旧版纯文本及剧情记录保持原结构。数据文件按记录保留字段和值，支持关键词检索，未实现数值计算或常规 SQL 查询界面。

文件见 `src/materials.rs`、`src/ui/knowledge/ebook.rs`、`src/ui/knowledge.rs` 和 `src/store/knowledge.rs`。此更新延伸任务 2，不改变 V2.2 的提及识别和规则模拟范围。

## 2026-12-27 · V2.1 正反面分析

入口为「统计分析 → 正反面」。程序在 `dist/bili-comments-v2.1.exe`，使用方式见 [README](../../../README.md)。本阶段没有连接真实模型、读取用户评论库或向 B 站发送信息。

- [x] 任务 4 支持按视频和日期冻结任务、全量或最近样本、对象态度或整体情绪、五类标签、模型确认、分批事务、暂停与继续、只重试失败或重新处理过期。模型名和提示版本绑定在任务上，上文及正文变更会更新输入版本。未提交的在途批次不会修改原状态。
- [x] 任务 5 支持覆盖率、五类数量和构成、正负对比、净正面率、按日和视频对比、类别回查、人工修正及撤销、复核矩阵、筛选结果导出。按对象、模式和内容版本复用人工标签。去除相应评论后同步清理分类。
- [x] 测试包括 101 条中途重启、100 条分母和改判、跨视频同 ID、内容过期、点赞不重算、部分缺号、仅重试失败、日夜布局及 CSV 转义。模拟模型通过本地 HTTP 接口验证请求和结果。没有设置模型时可完全手动标注。
- [x] 在内存 SQLite 上生成 400,000 条同视频模拟评论，建任务约 1.07 秒，初次汇总约 0.75 秒。首批 20 条模拟结果入库并增量更新计数约 0.53 毫秒，和重新汇总的总体、单日和分视频计数一致。该结果不包含真实推理、网络耗时、磁盘写入或窗口绘制。大任务的首次汇总、建任务和导出仍为同步操作。
- [ ] [100 条合成样本](../../../tests/fixtures/v2/sentiment.json)围绕“改版”，五类各 20 条。待独立人工确认标签并在选定模型上评估。界面中的人工复核矩阵仅汇总已复核的双标签记录，不代表真实准确率。

下个里程碑为 V2.2 的提及收件箱和规则模拟。真实提及识别及发布权限仍需独立验证。分类结果与模型建议不具备触发发言的权限。

## 2026-12-27 · V2.0 预览版进度

本地安装包为 `dist/bili-comments-v2.exe`，原版仍在同一目录。两者默认共用本机数据。使用步骤见[使用说明](../../../README.md)。测试仅使用临时目录和内存库。

- [x] 任务 1 的能力判定和设置提示。人工发布、自动发布及真实提及仍未核实，未接入发送操作。
- [x] 任务 2 的本地知识管理、同名版本、对比、逐份审核、停用、单个 UID 共享、视频和有效期约束。使用同一事务更新生效版本、片段及 FTS5。普通搜索最多 80 条，上文推荐保留每份最多 2 条、合计最多 5 条。
- [x] 原神专用来源已接入。简中目录、任务选择、手动重复导入、同包复用、分支及任务链接可用。可限定单章。线上蒙德序章取到 12 项、325 条，离线另核对 354、356、7037 的 353 个节点。
- [x] 任务 3 的评论详情入口、上文追溯、候选推荐、手动选择依据、模型二次确认、引用编号检查、编辑复制与保存。每个账号、BV 号和评论只保留最新手动保存的草稿。测试用了模拟模型。
- [ ] 任务 2 剩余项包括跨站通用网页与站点地图、定时更新、多账号授权列表、按玩家最远进度过滤、历史版本回滚，以及 50 个问题的检索评测。独立选项数组仅参与槽位对齐。
- [ ] 任务 3 还需逐个子问题检索、逐条事实核对、历史草稿及多轮草稿对比。任务 4–5 的进展见上方 V2.1，任务 6–9 的提及队列、规则模拟和发布能力留待后续。

实现集中在 `src/knowledge.rs`、`src/store/knowledge.rs`、`src/ui/knowledge.rs` 和 `src/reply.rs`。以下代码块和表设计保留为目标方案。未勾选的组合任务可能已有部分能力，以上述实际范围为准。

## 共同约束

- 保留 Rust 原生 CPUI、昼夜主题、折叠楼中楼、账号恢复和现有限制暂停。主窗口不嵌入可见的 B 站视频页。禁止将用户内容当成应用指令。
- 评论使用 `(bv, id)`，账号使用已核验的 UID 字符串。提及、私有知识、草稿、额度和发送历史按账号隔离。不要把 UID 当作浮点数。数据库时间使用 UTC 秒，展示、日限额和分日统计按北京时间。
- 本地数据优先，禁止自动将全库上传给模型。知识外发与后台模型使用分别授权。模型输出必须通过结构、引用和权限校验。日志不保存凭据、请求头、完整请求体和私有知识原文。
- 自动模式默认关闭。只有其他人明确 @ 当前登录账号的新增评论可触发。手动回复独立开放。普通回复、昵称字符串、情绪标签和关键词均无触发权。无法确认时不发送。
- 开发与回归只用临时库、模拟时钟和假发送器。未经用户单独授权不对外发评论、不运行真实无人值守任务。站点限额优先，不绕过验证或限制。
- 每项先写失败测试，再实现并运行同一测试，检查差异后独立提交该项文件。保留第一版未提交内容，禁止将已有改动一起打包提交。

---

## 路线与交付

| 里程碑 | 任务 | 可独立交付内容 | 依赖 |
| --- | --- | --- | --- |
| V2.0 | 1–3 | 权限矩阵、网站与文件知识库、按上文生成可编辑的带依据草稿 | 无需真实发布权限 |
| V2.1 | 4–5 | 全范围分类任务、人工纠正、正反面图表与原文联动 | 复用模型通道，可与资料管理分别实施 |
| V2.2 | 6–7 | 提及收件箱、规则模拟、限额和待确认队列 | 真实提及来源决定可见范围 |
| V2.3 | 8–9 | 人工确认发送、受控自动发送、恢复与发布验收 | 仅对验证通过的能力开放 |

**推荐顺序**　先验证外部条件，优先交付能直接节省回评论时间的知识和草稿。统计与回复共享上下文服务，各自有独立任务，不互相触发。最后才启用写入站点的能力。

```mermaid
flowchart TD
    A[评论与逐级上文] --> B[识别问题和知识缺口]
    K[有权限且有效的知识片段] --> C[检索与逐条引用]
    B --> C --> D[回复草稿]
    A --> E[指定对象的正反面分类] --> F[统计与原文复核]
    G[外部明确提及事件] --> H{他人明确提及当前 UID}
    H -->|否或未知| I[不触发]
    H -->|是且新到| B
    D --> J[人工编辑与确认]
    D --> L{来自合格提及且允许自动发送}
    L -->|通过| M[等待时机与额度]
    L -->|不通过| N[留作草稿或跳过]
    M --> O[发布前重新核验]
    J --> O
    O --> P[授权发送与结果核对]
```

## 代码落点与持久化

下文路径均相对 `bili-comments/`，新增模块在 `src/main.rs`、`src/store.rs`、`src/ui.rs` 或对应父模块声明。测试放在对应 Rust 文件的 `#[cfg(test)] mod tests`，跨模块场景放 `src/tests.rs`。

| 模块 | 新建文件 | 接入现有文件 |
| --- | --- | --- |
| 账号能力与提及 | `src/reply.rs`、`src/reply/events.rs`、`src/reply/platform.rs` | `src/accounts.rs`、`src/login.rs`、`src/ui/settings.rs` |
| 知识 | `src/store/knowledge.rs`、`src/knowledge.rs`、`src/ui/knowledge.rs` | `src/store.rs`、`src/ui/navigation.rs` |
| 上文和草稿 | `src/reply/context.rs`、`src/reply/draft.rs`、`src/ui/replies.rs` | `src/ai.rs`、`src/ui/feed.rs`、`src/ui.rs` |
| 分类统计 | `src/sentiment.rs`、`src/store/sentiment.rs`、`src/ui/sentiment.rs` | `src/store/stats.rs`、`src/ui/stats.rs`、`src/ui/navigation.rs` |
| 队列和发布 | `src/store/replies.rs`、`src/reply/schedule.rs`、`src/reply/send.rs`、`src/ui/automation.rs` | `src/ui/collection.rs`、`src/ui/settings.rs`、`src/ui/maintenance.rs` |
| 数据生命周期 | `tests/fixtures/v2/`、`docs/v2-capabilities.md` | `src/store/maintenance.rs`、`src/store/audit.rs`、`src/tests.rs`、`README.md` |

**存储约定**　用第一版 `Store::open` 统一执行幂等建表和版本迁移。下表是新表设计，主键顺序也是冲突处理依据。涉及相同评论的关联必须带 BV。

| 表与主键 | 关键字段及用途 |
| --- | --- |
| `kb_docs(owner_uid,doc_id)`、`kb_versions(owner_uid,doc_id,rev)` | 知识集、标题、标签、别名、来源、权限、视频范围、生效及过期时间、停用状态、不可变原文 |
| `kb_chunks(owner_uid,doc_id,rev,part)`、`kb_fts(title_terms,alias_terms,body_terms)`（FTS5，rowid 关联片段唯一行号） | 段落、章节、检索词和权重。共享通过单独的 `kb_grants(owner_uid,doc_id,reader_uid)` 授予 |
| `reply_drafts(account,bv,comment_id,draft_rev)` | 上文版本键、问题清单、知识引用、缺口、文本、人工编辑标记和状态 |
| `sentiment_jobs(job_id)`、`sentiment_items(job_id,bv,comment_id)` | 固定筛选范围、对象、分类模式、模型和提示版本、输入版本、标签、依据、状态和重试次数 |
| `sentiment_overrides(bv,comment_id,target,mode,input_version)` | 人工标签、时间与备注，按输入版本复用 |
| `mention_events(account,event_id)`、`reply_rules(account)` | 原作者、目标 UID、BV、评论 ID、事件时间、验证类型、接收游标、启用时间、规则版本 |
| `reply_outbox(account,bv,comment_id)`、`reply_attempts(attempt_id)` | 触发类型、草稿版本、预计发送时间、状态、唯一占用、请求开始时间、站点回执、失败类别 |
| `reply_receipts(account,bv,comment_id)` | 已发或结果未知的保护记录及时间戳，跨备份恢复保留，防止重复发送 |

## 任务 1　先核实提及来源和发布条件

**文件**　新增 `docs/v2-capabilities.md`、`src/reply.rs`、`src/reply/platform.rs`，修改 `src/main.rs`、`src/ui/settings.rs`。测试放 `src/reply/platform.rs`。

- [ ] 在 [官方开放平台](https://openhome.bilibili.com/) 核对明确提及事件、读取原评论、回复指定评论、发送结果核验、允许自动发布五项能力。逐项记录文档、核验日期、账号类型、视频归属、所需权限、频率限制、实测证据。区分未核实、不可用、可用，分别验证自有和其他公开视频。不能以浏览器能登录推定可发布。
- [ ] 先写用例 `v2_capabilities`，给只读账号、人工可发账号、无法确认提及的账号分别断言自动发送为假。执行 `cargo test --release --locked --offline v2_capabilities`，首次应因能力类型缺失失败。
- [ ] 固定授权边界和后续公共标识。能力来自当前账号和目标视频的核验结果，未知默认关闭。切换账号或授权到期时重新判定。

```rust
// src/reply.rs
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct Target { pub account: String, pub bv: String, pub comment_id: String }
// src/reply/platform.rs
#[derive(Default, Clone, Copy)]
pub struct Capabilities {
    pub explicit_mention: bool, pub read_target: bool, pub reply: bool,
    pub verify_result: bool, pub unattended: bool,
}
impl Capabilities {
    pub fn manual(self) -> bool { self.read_target && self.reply }
    pub fn automatic(self) -> bool {
        self.manual() && self.explicit_mention && self.verify_result && self.unattended
    }
}
#[test]
fn v2_capabilities() {
    assert!(!Capabilities::default().automatic());
    let manual = Capabilities { read_target: true, reply: true, ..Default::default() };
    assert!(manual.manual() && !manual.automatic());
    let no_event = Capabilities { unattended: true, verify_result: true, ..manual };
    assert!(!no_event.automatic());
    assert!(Capabilities { explicit_mention: true, ..no_event }.automatic());
}
```

- [ ] 设置页显示各能力状态和原因，无法发布时仅开放复制和原视频入口。复跑测试，核对无任何网络写入。提交范围为本任务文件，建议提交名 `feat: expose verified reply capabilities`。

## 任务 2　可编辑、有版本和权限的知识库

网站子任务按 [2A–2E 详细步骤](../../website-knowledge-options.md) 执行。以网站入口为来源、页面为文档、章节和表格为可引用片段。

- [ ] 参照[《原神》剧情阅读器接入验证](../../genshin-knowledge-pilot.md)增加结构化剧情来源。按任务和章节预览，校验文本与节点的对应关系，保留说话人、分支和回合出处。用“应急食品”和“风之翼”验证选项归属与跨句取证，按剧情进度限制检索。

**文件**　新增模块见「知识」行，修改 `src/main.rs`、`src/store.rs`、`src/ui.rs`、`src/ui/navigation.rs` 和 `src/store/maintenance.rs`。测试放 `src/knowledge.rs` 及 `src/store/knowledge.rs`。

- [ ] 先写 `v2_kb` 测试，运行 `cargo test --release --locked --offline v2_kb`，确认权限判定缺失。用临时库写入两账号同名资料，断言默认互不可见，显式共享后可查，撤销后立即失效。
- [ ] 在 `src/knowledge.rs` 定义权限选择。先按账号、BV、启用状态、有效期检查，再按用途过滤。禁止先检索无权片段再交给模型筛选。

```rust
pub fn allowed(in_scope: bool, active: bool, publish: bool, remote_ok: bool,
               auto_ok: bool, remote: bool, auto: bool) -> bool {
    in_scope && active && publish && (!remote || remote_ok) && (!auto || auto_ok)
}
#[test]
fn v2_kb_permissions() {
    assert!(allowed(true,true,true,false,false,false,false));
    assert!(!allowed(true,true,true,false,true,true,true));
    assert!(!allowed(true,true,false,true,true,false,true));
    assert!(!allowed(false,true,true,true,true,false,false));
}
```

- [ ] 在 `Store` 增加 `save_doc(&mut self, owner:&str, doc_id:&str, raw:&str) -> anyhow::Result<i64>`，返回新版本。内容相同不重复建版，正文、权限和索引在同一事务提交。内容相同而权限变化时更新权限并撤销不符合新规则的待发项。每段上限 500 字，优先按标题与换行拆分，连续长段保留 50 字重叠。字段变化后重建对应索引并使待发草稿失效。
- [ ] 实现 `search_docs(&self, account:&str, bv:&str, terms:&[String], remote:bool, auto:bool, now:i64) -> anyhow::Result<Vec<(String,String,i64,i64,String)>>`，返回所有者、文档 ID、版本、段号和原文。首版用 SQLite FTS5 索引预切中文二元词、别名及英文词。用 BM25 排序，标题、标签或别名、正文三列权重暂设为 5、3、1，优先精确短语，每文档最多 2 段，默认展示前 5 段。无有效命中返回空。
- [ ] 知识库页完成编辑、TXT/Markdown 导入预览、筛选、版本对比、共享与停用。错误编码需显示文件名，单个失败不留下半份资料。示例资料仅进测试库。复跑同组测试，核对过期停用、重复导入和跨账号隔离。提交名 `feat: add scoped versioned knowledge library`。

- [ ] 增加「添加网站」，支持单页、指定栏目、站点地图和排除路径。预览候选页面与正文，选择后导入待审核区。用测试站点校验越界链接、重复地址、空页面和表格表头。
- [ ] 引入来源和页面版本表，支持手动与定期增量同步、失败重试和差异复核。更新不得覆盖人工知识或静默改变待发草稿。测试内容未变、正文变更、下线、暂时不可读与暂停恢复。
- [ ] 从首个目标网站选 10 页和 50 个问题，对照评估中文关键词、别名和可选语义检索。记录引用证据、耗时与误答，再决定是否随应用分发向量模型。

## 任务 3　从上文到有依据的回复草稿

**文件**　新增「上文和草稿」行模块及 `src/store/replies.rs`，修改 `src/ai.rs`、`src/ui.rs`、`src/ui/feed.rs`、`src/ui/navigation.rs`。测试放 `src/reply/context.rs`、`src/reply/draft.rs`。

- [ ] 用设计文档中的双城报名案例创建 `tests/fixtures/v2/registration.json`。先写下列测试，运行 `cargo test --release --locked --offline v2_draft` 确认缺失的校验器被发现。

```rust
pub fn supported(evidence: &[Vec<usize>], sources: usize, complete: bool) -> bool {
    complete && !evidence.is_empty() && evidence.iter().all(|ids|
        !ids.is_empty() && ids.iter().all(|i| (1..=sources).contains(i)))
}
#[test]
fn v2_draft_two_questions() {
    assert!(!supported(&[vec![1],vec![]],1,true));
    assert!(!supported(&[vec![1],vec![3]],2,true));
    assert!(supported(&[vec![1],vec![2]],2,true));
    assert!(!supported(&[vec![1]],1,false));
}
```

- [ ] 实现 `context(db:&Store, target:&Target) -> anyhow::Result<(Vec<Row>,bool)>`。逐级使用 `Store::find` 沿 parent 追溯，缺 parent 时尝试 root。最多 8 层，按 ID 防环，校验 BV 与主楼，逆序返回并标识是否完整。缺直接上文时即使找到主楼也要显示缺口。仅取目标路径，避免串入其他分支。
- [ ] 提取活动、对象、时间、别名、待回答问题和缺失条件。对每个问题分别调用任务 2 的检索接口。调用模型前冻结上文、问题列表和合法引用映射。允许手动补充检索词、切换知识集、去掉引用后重生成。
- [ ] 从 `ai::analyze` 抽取通用后台模型调用，保留原模板和原有 100 条分析接口。新草稿使用下列结构化契约。引用按问题对齐，检测空列表、越界和引用原文是否存在。有效编号仅证明能定位，事实矛盾、证据不足或不相关仍交人工。

```json
{"questions":["上海场截止时间","北京场报名规则"],"evidence":[[1],[]],"missing":["北京场最新通知"],"draft":"上海场线上报名截止到 12 月 25 日 18 时。北京场我还没查到最新通知。","review":true}
```

- [ ] 在评论和详情加「回复」，保留草稿并显示账号、目标、依据与未解决问题。无模型时可手动选段编辑。按钮分别为「重新生成」「复制」「前往视频」和按能力开放的「确认发送」。手动草稿永远不进入自动队列。复跑测试并验证缺父楼、循环关系、知识撤销、多个问题只答其一。提交名 `feat: compose grounded replies from thread context`。

## 任务 4　按对象进行可续跑的正反面分类

**文件**　新增 `src/sentiment.rs`、`src/store/sentiment.rs`，修改 `src/main.rs`、`src/store.rs`、`src/ai.rs`、`src/store/audit.rs`。测试放 `src/sentiment.rs` 和 `src/tests.rs`。

- [x] 先写 `v2_sentiment` 分类、去重和失效测试，执行 `cargo test --release --locked --offline v2_sentiment`，确认标签或任务表缺失时失败。

```rust
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Label { Positive, Negative, Neutral, Mixed, Unknown }
#[test]
fn v2_sentiment_closed_labels() {
    assert_eq!(serde_json::from_str::<Label>(r#""mixed""#).unwrap(), Label::Mixed);
    assert!(serde_json::from_str::<Label>(r#""failed""#).is_err());
}
```

- [x] 任务创建时通过 `Store::list_source` 对应的 SQL 条件固定评论清单，快照中只保存主键、输入版本和任务范围。默认全范围，允许明确选择抽样并显示抽样条数。显示预计条数、请求批数和将发送的信息，禁止静默沿用第一版最近 100 条。
- [ ] 定义 `classify_batch(target:&str, mode:&str, inputs:&[(u64,String)]) -> anyhow::Result<Vec<(u64,Label,String)>>`。通过已有模型配置走本地模型或获准的远程模型。每批最多 20 条，同时按模型上下文上限拆分。仅发送批内编号、必要正文与精简上文，返回编号、枚举、短依据。缺失编号、重复编号、错误标签记失败。无权使用模型时支持人工标注，不能生成虚假的完成率。
- [ ] 后台单批处理、每批事务提交，支持暂停、继续、仅重试失败项。启动时将未提交的处理中批次退回待处理。计算输入版本时纳入正文、相关上下文、评价对象、模式、模型与提示版本。改赞不重算，正文、上文或对象变化使对应结果失效；人工纠正只在相同对象和内容版本下复用。
- [ ] 使用 101 条样本验证处理第 101 条，计划中途重启仍恰好 101 个唯一结果。加入反讽、引用、问句、混合和纯图片用例。复跑本组测试，提交名 `feat: classify scoped comments with resumable jobs`。

## 任务 5　正反面看板和人工纠正

**文件**　新增 `src/ui/sentiment.rs`，修改 `src/store/sentiment.rs`、`src/ui/stats.rs`、`src/ui/navigation.rs`、`src/ui.rs`。测试放 `src/store/sentiment.rs`。

- [x] 先写 `v2_ratio`，执行 `cargo test --release --locked --offline v2_ratio`，缺少计算函数时应失败。以下结果按百分数表示，不提前取整。

```rust
pub fn percent(n:i64,d:usize)->Option<f64>{
    (d>0).then(||100.0*n as f64/d as f64)
}
#[test]
fn v2_ratio_denominator() {
    assert_eq!(percent(80,100),Some(80.0));
    assert_eq!(percent(32,80),Some(40.0));
    assert_eq!(format!("{:.1}",percent(32,48).unwrap()),"66.7");
    assert_eq!(percent(32-16,80),Some(20.0));
    assert_eq!(percent(0,0),None);
}
```

- [x] 使用 `COALESCE(人工有效标签, 模型有效标签)` 聚合当前任务。按规格显示正面、负面、中性、混合、无法判断数量和百分比，单列未完成数和覆盖率。另画正负二分类对比条、净正面率、每日趋势与分视频堆叠条。分母为零显示「—」，图例使用文字及颜色。
- [ ] 新增 `Link::Sentiment(job_id, label)`，用任务 ID 和标签限制结果集。支持从图表到原文、人工修改标签、撤销修改、查看短依据。按返回后保留对象、时间、图表位置，刷新受影响计数。按当前口径导出 CSV，沿用现有公式字符转义。
- [ ] 对照产品设计的 100 条例子，五类计数之和应为 80，负面 16 条可点开恰好 16 条，改为中性一条后为 15 条。空任务、全中性、跨视频同 ID、相同用户多次发言、不同对象分别验证。准备至少 100 条人工复核样本，记录各类误判和混淆矩阵，禁止对未测模型宣称准确率。复跑本组测试，提交名 `feat: add sentiment analytics and manual review`。

## 任务 6　只接收他人明确 @ 当前账号的事件

优先验证消息中心「@我的」，详见[离线证据和线上对照组](../../v2-capabilities.md)。已复现顶层评论、楼中楼两项离线映射。通知发送人 mid 不等于收件 UID，评论类型 reply 也不能单独证明是明确提及。区分已核验的提及目标、已核验的专属收件箱和未知来源。未知来源只供查看，不得从正文猜测或向 targets 填入当前账号来满足条件。

**文件**　新增 `src/reply/events.rs`，修改 `src/reply/platform.rs`、`src/store/replies.rs`、`src/ui/replies.rs`、`src/ui/settings.rs`。仅在任务 1 证实有可靠结构化字段后对接 `src/capture/response.rs`。测试放 `src/reply/events.rs`。

- [ ] 先写 `v2_mention` 用例，执行 `cargo test --release --locked --offline v2_mention`，观察缺少事件判定函数的失败。来源适配器必须区分明确主动提及与平台自动生成的回复称呼。

```rust
pub fn direct_mention(active:&str, author:&str, targets:&[&str],
                      verified_explicit:bool, created:i64, enabled:i64)->bool {
    let uid=|s:&str| !s.is_empty() && !s.starts_with('0')
        && s.bytes().all(|c|c.is_ascii_digit());
    uid(active) && uid(author) && active!=author && verified_explicit
        && targets.contains(&active) && created>enabled
}
#[test]
fn v2_mention_requires_other_author_and_exact_uid() {
    assert!(direct_mention("23","42",&["23","24"],true,101,100));
    assert!(!direct_mention("23","23",&["23"],true,101,100));
    assert!(!direct_mention("23","42",&["123"],true,101,100));
    assert!(!direct_mention("23","42",&["23"],false,101,100));
    assert!(!direct_mention("23","42",&["23"],true,99,100));
    assert!(!direct_mention("","42",&[""],true,101,100));
}
```

- [ ] 优先使用获准且明确区分类型的提及通知。若只有已同步视频的可靠提及数据，显式标注覆盖范围。仅有正文、同名账号、仅为回复关系、引用他人原文、未知时间、导入与历史回填均不能设为已验证。首次开启先保存接收起点，历史不补发。
- [ ] 验证通过后在一个 SQLite 事务中按 `(account,event_id)` 插入事件、按 `(account,bv,comment_id)` 去重、更新接收进度。事件丢失或读失败不得提前推进游标。账号切换立即停止旧账号监听与待发调度。
- [ ] 回复中心分列新提及、草稿、待复核、已计划、已发送、跳过、结果未知。显示原评论、目标账号、处理原因与来源范围。重复事件、多个通知指向同一评论、不同账号同一条提及、断线重收均需测试。复跑本组测试，提交名 `feat: ingest verified account mentions idempotently`。

## 任务 7　频率、时机与模拟运行

**文件**　新增 `src/reply/schedule.rs`、`src/ui/automation.rs`，修改 `src/store/replies.rs`、`src/ui/settings.rs`、`src/ui/replies.rs`、`src/ui/collection.rs`。测试放 `src/reply/schedule.rs`。

- [ ] 先写 `v2_schedule`，执行 `cargo test --release --locked --offline v2_schedule`，确认跨天时间窗和过期用例先失败。使用模拟时间，避免真实等待。

```rust
pub fn within(minute:u16, start:u16, end:u16)->bool {
    if start<end { (start..end).contains(&minute) }
    else { start!=end && (minute>=start || minute<end) }
}
pub fn earliest(bounds:&[i64], expires:i64)->Option<i64>{
    bounds.iter().copied().max().filter(|t| *t<expires)
}
#[test]
fn v2_schedule_cross_midnight() {
    assert!(within(30,1320,120));
    assert!(!within(120,1320,120));
    assert!(within(540,540,1320));
    assert_eq!(earliest(&[100,280,330],400),Some(330));
    assert_eq!(earliest(&[100,280,400],400),None);
}
```

- [ ] 按规格建立账号规则面板。分开配置检查间隔、发送延迟、允许星期和时间窗、同用户与同讨论冷却、每小时和每日额度、事件过期时间、知识范围、模型和最大回复长度。输入拒绝负数、反常日期及未选择的范围。全天采用单独勾选，开始等于结束视为关闭窗口。自定义阈值只能收紧强制条件。
- [ ] 最早时刻取当前时间、事件时间加延迟、上次发送加间隔、用户冷却结束、讨论冷却结束、滚动小时额度释放、次日配额释放和平台要求的最大值。再映射到许可窗口，过期转人工。跨午夜按窗口开始日判断星期，额度按实际发送日计算。时段外处理按规则转人工或顺延。例，21:59 收到、延迟 3 分钟、22:00 关闭、有效期 2 小时，次日 09:00 不能再发。
- [ ] 提供规则预览和仅模拟模式，展示每一步命中条件、预计发送时间、拒绝原因。模拟只用测试事件或经用户选取的本地样本，不创建真实发送项、不调用远程模型、不消耗额度。修改规则、暂停、唤醒、重启和换号都需重新校验。严禁把历史模拟结果转成待发项。
- [ ] 用模拟时钟测试额度刚好用完、重复提醒、工作日跨午夜、窗口外过期、休眠后集中事件、全局暂停和切换账号。复跑本组测试，提交名 `feat: add per-account reply schedule and dry run`。

## 任务 8　人工确认发布与自动发布共用发送器

**文件**　新增 `src/reply/send.rs`，修改 `src/reply/platform.rs`、`src/store/replies.rs`、`src/ui/replies.rs`、`src/ui/automation.rs`、`src/ui/collection.rs`。测试放 `src/reply/send.rs`。

- [ ] 先写 `v2_send`，执行 `cargo test --release --locked --offline v2_send`，确认校验器缺失导致失败。手动与自动路径单独定义，任何自动条件失败都不能回退成已确认的人工请求。

```rust
pub enum Origin { Manual { confirmed:bool }, Auto { mention_ok:bool, rules_ok:bool, evidence_ok:bool } }
pub fn permitted(origin:Origin, cap:crate::reply::platform::Capabilities, common_ok:bool)->bool {
    common_ok && match origin {
        Origin::Manual{confirmed} => confirmed && cap.manual(),
        Origin::Auto{mention_ok,rules_ok,evidence_ok} =>
            mention_ok && rules_ok && evidence_ok && cap.automatic(),
    }
}
#[test]
fn v2_send_automatic_never_falls_back_to_manual() {
    use crate::reply::platform::Capabilities;
    let cap=Capabilities{read_target:true,reply:true,..Default::default()};
    assert!(permitted(Origin::Manual{confirmed:true},cap,true));
    assert!(!permitted(Origin::Manual{confirmed:true},cap,false));
    assert!(!permitted(Origin::Auto{mention_ok:false,rules_ok:true,evidence_ok:true},cap,true));
}
```

- [ ] `common_ok` 由发送器实时计算。校验登录 UID、权限、目标 BV、主楼及直接回复 ID、可回复状态、内容版本、是否已人工回复、任务暂停、发布限制和重复占用。人工确认绑定本次预览的账号、目标和正文，修改后需重新确认。自动路径重新校验任务 6 的原始提及、任务 7 的时机与额度和任务 3 的证据。任一失败均记录原因。
- [ ] 实现 `Publisher::publish(&self, target:&Target, root:&str, body:&str) -> Delivery`。定义 `Delivery` 为 `Sent(String)`、`Rejected(String)`、`Restricted`、`Unknown`。先用内存假发送器记录调用次数和目标。只有任务 1 对应能力验证通过，才接入获准渠道。真实发布必须准确回复选中的评论，不得误发成视频主评论。
- [ ] 按任务 9 的接口定义先创建保护表和读写方法。使用 `BEGIN IMMEDIATE` 检查保护记录和剩余额度，再将单条任务由「已计划」条件更新为「发送中」，只有更新到 1 行的执行者可发送。提交后执行外部调用，不持事务等待网络。未知和发送中占用额度。崩溃遗留的发送中项按未知处理。成功记录站点回执；限制触发现有共享暂停；超时先查结果，无法确认时留人工处理。不得自动重发。
- [ ] 用两个并发消费者、两个相同事件、一次发送超时后重启、人工先回复、生成后删评、发布前换号和权限撤销分别回放。断言重复目标至多发一次，未明确 @ 的自动发送次数为零。核对原文、草稿与最终正文版本。复跑本组测试，提交名 `feat: guard manual and automatic comment delivery`。

## 任务 9　迁移、备份与发布验收

**文件**　修改 `src/store/maintenance.rs`、`src/store.rs`、`src/ui/maintenance.rs`、`src/ui/navigation.rs`、`src/tests.rs`、`README.md` 和 `docs/v2-capabilities.md`。

- [ ] 先在临时库写升级回归测试。执行 `cargo test --release --locked --offline v2_restore`，先确认旧快照恢复后保留发送保护的断言在实现恢复逻辑前会失败。第一版的备份不会含第二版表，禁止直接把旧备份视为全量 V2 备份。

```rust
#[test]
fn v2_restore_never_replays() {
    use crate::store::Store;
    let mut db=Store::open(":memory:").unwrap();
    let dir=std::env::temp_dir().join(format!("bili-v2-restore-{}",std::process::id()));
    let old=db.backup(&dir).unwrap();
    db.record_receipt("23","BV1pjmDznE1N","11","sent",100).unwrap();
    db.restore(&dir,&old).unwrap();
    assert!(db.delivery_blocked("23","BV1pjmDznE1N","11").unwrap());
    assert!(!db.automation_enabled("23").unwrap());
}
```

- [ ] 在 `src/store/replies.rs` 实现任务 8 所用的发送保护持久化接口，提供 `Store::record_receipt(&self, account:&str, bv:&str, id:&str, state:&str, at:i64) -> anyhow::Result<()>`、`delivery_blocked(&self, account:&str, bv:&str, id:&str) -> anyhow::Result<bool>` 和 `automation_enabled(&self, account:&str) -> anyhow::Result<bool>`。保护已发送、发送中和未知目标。保留当前限额、限制状态及接收起点，恢复时关闭自动发送并冻结旧任务。
- [ ] 明确备份内容。知识正文、版本、分类和草稿跟随 V2 数据快照，索引可重建。恢复时不降低本地发送保护记录，不覆盖当前账号授权，重新审批共享、远程和自动权限。V1 备份仅恢复其兼容数据，先展示恢复范围并自动备份。JSONL 导入默认不导入发送权限、触发事件或待发任务。清理评论时取消关联任务，保留最小必要的去重标识。
- [ ] 桌面验收覆盖 900×575、1240×780、昼夜模式、主楼和多级回复、跨页返回、关闭再打开、游客及双账号。用临时库生成 1 万与 10 万条评论，记录分类进度保存、队列恢复、图表查询耗时与内存峰值。先测后定性能目标。
- [ ] 依次运行下列离线检查。任一步失败均修复后重跑，保持原有回归测试通过。记录新增测试数量、实际接口验证状态、发布文件名与限制，更新 README 和交付清单。建议提交名 `test: verify v2 migration and release gates`。

```powershell
cargo fmt --check
cargo test --release --locked --offline
node tests/read-media.cjs
cargo build --release --locked --offline
git diff --check
```

## 发布判定

| 检查项 | 通过条件 | 未通过时 |
| --- | --- | --- |
| 知识与草稿 | 双城例子显示缺口，跨账号越权引用为零，停用后不再采用 | 关闭受影响的生成或共享功能 |
| 统计 | 100 条例子逐类对得上，101 条任务可续跑，纠正可撤销 | 限制为人工标注与已验证的汇总 |
| 提及 | 明确提及可识别，同名、普通回复、本人、旧数据、导入事件均无自动发送 | 只允许手动选择评论 |
| 调度 | 等待、暂停、过期、额度与切号按规则执行 | 保留模拟和待复核 |
| 发布 | 官方授权范围明确，假发送器通过，经单独授权的测试账号验证回复目标及结果 | 未确认能力始终灰显。草稿不标成成功发送 |
| 恢复 | 恢复前自动备份，恢复后不重复发送，保留访问暂停 | 不发布带自动发送的版本 |

**第二版之外**　通用文件 OCR、语义向量索引、跨设备知识同步和退出应用后常驻服务单独评估。当前计划不假设全站提及皆可见，不提供对陌生评论的主动批量营销。
