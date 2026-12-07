# 智能客服架构与技术取舍

核对日期：2026-12-07。本页描述当前代码的实际流程，不包含规划中的管理员数据助手、自动支付审核或多工具循环Agent。

## 组件与数据边界

```mermaid
flowchart LR
    U[玩家聊天界面<br/>React / TypeScript] -->|登录身份、问题| R[Rust / Axum<br/>会话归属与源消息核对]
    A[人工客服界面] -->|管理员权限| R
    R <-->|用户、申请、余额<br/>会话、消息、状态事务| DB[(PostgreSQL)]
    R -->|当前问题与近期历史<br/>不传登录令牌或用户编号| P[Python / FastAPI]
    K[固定知识文档<br/>player_guide.md + support_faq.md] --> P
    P <-->|正文生成 / Function Calling| L[OpenAI兼容模型接口]
    P -->|固定动作| R
    R --> T[只读工具白名单]
    T -->|本人余额 / 最近充值申请| DB
    T -->|本人最近已结束牌局| M[(Rust内存历史)]
    R -->|已保存消息与状态| WS[WebSocket按会话推送]
    WS --> U
    WS --> A
```

本地图示服务端口：前端5173、Rust8000、Python8010、PostgreSQL按本机配置。Vite开发代理转发HTTP与WebSocket；生产代理和分机部署未包含在本次验收。

| 层 | 承担职责 | 不交给该层的职责 |
| --- | --- | --- |
| 模型 | 理解问题、选择声明过的只读工具、根据资料组织正文 | 确定登录身份、生成SQL、修改余额、决定人工状态 |
| Python | 输入Schema、上下文构造、工具名映射、模型超时与输出校验、序列化响应 | 保存会话、访问用户业务库、执行真实支付 |
| Rust | 登录与会话归属、固定工具执行、数据库事务、人工指令、回复保存与推送 | 接受模型指定的任意用户、接口地址或查询语句 |
| 前端 | 登录后提问、历史、连接状态、引用文本、人工操作 | 将自己声明的用户编号当作查询权限 |

## 一条问题如何完成

```mermaid
sequenceDiagram
    actor Player as 玩家
    participant UI as 聊天界面
    participant Rust as Rust客服入口
    participant DB as PostgreSQL
    participant Py as Python模型服务
    participant Model as 模型
    Player->>UI: 发送问题
    UI->>Rust: HTTP或WebSocket消息
    Rust->>DB: 认证、会话归属、保存用户消息
    Rust-->>UI: 推送已保存用户消息
    Rust->>DB: 核对源消息、读取近期历史、原子领取AI任务
    alt 用户明确请求人工
        Rust->>DB: 保存提示并将会话置为pending
    else 普通知识或查询
        Rust->>Py: POST /support/route
        Py->>Model: tools + tool_choice=auto
        Model-->>Py: 工具调用或不调用工具
        Py-->>Rust: answer / query_my_recharges / query_my_balance / query_my_games
        alt 普通知识问答
            Rust->>Py: POST /support/answer
            Py->>Model: 固定文档 + 历史 + 当前问题
            Model-->>Py: 回答正文
            Py-->>Rust: 程序组装的answer与needs_human=false
        else 本人数据查询
            Rust->>Rust: 用已校验身份执行一个固定只读工具
            Rust->>Rust: 固定模板展示查询结果
        end
        Rust->>DB: 再检查会话仍为open，保存AI回复
    end
    Rust-->>UI: 推送message_created与conversation_updated
```

HTTP发送入口同时返回已经保存的AI回复，以兼容首次发送时WebSocket尚未连接的情况；WebSocket与历史使用消息编号协调展示。管理员或AI自身消息不会再次触发模型。

## 查询与知识回答

知识问答将两份文档全文传入上下文，启动时校验文件大小、非空及合计字符预算。引用是回答中的文件名和GUIDE/FAQ编号；没有独立检索召回、向量数据库或引用片段高亮系统。引用真实性仍需要逐条核对原文。

工具声明在 `ai-service/main.py`，动作映射到Rust枚举，实际读取在 `support_tools.rs`。当前工具不消费模型提供的业务参数，小型JSON参数对象会被丢弃；查询身份来自后端源消息与会话检查。未知工具、非法动作或不合法参数格式返回错误，不执行任意SQL。

| 动作 | 数据来源 | 返回范围 |
| --- | --- | --- |
| query_my_recharges | PostgreSQL exchange_orders | 本人最近最多3笔充值申请，排除下分，含是否还有更早记录 |
| query_my_balance | PostgreSQL users.chips | 本人账户可用积分，排除桌面筹码 |
| query_my_games | AppState.hand_history | 本人最近最多3手已结束牌局，按结束时间排序，仅本人筹码变化和摘要 |

一次只选择一种查询。混合请求按游戏、余额、充值排序；回复解释其他部分本次未查询。它是有限分支编排，不是模型自由连续调用多个工具的自主Agent。

## 人工接待与状态

```mermaid
stateDiagram-v2
    [*] --> open
    open --> open: 正常回答 / 查询 / 资料不足 / 模型失败
    open --> pending: 用户明确人工指令 / 管理员接管
    pending --> pending: 人工回复，AI暂停
    pending --> open: 管理员恢复AI并保存系统通知
```

图中聚焦open/pending，代码另有resolved/closed等既有状态。明确人工指令采用短语白名单；模型返回的needs_human不决定会话状态。回复不可用时提示“如需人工协助，请回复‘人工’”，当前会话保持open。普通用户消息仍会按既有机制保存并增加管理员未读数，**保持open不等于管理员列表看不到消息**，也不等于所有后台刷新都停止。

管理员恢复AI时，在事务内保存固定系统通知“本次人工服务已结束，很高兴为您服务。”并改变状态，提交后才推送；恢复后只响应新问题。状态推送复用已有连接，玩家端没有额外的5秒状态轮询；管理员会话列表现有5秒刷新仍存在。

## 可靠性设计

- `claim_support_ai`以源消息原子领取处理资格，避免重复消息重复触发模型；AI回复另有源消息关联的唯一键。
- `finish_support_ai`保存前锁定、再检查会话状态；等待模型期间人工接管后，AI不再插话。
- 模型正文非空且不超过1000字符；截断回答不展示。Python构造Pydantic对象，JSON转义由程序负责。
- Python每次模型流程总预算22秒，网络请求20秒，SDK自动重试关闭，输出异常最多重试一次。
- Rust分流等待8秒；完整分流加后续查询/回答共享28秒；数据库查询另有3秒时限。具体请求可能更早失败，不能把上限理解成固定耗时。
- 错误日志使用固定分类、尝试次数和服务生成的请求编号，不打印客服正文或上游错误原文。WebSocket现有URL令牌仍需在访问日志中脱敏。

## 为什么这样划分

| 取舍 | 收益 | 代价或限制 |
| --- | --- | --- |
| Rust掌握身份和工具执行 | 模型不能通过参数越权指定他人数据 | 新增工具要同步两端协议 |
| 正文与JSON协议分离 | 避免正确中文正文因非JSON而失败 | 结构正确不保证语义正确 |
| 查询结果用固定模板 | 数值和状态保持数据库原值 | 不支持自由分析多种结果 |
| 两份文档全文上下文 | 实现简单、适合小知识库 | 文档扩大后应再评估检索方案与成本 |
| 用户主动人工指令 | 用户可继续提问，故障不自动中断AI接待 | 需要清楚提示入口并维护短语白名单 |

待改进项：多实例共享限流和消息状态、内部服务认证、牌局持久化、语义评审、成本计量与并发测试。当前图不表示这些能力已经具备。
