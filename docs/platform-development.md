# 平台开发说明：历史内容合并索引

2026-12-07，原平台开发说明已整合为面向**整个风月德州项目**的 [README](../README.md) 和 [部署指南](deployment.md)。玩家端、管理端、游戏后端与 AI 客服使用统一安装入口，避免新读者在不同版本之间拼接命令。

## 历史内容对应位置

| 历史说明主题 | 当前入口 |
| --- | --- |
| 项目定位与功能 | [README 功能介绍](../README.md#功能介绍) |
| 前后端模块与目录 | [README 目录与模块](../README.md#目录与模块) |
| PostgreSQL 与应用账号 | [README 本地安装与启动](../README.md#本地安装与启动) |
| Windows 数据库辅助脚本 | [部署指南](deployment.md#windows-数据库辅助脚本) |
| 注册邮件与管理员设置 | [README 本地安装与启动](../README.md#本地安装与启动) |
| Rust、前端、Python 启动 | [README 本地安装与启动](../README.md#本地安装与启动) |
| 管理令牌、CORS 与限流 | [README 环境变量](../README.md#环境变量) |
| 构建、exe 与 Linux | [部署指南](deployment.md) |
| 健康检查、备份、恢复、监控 | [运维说明](operations.md) |
| 牌桌实时消息 | [WebSocket 协议](websocket_protocol.md) |
| 技术迁移背景 | [Rust 迁移记录](rust_migration.md) |

## 继续开发

用 VS Code 打开 clone 后的仓库目录，不需要作者本机盘符或编辑器绝对路径。可选 Rust 扩展为 `rust-lang.rust-analyzer`、`vadimcn.vscode-lldb`。从根目录开独立终端，按 README 启动；Rust 不自动读取 `.env`，Python 读取自身目录的 `.env`。

## 历史命令修正

- PostgreSQL 辅助脚本需同时提供管理员密码与应用密码；旧单密码示例不完整，脚本默认目录也不是所有机器的安装位置。
- 当前注册使用邮箱验证码；旧 HTTP/WebSocket 冒烟脚本仍按旧注册协议，需适配后再作为完整回归，不列为当前已通过的端到端测试。
- 当前前端同源请求 `/api`、`/ws`，由开发或部署代理转发，不要求浏览器直接连接 8000。
- `vite preview` 配合浏览器冒烟检查页面渲染，当前没有业务代理，不证明登录与实时对局可用。
- 数据库保存账本与结算摘要，完整牌局历史仍在内存；启用数据库不等于全部游戏数据持久化。

合并只调整文档，没有安装数据库、清理数据、重启服务或部署。新环境以 README 与部署指南为准，历史迁移记录用于理解技术演变。
