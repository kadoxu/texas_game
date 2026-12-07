# GitHub上传准备

发布范围是整个风月德州项目：React 玩家端与管理端、Rust 游戏与业务后端、Python 客服、公开知识和测试资料、脚本与文档。公开完整源码不等于上传本机运行目录和私人数据。本文仅整理准备步骤，**没有提交、推送、创建仓库或发布站点**。

## 当前已准备

- 根 README 包含全项目功能、模块、架构、启动、环境变量、构建、检查与限制。
- `deployment.md` 提供 Windows 构建与 Linux 同机部署方案，包含 systemd、Nginx、备份与回滚边界；Linux 尚未完成干净机器实测。
- `platform-development.md` 汇总历史说明的合并位置与过时命令修正。
- `support-architecture.md`含可在GitHub渲染的Mermaid组件图、时序图和状态图。
- `support-acceptance.md`区分本轮测试、已有真实模型报告、用户手工验证和未验证项目。
- `github-project-intro.md` 提供整个德州项目的 About、Topics、作品集、简历和演示文案。
- `ai-service/.env.example`是无真实密钥模板；根目录`.env.example`是既有后端配置参考。
- `docs/evidence/support-evaluation-summary.json`为经过字段白名单筛选的公开评测摘要，原始报告仍被忽略。
- `.gitignore`补充本地虚拟环境、额外编译目录、收款图片、备份及私钥容器；没有删除本地文件。

## 提交前必须核对

1. 只发布有权公开的源码和资料。当前仓库尚未设置统一LICENSE；未授权的代码、图片不要因写了README就视为获得许可。
2. 不上传 `.env`、密钥、数据库连接值、邮箱凭据、管理员令牌、浏览器 localStorage、数据库备份、真实聊天、付款凭证或真实收款二维码。现有申请与人工审核源码可以纳入全项目，真实支付资料不属于公共演示材料。
3. 当前根目录 `.venv`、`backend-target-email`、`backend/recharge_images` 等是本机资产，忽略规则只影响未跟踪文件，不会从已有历史中清除内容。
4. 本轮只做有限的文件路径与文档核对，**没有完成所有源码或Git全历史密钥审计**。如密钥曾进入提交，撤销并轮换后再处理历史，不能只删除当前文件。
5. 工作区包含大量既有修改和暂存变更。先检查暂存区，不要直接执行 `git add .`、重置或清理；不要将本轮文档与无关变更混成无法解释的一次提交。
6. 检查保留的脚本和运行日志是否适合公开。既有 PostgreSQL 初始化脚本会在控制台展示生成的连接串，不要把该控制台截图作为演示材料。旧 HTTP/WebSocket 冒烟注册方式还需适配，不能因脚本随仓库发布就宣称当前端到端全部通过。
7. 原始 `ai-service/eval-results` 被忽略；不要强制添加整个目录。当前公开摘要足以说明测试结果，需要额外原始样本时另做脱敏。

## 只读检查命令

在仓库根目录执行，不会推送或修改暂存区：

```powershell
git status --short --untracked-files=normal
git diff --stat
git diff --cached --stat
git diff --cached --name-only
git ls-files -- '.env' '**/.env' '*.pem' '*.key' '*.p12' '*.pfx' '*.dump' 'backend/recharge_images/*'
```

名称检查没有结果不代表密钥不存在，完整审查还应使用本地Secret扫描工具检查当前源码与将要公开的Git历史。扫描结果不要直接粘贴到公开Issue或README。

本轮新文档可检查：

```powershell
git diff -- README.md .gitignore
git status --short -- docs ai-service/.env.example
```

确认权利与许可证后，核对以下内容是否完整纳入计划提交：

- `frontend/` 的源码、HTML、样式、可公开静态资源、配置、`package.json` 和 `package-lock.json`。
- `backend/` 的源码、`Cargo.toml`、`Cargo.lock`；真实渠道图片继续排除。
- `ai-service/` 的源码、依赖说明、`.env.example`、公开知识、合成题库与评测脚本。
- `scripts/`、`docs/`、根 README、`.gitignore` 与根 `.env.example`。

不要把 `node_modules`、`dist`、`target`、虚拟环境、原始评测结果和数据库备份当成源码依赖上传。新文件若未纳入提交，clone 后文档链接和客服启动可能失败；忽略 `.env` 不应漏掉 `.env.example`。这是全项目源码检查清单，不是自动暂存或提交命令。

## 关于依赖与发布

Rust/Node依赖有现有锁文件，Python目前使用范围依赖。文档通过不代表未来机器会获得同一依赖版本；不要将“本机可运行”改写为“所有机器一键运行”。本轮没有创建Docker部署，没有确认Linux机器复现，也没有修改既有运行服务。

推荐先建立私人仓库审查资料与历史，确认发布范围后再公开。该建议不代表本轮已经创建或上传仓库。
