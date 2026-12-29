# B 站评论库 · Codex 项目指引

本文件适用于整个仓库。与用户用简体中文沟通，界面和使用说明保持中文。开发前先阅读根目录 Cargo.toml、README.md、CHANGELOG.md 和 docs/architecture.md 中与任务有关的部分，再查看对应模块及测试。先检查 git status 和当前分支，保留用户已有的改动。docs/superpowers 下是历史设计和计划，其中 V2、V3 及旧路径只用于回溯。

## 项目结构

这是 Windows 原生 Rust 2024 桌面应用。两个包在同一进程运行，交付一个 EXE。保持 CPUI 组件库和现有明暗主题。不要引入 Tauri 或额外的本地 HTTP 服务。

| 工作内容 | 首选入口 |
| --- | --- |
| 桌面窗口、导航、页面状态 | frontend/src/main.rs、frontend/src/ui.rs、frontend/src/ui/navigation.rs |
| 后台轮询、身份切换、维护互斥 | frontend/src/ui/lifecycle.rs |
| 评论、视频、用户模型与时间 | backend/src/domain.rs、backend/src/calendar.rs |
| 评论采集、搜索、断点和任务 | backend/src/capture/、backend/src/capture.rs、backend/src/read.js、backend/src/search.js、backend/src/batch.rs |
| 评论查询、用户、统计和分类 | backend/src/services/ 下的 comments、users、statistics、classification |
| 知识、资料来源和回复 | backend/src/knowledge/、backend/src/materials/、backend/src/services/knowledge.rs、backend/src/services/review.rs、backend/src/reply/ |
| SQLite、备份和目录 | backend/src/store.rs、backend/src/store/、backend/src/services/storage.rs |
| 新功能对应页面 | frontend/src/ui/ 下同名模块与子目录 |

- 前端负责渲染、输入、确认和可见状态。页面通过后端公开接口读写，跨表、多步或带权限的流程集中在 services。SQL、HTTP、图片解码和 WebView2 集成留在后端。后端不得依赖 CPUI 或窗口类型。
- 按业务职责拆分模块。用类型表达互斥状态，共用逻辑只保留一个实现。优先扩展现有接口，避免为简单调用增加转发层。不要在绘制循环里启动重复任务或进行耗时查询。
- 参数、账号或目标改变后丢弃过时结果。新任务要覆盖启动、进度、取消、错误、离开页面及切换账号。会修改数据的任务应检查维护互斥。

## 必须保留的行为

- 保持数据库和用户目录兼容。日期统一按北京时间统计。用 BV 号与评论 ID 去重，保留主评论、根评论与直接父评论关系。UID 查询范围仅限本机已收录数据，明确展示未获取的部分。
- 游客与登录账号使用独立的浏览器目录，登录使用官方窗口。遇到访问限制遵循现有暂停和恢复策略。账号关联的草稿、角色、知识及任务结果不能写入其他账号。
- 知识库跨页全选遵循当前筛选，整目录全选跳过不可读项。导入按批提交，停止后保留已提交批次和剩余勾选。批量审核使用独立事务，取消或失败时整体回滚。未审核内容不能参与检索。
- 远程模型调用须保留用户确认和引用权限检查。起草前后检查上下文、版本和角色。提及候选与自动回复目前用于本地复核及模拟，测试不得真实发布评论。
- 使用临时目录、内存库、模拟服务和合成数据验证。禁止把登录信息、模型密钥、个人评论库、真实备份、运行日志、浏览器目录或本机私有路径提交到公开仓库。

## 开发与验证

从仓库根目录使用 PowerShell。Windows 构建依赖 Rust MSVC、Visual Studio C++ 构建工具和 Windows SDK。运行依赖 WebView2 Runtime。脚本测试使用 Node.js。新环境先执行 `cargo fetch --locked` 获取依赖，已有缓存时可离线运行。

```powershell
cargo fmt --all --check
cargo check -p bili-backend --all-targets --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo test --workspace --release --locked --offline
node tests/architecture.cjs
node tests/read-media.cjs
cargo build -p bili-comments --release --locked --offline
```

日常修改先跑涉及模块的测试。修复缺陷时增加可复现原问题的回归测试。涉及布局时检查 900×575 和 1240×780 两种尺寸及明暗主题，知识库可设置 KB_RENDER 到临时目录并运行 v2_kb_window 测试。改动数据结构时，用临时旧版数据库验证升级、回滚和完整性。发布前跑完整检查，明确报告未执行的联网或大规模测试。Cargo 的 --offline 只约束依赖下载。

## 版本与发布

遵循 [SemVer 2.0.0](https://semver.org/lang/zh-CN/)。首个公开版本为 0.0.1。根 Cargo.toml 的 [workspace.package].version 是唯一版本来源，前后端均继承它。兼容性范围包括用户可见行为、数据文件、备份、导入导出格式及公开接口。

- 开发期间将用户可见变化记入 CHANGELOG.md 的「未发布」。普通提交、文档修改和内部重构不单独升版。一次发布包含多类改动时采用影响最大的级别。
- 0.x 阶段约定兼容修复升级补丁号，如 0.0.1 → 0.0.2。新增功能或不兼容变化升级次版本并清零补丁号，如 0.0.1 → 0.1.0。不兼容变化需明确标注并说明迁移办法。
- 对外兼容承诺稳定后再发布 1.0.0。此后兼容修复升级 PATCH，兼容新增功能升级 MINOR，破坏性变更升级 MAJOR，低位归零。预发布使用 0.1.0-rc.1 等形式。
- 发布时更新根版本号，运行 `cargo check --workspace --offline` 刷新 Cargo.lock 并核对差异。同步更新 README.md 和 CHANGELOG.md。用 `node tests/architecture.cjs vX.Y.Z` 校验计划发布的标签和变更记录。Windows 文件版本由 frontend/build.rs 和 frontend/assets/app.rc 生成。构建产物放在 Cargo 目标目录的 release 下，本机分发副本命名为 dist/bili-comments-vX.Y.Z.exe。
- 用户要求按阶段持续推送时，每阶段完成后先验证、审查改动并提交，推送当前开发分支，核对远端提交号后再进入下一阶段。阶段推送不包含合并到 main、打标签或发布版本。
- 默认分支 main。使用清晰的中文提交摘要和 feat、fix、refactor、test、docs、chore 等前缀。提交前审查暂存差异。仅在用户要求时推送或发布，使用与 Cargo 版本对应的附注标签 vX.Y.Z，核对远端标签所指提交。已发布版本和标签不覆盖，不强推。二进制文件不进源码历史。
- 经授权发布 Windows 版本时，先推送目标标签，再单独更新 main 上的 .github/release-tag 为该标签并推送。此文件的修改会触发公开发布。工作流从标签构建并测试，仅发布程序与 SHA-256 文件。首次发布前核实标签可读，发布后核对下载文件。
