# WebSocket 牌桌协议

牌桌连接地址：

```text
ws://127.0.0.1:8000/ws/tables/{table_id}?token={login_token}
```

WebSocket 握手必须携带登录接口返回的 Token。服务端会从 Token 解析当前用户，并把连接绑定到该用户；客户端消息里的 `player_id` 不再作为可信身份来源。`buy_in` 仍由客户端提交，但服务端会按牌桌范围和账户余额校验。

## 客户端消息

### join_table

玩家入座。当前 MVP 策略是满 2 人自动开局。

如果当前牌桌已经有一手牌正在进行，新加入玩家会入座为 `waiting`，不会拿到本手底牌，也不能参与当前手行动；等下一手 `start_hand` 时自动参与。

```json
{
  "type": "join_table",
  "buy_in": 200
}
```

### act

玩家执行动作。

```json
{
  "type": "act",
  "action": "call"
}
```

支持的 `action`：

- `fold`：弃牌
- `check`：过牌
- `call`：跟注
- `bet`：当前街无人下注时下注
- `raise`：当前街已有下注时加注

`bet` / `raise` 需要带 `amount`，这里的 `amount` 表示该玩家本轮目标总下注额，不是增量。

```json
{
  "type": "act",
  "action": "raise",
  "amount": 60
}
```

### reconnect

玩家断线后重连，服务端会返回一条 `state_sync`。

```json
{
  "type": "reconnect"
}
```

### state_sync

主动请求当前牌桌状态。

```json
{
  "type": "state_sync"
}
```

### timeout_action

当前行动玩家超时后执行自动动作。

面对下注时自动 `fold`，没有下注压力时自动 `check`。

```json
{
  "type": "timeout_action"
}
```

### start_next_hand

当前手牌结束后，开始下一手。牌桌仍满足 2 人及以上时可用。

```json
{
  "type": "start_next_hand"
}
```

## 服务端消息

### table_joined

玩家入座后广播。

```json
{
  "type": "table_joined",
  "table_id": "demo",
  "player_id": "p1",
  "state": {}
}
```

### action_applied

动作成功后广播。

```json
{
  "type": "action_applied",
  "table_id": "demo",
  "result": {
    "action": "call",
    "amount": 20,
    "actor": "p1",
    "street": "flop",
    "next_to_act": 2,
    "hand_complete": false
  },
  "state": {}
}
```

### presence_update

玩家连接状态变化后广播。

```json
{
  "type": "presence_update",
  "table_id": "demo",
  "player_id": "p1",
  "connected": false,
  "state": {}
}
```

### hand_started

下一手开始后广播。

```json
{
  "type": "hand_started",
  "table_id": "demo",
  "state": {}
}
```

### state_sync

返回给指定玩家的当前状态。

```json
{
  "type": "state_sync",
  "table_id": "demo",
  "player_id": "p1",
  "state": {}
}
```

### error

消息格式或业务规则错误。

```json
{
  "type": "error",
  "table_id": "demo",
  "message": "not this player's turn"
}
```

## HTTP 辅助接口

这些接口主要服务前端大厅、调试和刷新恢复。

```text
GET /api/tables
GET /api/tables/{table_id}
```

`GET /api/tables` 返回当前内存牌桌摘要。

`GET /api/tables/{table_id}` 返回指定牌桌公共状态，不包含任何玩家底牌。

## state 字段

`state` 是前端渲染牌桌的核心数据。

关键字段：

- `table_id`：牌桌 ID
- `hand_id`：当前手牌 ID
- `hand_active`：当前是否有正在进行的一手牌
- `button_seat`：按钮位座位号
- `acting_seat`：当前行动座位号，结算后为 `null`
- `current_bet`：当前街最高下注额
- `small_blind` / `big_blind`：大小盲
- `street`：`preflop`、`flop`、`turn`、`river`、`showdown`
- `board`：公共牌数组，例如 `["AS", "KD", "7C"]`
- `deck_remaining`：剩余牌数
- `players`：玩家状态列表
- `pots`：主池、边池和返还层
- `settlement`：摊牌结算结果，未结算时为 `null`
- `last_action`：最近一次动作摘要

`players[].hole_cards` 是私有信息：服务端会按连接玩家定制状态，只给本人返回自己的两张底牌，其他玩家的 `hole_cards` 为空数组。

## 前端最小联调流程

1. 两个用户分别登录，拿到各自的 `token`。
2. 建立两个 WebSocket 连接到同一个 `table_id`，URL 中分别携带自己的 `token`。
3. 分别发送 `join_table`。
4. 收到 `table_joined` 后渲染座位、筹码、按钮位、盲注、底牌。
5. 根据 `state.acting_seat` 找到当前行动玩家。
6. 发送 `act`。
7. 每次收到 `action_applied` 后，用新的 `state` 重新渲染整张桌子。
8. 断线后重新连接同一个 URL，再发送 `reconnect`，收到 `state_sync` 后恢复 UI。
9. 当 `state.street === "showdown"` 且 `state.settlement !== null` 时展示赢家和派奖。

## 客服接待状态推送

客服继续使用已有 `/ws/support/:conversation_id` 与 `/ws/admin/support/:conversation_id` 连接。用户必须属于该会话，管理员使用一次性票据；状态只推送给该会话的已授权连接。

- `message_created`：`message.sender_type` 可以是 `user`、`admin`、`ai` 或 `system`。系统通知不触发AI，也不触发管理员消息导致的人工接管。
- `conversation_updated`：包含 `conversation` 的最新状态和公共会话元数据。`open` 允许AI接待新消息，`pending` 暂停AI。前端接收后更新提示，不为用户新增定时轮询。

管理员调用 `POST /api/admin/support/conversations/:conversation_id/status`，请求 `{"status":"open"}`。从 `pending` 恢复时，后端在同一事务内修改状态、保存“本次人工服务已结束，很高兴为您服务。”并增加用户未读数。事务提交后，发送系统消息与状态事件。HTTP返回 `conversation` 和可空的 `message`，供管理员页面在连接尚未建立时合并显示。

重复恢复已经是 `open` 的会话不会新增结束通知。保存通知失败时事务回滚，不会出现状态已恢复而通知未保存。离线用户重开窗口时从历史读取通知；连接成功后只补读一次会话及历史，覆盖初次HTTP发送与WebSocket建立之间的空隙。本版本不会保证离线时实时收到通知，或自动重连；连接失效时页面提示重新打开窗口。

这次没有改变原有管理员会话列表的刷新策略，也没有引入后台任务或模型调用。既有多请求AI生成的版本隔离与跨进程推送仍需另行完善。

验证：前端 `npm.cmd run build`，后端 `cargo test`。数据库专项测试默认忽略，需在隔离测试库下显式设置 `SUPPORT_TEST_DATABASE_URL`，执行：

```powershell
cargo test resume_ai_is_atomic_idempotent_and_pushed_to_its_conversation -- --ignored
```

专项测试只使用单连接临时表，覆盖重复恢复、通知历史、未读数、失败回滚，以及两端接收和其他会话隔离。2026-12-07已在独立临时PostgreSQL实例完成，未操作业务数据库。
