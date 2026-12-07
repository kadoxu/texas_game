# 风月德州｜全栈德州扑克平台与 AI 智能客服

风月德州（FENGYUE TEXAS GAME）是一个由 **React 玩家端与管理端、Rust 实时游戏后端、PostgreSQL 数据库、Python AI 客服服务**组成的全栈项目。它覆盖邮箱注册登录、真人牌桌、积分账户、充值与下分申请、签到邀请、后台运营，以及知识问答和本人数据查询。

项目既用于演示实时游戏的前后端开发，也用于展示如何把模型能力接入已有业务系统：模型负责理解问题，Rust 负责身份校验、业务查询和会话状态，WebSocket 负责同步牌桌与客服消息。

## 导航

- [功能介绍](#功能介绍)
- [架构与技术栈](#架构与技术栈)
- [目录与模块](#目录与模块)
- [本地安装与启动](#本地安装与启动)
- [环境变量](#环境变量)
- [构建与服务器部署](#构建与服务器部署)
- [主要接口](#主要接口)
- [测试与评测](#测试与评测)
- [限制与常见问题](#限制与常见问题)
- [开发与项目文档](#开发与项目文档)

## 功能介绍

### 玩家端

| 模块 | 当前功能 |
| --- | --- |
| 账号 | 邮箱验证码注册、账号登录、退出、邮件验证码重置密码；登录会话由后端验证 |
| 游戏大厅 | 真人匹配、盲注档位选择、买入积分调整、账户余额、规则说明、联系客服 |
| 实时牌桌 | 座位与手牌、公共牌、底池、行动状态、倒计时、发牌与结算动画；WebSocket 同步与断线后的状态重取 |
| 牌局操作 | 弃牌、过牌、跟注、下注、加注、全下，离桌与补充买入 |
| 牌局记录 | 本人近期牌局列表与详情；完整牌局历史当前来自后端内存，重启后不保留 |
| 资产查询 | 可用积分、资产流水、充值/下分/游戏分类；买入、补码与离桌结算记录 |
| 充值申请 | 填写积分、说明、优惠码与图片凭证，查看申请状态；由管理员人工审核 |
| 下分申请 | 填写积分、渠道、说明与图片凭证，查看处理状态；由管理员人工处理 |
| 每日签到 | 日历、当日签到、签到记录与奖励；规则由后台配置 |
| 邀请奖励 | 个人邀请码与链接、受邀用户及奖励记录、满足条件后的奖励领取 |
| 在线客服 | 操作文档问答、本人积分/近期充值申请/近期牌局查询、历史消息、主动转人工 |
| 界面 | 桌面与移动布局，玩家入口 `/`，管理入口 `/admin` |

当前大厅的盲注选项为 **10/20、50/100、100/200**；买入范围为 **20–100 个大盲**，同时受可用积分限制。具体操作、活动条件与规则见[玩家操作手册](ai-service/knowledge/player_guide.md)，配置与实际页面优先于历史截图。

### 游戏规则与引擎

后端实现无限注德州扑克的主要流程：发两张底牌，依次进行翻牌前、翻牌、转牌、河牌与摊牌，从底牌和公共牌中取最佳五张比较大小。引擎包含行动顺序、下注状态、牌型判断、主池/边池、未被跟注的筹码返还、结算与可配置抽水。同等级同牌力按规则平分，花色不用于决定胜负。

当前牌桌包含基础行动倒计时和时间银行，以及补码等待、断线处理等逻辑。完整牌局协议见 [WebSocket 协议](docs/websocket_protocol.md)。这些是已实现的游戏逻辑范围，不代表已完成所有极端牌局、容量或安全审计。

### 管理端

管理端与玩家端位于同一个前端工程，通过 `/admin` 进入，使用后端配置的 `ADMIN_TOKEN` 认证。

| 模块 | 当前功能 |
| --- | --- |
| 数据概览 | 平台统计与运营数据查看 |
| 用户管理 | 用户列表、用户积分流水、邀请关系、管理员积分调整 |
| 申请审核 | 充值与下分申请筛选、凭证查看、状态处理及原因记录 |
| 优惠码管理 | 优惠码相关订单查看与兑换积分设置 |
| 抽水管理 | 抽水参数配置、抽水数据统计 |
| 人工客服 | 会话列表、接待与回复、恢复 AI、会话管理 |
| 审计日志 | 查询已记录的管理员操作 |
| 运营设置 | 签到奖励、邀请条件与奖励配置，相关记录查询 |
| 发信设置 | 配置经过 Resend 验证的发件邮箱及显示名称 |
| 数据清理 | 已有开发/运营清理入口；使用前确认作用范围 |

管理员数据界面使用既有业务接口，**没有接入管理员 AI 查询助手**。目前后台采用共享管理员令牌，尚未实现完整的多人角色权限体系。

### AI 客服

- 根据操作手册与 FAQ 回答，输出文件名和条款编号作为来源标识。
- 使用最多 10 条近期消息理解上下文，总正文预算 8000 字符。
- 通过 Function Calling 选择三个只读工具：本人最近 3 笔充值申请、账户可用积分、当前内存中本人最近 3 手已结束牌局摘要。
- Rust 根据登录身份和会话归属执行查询，模型不能指定其他用户；查询数值与状态由固定模板输出。
- 无法回答或调用失败时提示用户可输入“人工”；只有明确人工指令才切换接待状态。
- 管理员恢复 AI 时发送“本次人工服务已结束，很高兴为您服务。”，通过 WebSocket 同步消息与状态。
- 包含输入/输出校验、超时、最多一次输出重试、错误分类与请求编号。

知识接入采用**两份固定文档全文上下文**，没有向量库或独立 RAG 检索流水线。架构、评测与边界见[客服架构](docs/support-architecture.md)和[客服验收](docs/support-acceptance.md)。


| 内容 | 状态 |
| --- | --- |
| 真人牌桌、积分账户、运营后台、AI/人工客服 | 当前主线功能 |
| 机器人牌局 | 保留引擎/接口与部分页面代码，大厅导航目前隐藏 |
| 微信、支付宝、USDT 图片入口 | 现有展示能力；不包含官方交易查询、回调或真实到账核验 |
 |  |

## 架构与技术栈

```mermaid
flowchart LR
    Player[玩家浏览器] --> Web[React 玩家端与管理端]
    Admin[管理员浏览器] --> Web
    Web -->|同源 /api 与 /ws| Proxy[Vite 开发代理或 Nginx]
    Proxy --> Rust[Rust / Axum 业务服务]
    Rust --> Game[内存牌桌 / 游戏引擎]
    Rust --> DB[(PostgreSQL)]
    Rust -->|本机 HTTP| Python[Python / FastAPI 客服]
    Python --> Docs[操作手册与 FAQ]
    Python --> Model[OpenAI 兼容模型 API]
    Rust --> Mail[Resend 邮件服务]
```

| 层级 | 技术 / 职责 |
| --- | --- |
| 前端 | React 19、TypeScript、Vite；玩家页面与后台管理 |
| 业务后端 | Rust、Axum、Tokio、SQLx、Serde、Reqwest；认证、业务接口、事务与消息 |
| 游戏引擎 | Rust；牌型、下注状态机、底池、结算、历史与实时推送 |
| 数据库 | PostgreSQL；账号、会话、账本、申请、运营配置、客服消息与审计 |
| 模型服务 | Python、FastAPI、Pydantic、OpenAI 兼容 SDK；文档问答与工具选择 |
| 邮件 | Resend；注册与密码重置验证码 |
| 部署 | 前端静态文件 + Rust 进程 + PostgreSQL；启用 AI 时增加 Python 进程，可用 Nginx 与 systemd 管理 |

**持久化范围：**账号、积分流水、申请与客服会话等保存到 PostgreSQL；活跃牌桌、连接、完整牌局历史及部分限流状态仍在 Rust 进程内存中。数据库里的结算/抽水账本不等于完整牌局回放。当前按单 Rust 实例设计。

## 目录与模块

```text
Texas_holdem/
├── frontend/
│   ├── src/App.tsx              # 玩家、牌桌、资产、管理端与客服界面
│   ├── src/types.ts             # 前后端数据类型
│   ├── src/styles.css           # 页面样式与响应式布局
│   └── vite.config.ts           # 开发服务器与 /api、/ws 代理
├── backend/
│   ├── src/main.rs              # 服务入口、路由、CORS、中间件
│   ├── src/state.rs             # 应用状态与内存牌桌
│   ├── src/db.rs                # 数据库初始化、读写与事务
│   ├── src/ledger.rs            # 积分账本
│   ├── src/money.rs             # 金额与积分相关运算
│   ├── src/poker/               # 牌型、状态机、底池、结算与历史
│   ├── src/api/                 # 登录、大厅、资产、运营、管理与客服接口
│   ├── src/ws/                  # 牌桌与客服 WebSocket
│   ├── src/metrics.rs           # 请求与连接指标
│   ├── src/rate_limit.rs        # 进程内限流
│   └── recharge_images/         # 本机渠道图片；真实图片不进入公开仓库
├── ai-service/
│   ├── main.py                 # 知识问答、工具分流与数据协议
│   ├── config.py               # SUPPORT_ 配置与本地 .env
│   ├── knowledge/              # 玩家操作手册与客服 FAQ
│   ├── evals/                  # 合成回归题库
│   ├── test_support.py         # 离线测试
│   ├── evaluate_support.py     # 知识问答回归入口
│   └── evaluate_support_routes.py # 工具分流回归
├── scripts/                    # 数据库初始化、备份、监控与冒烟脚本
├── docs/                       # 部署、运维、协议、架构与验收
├── .env.example                # Rust 运行配置参考，不自动加载
└── README.md
```

## 本地安装与启动

以下命令使用 **Windows PowerShell**。从 clone 后的仓库根目录执行每个终端的步骤，不依赖作者本机盘符。Linux 部署见[部署指南](docs/deployment.md)。不强制使用 Docker。

### 1. 准备依赖

| 依赖 | 建议 |
| --- | --- |
| Git | 获取完整源码 |
| Rust / Cargo | 当前 stable；Windows MSVC 工具链需 C++ Build Tools / Windows SDK |
| Node.js / npm | Node.js 22.12+，使用仓库 `package-lock.json` |
| PostgreSQL / psql | 本地开发曾使用 PostgreSQL 18；安装后确保服务启动 |
| Python | 启用 AI 客服需要 Python 3.11+，以下命令使用 3.13 |
| 外部服务 | 新注册/找回密码需要 Resend；AI 问答需要可用模型账户与密钥 |

下载本仓库后，进入项目根目录。README 中 `<...>` 均为待替换占位符；仓库不提供通用管理员密码、真实测试账号或数据库。

### 2. 创建 PostgreSQL 数据库

首次配置时，以数据库管理员连接（需安装 `psql` 并加入 PATH）：

```powershell
psql -h 127.0.0.1 -p 5432 -U postgres -d postgres
```

在 **psql 内**执行以下语句；`\password` 会交互输入应用密码：

```sql
CREATE ROLE texas_user LOGIN;
\password texas_user
CREATE DATABASE texas_holdem OWNER texas_user;
\q
```

这组命令只适用于首次创建，已有同名角色/数据库时不要重复执行。默认新数据库的所有者可建表；若所在环境调整过 schema 权限，需由管理员授予该用户应用 schema 的使用与建表权限。

Rust 启动时自动执行 `backend/src/db.rs` 中的建表与兼容变更。完整平台需要 PostgreSQL；未设置 `DATABASE_URL` 时的内存模式仅适合部分接口开发，注册、客服等数据库能力不能完整运行。Windows ZIP 安装脚本及其参数见[部署指南](docs/deployment.md#windows-数据库辅助脚本)。

### 3. 启动 Rust 后端（终端 A）

在仓库根目录打开 PowerShell，将下面的占位符替换为本机配置：

```powershell
# 数据库密码中的特殊字符须 URL 编码。
$env:DATABASE_URL = 'postgresql://texas_user:<url-encoded-app-password>@127.0.0.1:5432/texas_holdem'
$env:ADMIN_TOKEN = '<long-random-admin-token>'
$env:BIND_ADDR = '127.0.0.1:8000'
$env:CORS_ORIGINS = 'http://127.0.0.1:5173,http://localhost:5173'
# 创建新账号、找回密码时需要以下邮件配置。
$env:RESEND_API_KEY = '<your-resend-api-key>'
$env:EMAIL_CODE_SECRET = '<random-secret-at-least-32-characters>'
Set-Location backend
cargo run
```

**Rust 不会自动读取根目录 `.env`。** 必须在启动后端的同一个终端设置环境变量，或由服务管理器注入。根目录 [.env.example](.env.example) 仅作参考；不要将实际配置放进前端。

出现 `PostgreSQL persistence enabled` 表示启用了数据库。可另开终端检查：

```powershell
Invoke-RestMethod http://127.0.0.1:8000/api/health/live
Invoke-RestMethod http://127.0.0.1:8000/api/health/ready
```

`ready` 需返回 HTTP 200 且数据库可用；仅 `health` 成功不足以证明完整平台就绪。

### 4. 启动前端（终端 B）

从仓库根目录执行：

```powershell
Set-Location frontend
npm.cmd ci
npm.cmd run dev -- --host 127.0.0.1 --port 5173
```

- 玩家端：`http://127.0.0.1:5173/`
- 管理端：`http://127.0.0.1:5173/admin`

Vite 会把同源 `/api`、`/ws` 请求转发至 Rust 的 8000 端口。页面直接访问前端地址即可。只启动静态页面或把端口改成 8000，不能替代这层代理。

### 5. 配置邮件并注册账号

1. 在 Resend 验证发信域名，配置有效的 `RESEND_API_KEY`。
2. 打开管理端，用终端 A 中的 `ADMIN_TOKEN` 登录。
3. 在“发信设置”填写该域名下已验证的发件邮箱和显示名称。
4. 回到玩家端，通过邮箱验证码完成注册，再登录平台。

验证码有效期 10 分钟；同邮箱 60 秒内不能重发，每小时最多 5 次，错误输入最多 5 次。更换 `EMAIL_CODE_SECRET` 会使未使用验证码失效。已有本机开发账号可以直接登录；邮件未配置时不能假定新注册和密码找回可用。

### 6. 启动 AI 客服（终端 C，可选模块）

从仓库根目录执行，仅首次创建虚拟环境与配置文件：

```powershell
Set-Location ai-service
py -3.13 -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
Copy-Item .env.example .env
```

在本机编辑 `ai-service/.env`，已有文件不要覆盖：

```dotenv
SUPPORT_DEEPSEEK_API_KEY=
SUPPORT_DEEPSEEK_BASE_URL=https://api.deepseek.com
SUPPORT_DEEPSEEK_MODEL=deepseek-flash
SUPPORT_LLM_MAX_TOKENS=1024
```

填写自己的密钥，模型名改为服务商实际可用且支持工具调用的模型。样例是本地案例配置，不保证所有账户均提供该模型。

```powershell
.\.venv\Scripts\python.exe -m uvicorn main:app --reload --host 127.0.0.1 --port 8010
```

Rust 当前固定请求 `http://127.0.0.1:8010`，Python 需与 Rust 在同一主机/网络命名空间。访问 `http://127.0.0.1:8010/health` 检查服务；`model_configured=true` 只说明已配置客户端，仍需实际提问验证密钥、余额和模型可用性。

不启动 Python 时，账号、游戏和后台等独立模块仍可运行；AI 回复会降级提示。Python 接口未设置内部认证，应仅监听本机；知识文件在启动时加载，修改手册后需重启 Python。

### 7. 验证首次使用流程

使用合成测试数据完成以下检查：注册登录 → 打开资产/签到页面 → 选择档位进入牌桌 → 查看牌局与流水 → 提问操作规则 → 查询本人积分 → 输入“人工” → 管理员回复并恢复 AI。

多人牌桌需要多个独立账号/浏览器会话。新账号的可用积分取决于配置和实际记录，不能假定注册后一定有买入额度。真实收款图片不随仓库发布，图片入口未配置时会提示不可用，不影响独立演示游戏与客服模块。

## 环境变量

### Rust 后端：由终端或进程管理器注入

| 变量 | 用途 / 默认值 |
| --- | --- |
| `DATABASE_URL` | PostgreSQL 连接；完整平台必需，密码须 URL 编码 |
| `ADMIN_TOKEN` | 管理端与管理员 API 认证；自行生成长随机值 |
| `BIND_ADDR` | 默认 `127.0.0.1:8000` |
| `CORS_ORIGINS` | 逗号分隔允许的前端来源；默认本机 5173，部署后改为实际域名 |
| `RESEND_API_KEY` | 注册/找回密码的邮件 API 密钥 |
| `EMAIL_CODE_SECRET` | 验证码保护密钥，至少 32 字符 |
| `RATE_LIMIT_REQUESTS` / `RATE_LIMIT_WINDOW_SECONDS` | 普通请求进程内限流，默认 60 / 60 |
| `SUPPORT_RATE_LIMIT_REQUESTS` / `SUPPORT_RATE_LIMIT_WINDOW_SECONDS` | 客服相关请求独立限流，默认 600 / 60 |
| `RUST_LOG` | 可选日志过滤设置 |

根模板中保留的 `EXCHANGE_*` 属于历史可选兑换模块，当前默认启动不需要配置。前端 API 地址来自 `window.location.origin`，WebSocket 使用同源 `/ws`，不需要把后端密钥放入 `VITE_*` 变量。

### Python 客服：读取 `ai-service/.env` 或进程环境

| 变量 | 用途 / 默认值 |
| --- | --- |
| `SUPPORT_DEEPSEEK_API_KEY` | 模型密钥，本机填写 |
| `SUPPORT_DEEPSEEK_BASE_URL` | 默认 `https://api.deepseek.com`，只使用受信任的模型服务商 |
| `SUPPORT_DEEPSEEK_MODEL` | 默认 `deepseek-flash`，按账户实际支持的模型调整 |
| `SUPPORT_LLM_MAX_TOKENS` | 默认 1024，允许 128–4096；回答仍需通过字符长度校验 |

## 构建与服务器部署

支持在 Linux 直接运行 Rust 可执行文件和 Python 服务，并由 Nginx 提供前端静态文件与同源反向代理，**不要求 Docker**。部署示例、systemd、Nginx、备份与回滚步骤见[完整部署指南](docs/deployment.md)。Linux 步骤是依据代码整理的部署方案，尚未在干净 Linux 机器完成实测。

Windows 本地构建（每段从仓库根目录分别执行）：

```powershell
Set-Location backend
cargo build --release
# 默认产物：backend/target/release/fengyue_texas_backend.exe
# 如设置了 CARGO_TARGET_DIR，以该目录为准。
```

```powershell
Set-Location frontend
npm.cmd ci
npm.cmd run build
# 产物：frontend/dist/
```

前端构建产物必须由配置了 `/api` 和 `/ws` 代理的 Web 服务器托管。`npm.cmd run preview -- --port 4173` 仅用于静态渲染预览；当前 Vite 配置没有为 preview 设置业务代理，不能当作完整部署。

Rust 的 `.exe` 只包含后端程序，不包含 PostgreSQL、前端静态服务器和 Python 环境。渠道图片目前按编译时源码目录查找，仅复制二进制不会带上这些资源；迁移注意事项见部署指南。

## 主要接口

以下只列入口，完整路由以 [backend/src/api/mod.rs](backend/src/api/mod.rs) 为准。玩家接口检查登录会话，管理员接口检查管理员令牌；Python 接口仅供受信任本机服务访问。

| 模块 | 代表性 HTTP / WebSocket 路径 |
| --- | --- |
| 状态 | `/api/health`、`/api/health/live`、`/api/health/ready`、`/api/metrics` |
| 账号 | `/api/auth/email-code`、`/api/auth/register`、`/api/auth/login`、`/api/auth/password-reset`、`/api/me` |
| 大厅与牌局 | `/api/tables`、`/api/matchmaking/quick-join`、`/api/me/hands`、`/api/hands/{hand_id}` |
| 资产 | `/api/me/wallet/summary`、`/api/me/ledger`、`/api/me/recharge/orders` |
| 人工申请 | `/api/exchange/recharge`、`/api/exchange/withdraw` |
| 运营 | `/api/operations/summary`、`/api/operations/checkin`、`/api/operations/invites` |
| 管理 | `/api/admin/users`、`/api/admin/recharge/orders`、`/api/admin/rake/settings`、`/api/admin/audit-logs` |
| 客服 | `/api/support/conversations`、`/api/support/me/recharges`、`/api/support/me/balance`、`/api/support/me/games` |
| 人工接待 | `/api/admin/support/conversations`、`/api/admin/support/ai-preview` |
| 实时连接 | `/ws/tables/{table_id}`、`/ws/support/{conversation_id}`、`/ws/admin/support/{conversation_id}` |
| Python 本机接口 | `:8010/health`、`:8010/support/answer`、`:8010/support/route`、`:8010/docs` |

充值/下分接口可携带 `Idempotency-Key`，同一业务请求重试时复用该值，避免重复申请或扣分。优先走前端同源代理；跨域直连时还需另行处理该自定义头的 CORS 许可。

## 测试与评测

每组命令均从仓库根目录分别执行：

```powershell
Set-Location backend
cargo check --all-targets
cargo test
```

```powershell
Set-Location frontend
npm.cmd run build
```

```powershell
Set-Location ai-service
# 离线测试：模拟模型，不产生模型调用费用。
.\.venv\Scripts\python.exe -X utf8 -m unittest -v test_support

# 以下需要 Python 服务和可用模型，会产生实际调用费用。
.\.venv\Scripts\python.exe -X utf8 evaluate_support.py --url http://127.0.0.1:8010 --cases evals/support_cases_v3.jsonl
.\.venv\Scripts\python.exe -X utf8 evaluate_support_routes.py
```

当前知识回归使用 v3 的 30 题；不传 `--cases` 时脚本仍默认旧 v2。题库已提交，无需重新执行拒绝覆盖已有文件的 `build_support_cases_v3.py`。

2026-12-07 已记录的本机检查：Rust **57 通过、4 忽略**，Python 离线 **16 通过**，前端类型检查与构建通过。已有知识回归记录 **30/30 自动检查、18/18 来源标识通过**，工具分流 **14/14**。本次 README 扩展只做文档核对，没有重新付费运行模型评测；这些数字也不代表全部语义正确或生产容量达标。见[验收记录](docs/support-acceptance.md)与[脱敏评测摘要](docs/evidence/support-evaluation-summary.json)。

`scripts/` 中还保留浏览器、HTTP、WebSocket 冒烟及数据库恢复检查。旧 `api_smoke.ps1`、`websocket_smoke.ps1` 的注册方式与当前邮箱验证码流程不同，需适配后才能作为完整回归；不要照历史说明直接认定它们全部可用。`browser_smoke.ps1` 仅检查桌面/移动静态渲染，不代替登录、多人对局或客服端到端验收。

## 限制与常见问题

- **后端能启动，注册或客服却失败：**先检查 `DATABASE_URL` 是否在同一终端生效，以及 `/api/health/ready`；再检查邮件配置或 Python 服务。
- **管理员显示令牌无效：**使用当前 Rust 进程实际读取的 `ADMIN_TOKEN`，修改环境变量后需在对应终端重新启动该进程。
- **前端页面正常但接口/实时连接失败：**检查同源 `/api` 与 `/ws` 代理及 WebSocket Upgrade 配置；静态 preview 不包含业务代理。
- **重启后牌局记录为空：**完整手牌历史与牌桌目前保存在内存；数据库账本不会自动还原完整对局。发布重启需提前处理活跃牌桌，不能直接横向扩展多个 Rust 实例。
- **AI 超时或无法回答：**保留明确降级提示，用户自行选择人工；知识问答整体预算 22 秒，Rust 完整客服处理预算 28 秒。最多一次输出重试不保证每次成功。
- **工具查询范围有限：**一次最多选一个工具，查询最近记录；不是任意 SQL、全部历史收益或跨用户查询。
- **来源标识不等于逐句证据：**当前知识全文上下文与自动检查不能保证所有表述都有完整引用。
- **同步与性能：**玩家客服消息/状态走 WebSocket，管理员会话列表仍有 5 秒刷新；限流与牌桌都是进程内状态，未做多实例和容量验收。
- **业务与发布边界：**签到、邀请等规则还需针对目标运行环境验证；公开源码不包含真实账户数据、收款图片与凭证。没有自动核验真实到账或自动完成付款的能力。
- **上线工作：**内部认证、完整牌局持久化、共享限流、长期监控、成本与并发测试、Linux 干净机器复现仍需补齐。

## 开发与项目文档

历史开发说明中仍适用的依赖、数据库、注册邮件、启动、构建、健康检查和脚本说明已合并到本页与部署指南；旧路径和过时命令不再作为新环境安装入口。

| 文档 | 用途 |
| --- | --- |
| [部署指南](docs/deployment.md) | Windows 构建、Linux 同机部署、Nginx/systemd、备份与回滚 |
| [平台开发说明](docs/platform-development.md) | 历史说明合并索引、开发入口与脚本兼容性 |
| [Rust 迁移记录](docs/rust_migration.md) | 历史技术迁移背景 |
| [运维说明](docs/operations.md) | 健康检查、监控、数据库备份与恢复 |
| [WebSocket 协议](docs/websocket_protocol.md) | 实时牌桌消息 |
| [玩家操作手册](ai-service/knowledge/player_guide.md) | 账号、资产、活动、游戏和客服操作 |
| [手册依据与已知差异](docs/player_guide_sources.md) | 操作手册与代码的对应依据 |
| [客服架构](docs/support-architecture.md) | 模型服务、工具、会话状态及权限 |
| [客服验收](docs/support-acceptance.md) | 回归命令、结果与失败分析 |
| [GitHub 项目介绍](docs/github-project-intro.md) | 全项目 About、Topics、作品集与讲解文案 |
| [GitHub 上传准备](docs/github-publishing.md) | 完整源码的公开范围、私密资料排除与历史检查 |

仓库尚未确定统一开源许可证。公开前请确认代码与素材的使用权，选择合适的 LICENSE，并审查准备发布的文件与 Git 历史。当前未完成全历史密钥扫描，也未替你创建或推送 GitHub 仓库。
