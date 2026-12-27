# Windows 评论采集实施计划

用户更新要求以 Rust 原生 GUI 替换原设计的 Python 和 Qt。首先修复空页，再交付可以启动的最小版本。技术选型为 native-windows-gui、WebView2、SQLite。见同级 specs 目录的设计文档。

- [ ] 用 test 中的空页、登录墙和两层关系样例运行 cargo test，确保零条加载与无评论分开。
- [ ] 在 src/read.js 从已渲染的评论组件取得 ID 和文本。src/store.rs 按 (bv,id) 去重，用参数化查询按 UID 或视频筛选。再次执行 cargo test。
- [ ] 在 src/browser.rs 承载 B 站页面。src/main.rs 实现 Windows 原生表格、筛选和 CSV 导出。遇到登录提示时保留预览。
- [ ] 在 src/ai.rs 中按需发送选中范围的去标识化正文。测试请求不含 UID 和昵称字段。
- [ ] cargo build --release 后使用 BV1tQmXzNE1k 验证非空和实际缺口，明确记录未验证部分。
