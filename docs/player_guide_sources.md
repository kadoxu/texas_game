# 玩家手册维护与来源核对

日期：2026-12-07。玩家可用手册位于 `ai-service/knowledge/player_guide.md`。本文件供维护者使用，不加入客服知识加载范围。

## 核对来源

| 手册范围 | 当前代码依据 |
| --- | --- |
| 邮箱登录、注册、找回密码 | `backend/src/api/auth.rs`、`backend/src/api/email_auth.rs`、`frontend/src/App.tsx` 的 `TestAuthModal` |
| 资产窗口与筛选、流水分组 | `frontend/src/App.tsx` 的 `AssetModal`、`buildAssetLedgerItems`、`matchesAssetItemFilter`；`backend/src/api/wallet.rs` |
| 充值、下分、凭证校验 | `RechargeModal`、`WithdrawModal`、`submitRechargeRequest`、`submitWithdrawRequest`；`backend/src/api/exchange.rs` |
| 提交扣分、审核通过入账、拒绝退款 | `backend/src/db.rs` 的 `create_recharge_order`、`create_withdraw_order`、`admin_update_exchange_order_status` |
| 签到、日历、奖励 | `OperationsModal`；`backend/src/api/operations.rs` 的 `checkin`、`checkins`、`summary` |
| 邀请、首次充值返利、领取 | `InvitePanel`；`operations.rs` 的 `invites`、`process_recharge_rebate`、`claim_invite_rebate`；`email_auth.rs` 注册绑定 |
| 规则和大小比较 | `RulesModal`、`backend/src/poker/hand_evaluator.rs` |
| 买入、补码、时限、离桌 | `backend/src/ws/gateway.rs`、`backend/src/poker/engine.rs`；`ActionBarV2` |
| 主边池、抽水、整数余数 | `backend/src/poker/pot.rs`、`backend/src/poker/settlement.rs` |
| 牌局历史来源 | `backend/src/api/lobby.rs::get_my_hands`、`backend/src/poker/history.rs` |
| 人工恢复、系统通知 | `backend/src/api/support.rs`、`backend/src/api/support_ai.rs`、`backend/src/ws/support.rs`、`backend/src/db.rs` |

## 避免误写的边界

1. 个人收款、外部支付到账自动查询尚未接入；积分不等于人民币，不发布猜测的兑换比例、链网络、地址和手续费。
2. 可配置奖励、邀请比例与限额、抽水不写死为默认值或截图值。普通玩家接口未返回全部活动条件，手册不能伪装为运行时配置查询。
3. 截至本次核对，客服尚无用户业务查询工具；手册GUIDE-034保留这一限制。接入工具后需同步更新FAQ-001、提示词及评测。
4. 当前玩家页隐藏电脑对战切换、部分ODIN兑换入口，后端存在代码不代表玩家实际可操作。
5. 资产列表有加载窗口、分组合并与余额回退逻辑，累计条数及条目“余额”不保证是完整历史账本的独立审计口径。
6. 说明长度后端使用Rust字符串字节长度，不承诺1000个中文字符。昵称也有字节长度校验，手册不写成40个汉字。

## 发现但本次不修改的实现问题

- 签到连续计数：`checkin()` 在昨天签到时用全历史的 `MAX(consecutive_days)+1`，不是读取昨天那一行的计数。中断后再次连续时可能沿用更早最高值，不能在玩家手册承诺精确“连续第7天”判定。本次只说明奖励以实际结果为准；此缺陷需要后续代码修复和断签场景测试。
- 邀请返利领取：`claim_invite_rebate()` 先汇总pending再更新，没有专门串行化领取的锁；不应据手册宣称并发幂等验收已完成。返利上限与首次判定也需要并发专项验证。
- 充值审核与 `process_recharge_rebate()` 不是同一事务，返利异常时可能已完成充值但未生成返利；手册引导人工核对，不承诺一定同时到账。
- 牌局历史来自内存，不能以数据库账户持久化推断逐手记录已持久化。

## 加载与验证

创建本文时，`main.py` 仍仅加载 `support_faq.md`，没有 `load_support_knowledge()` 多文档加载函数。本次只新增文档，没有替用户改写Python代码或重启服务。需要按聊天中的步骤将两份文件加载后主动重启Python，才会用于客服回答。

玩家手册设计为低于20000字符的小文档，连同FAQ整体加载。资料增多时应切分检索，不无限扩展每次模型输入。文档中条款编号GUIDE-001～035供引用核对；目前引用标识尚未由程序逐条核验。

人工验证建议：签到能否补签、待入账返利如何领取、下分失败如何返还、充值是否即时增加积分、花色能否决胜、短码全下的边池资格、牌局历史能否证明全部未参加、客服能否实际查询本人订单。既有8题回归不能覆盖新增全部手册内容。
