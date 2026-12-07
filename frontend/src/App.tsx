import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { useLayoutEffect } from "react";
import { BookOpen, Check, ChevronLeft, ChevronRight, CircleDot, Clipboard, Clock3, ExternalLink, History, LogOut, MessageCircle, RotateCcw, Send, Wifi, WifiOff, X, Zap } from "lucide-react";
// 暂停 OKX/Odin 钱包登录。恢复时取消下面注释并重新启用登录入口。
// import { connectOdinWithOkx } from "./odin";
import type {
  AdminAdjustResponse,
  AdminExchangeListResponse,
  AdminExchangeUpdateResponse,
  ExchangeSettings,
  RakeSettings,
  RakeStats,
  AdminAuditLog,
  AdminStatsResponse,
  AdminUserLedgerResponse,
  AdminUserListResponse,
  AuthUser,
  HandHistoryDetail,
  HandHistoryListResponse,
  HandHistorySummary,
  LedgerEntry,
  LedgerListResponse,
  LobbyTable,
  PlayerState,
  Settlement,
  ServerMessage,
  TableState,
  ExchangeOrder,
  WalletSummary,
  WalletSummaryResponse
  ,SupportConversation,
  SupportMessage
} from "./types";

function beijingDate(date: Date) {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Shanghai",
    year: "numeric",
    month: "2-digit",
    day: "2-digit"
  }).formatToParts(date);
  const values = Object.fromEntries(parts.map((part) => [part.type, part.value]));
  return `${values.year}-${values.month}-${values.day}`;
}

function getDefaultWsBaseUrl() {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  // 通过前端代理转发 WebSocket，外网只需暴露一个前端地址。
  return `${protocol}//${window.location.host}/ws/tables`;
}

function getSupportWsBaseUrl() {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${protocol}//${window.location.host}/ws`;
}

function getApiBaseUrl() {
  // API 与页面使用同源地址，避免外网测试时额外暴露 8000 端口。
  return `${window.location.origin}/api`;
}

type ConnectionStatus = "idle" | "connecting" | "connected" | "closed";
type Screen = "admin" | "lobby" | "table";
type LobbyTab = "match" | "bot" | "history" | "ledger";
type BotDifficulty = "easy" | "normal" | "hard" | "expert";
type BotCount = 1 | 3 | 5;
type PaymentChannel = "wechat" | "alipay" | "usdt";
type AdminRechargeStatusFilter = "" | "completed" | "failed" | "pending";
type AdminRechargeFilters = { status: AdminRechargeStatusFilter; user: string; date: string };
type AdminReasonModalState = {
  order: ExchangeOrder;
  status: ExchangeOrder["status"];
  value: string;
} | null;
type BlindOption = { label: string; smallBlind: number; bigBlind: number };
type SeatView = { player: PlayerState | null; position: number; label: string };
type SeatMarker = "D" | "SB" | "BB" | null;
type SeatActionBadge = { label: string; tone: "danger" | "green" | "gold" | "blue" | "cyan" } | null;
type BetAnimation = { id: number; playerId: string; amount: number };
type PotCollectAnimation = { id: number; playerId: string; amount: number };
type SettlementAward = Settlement["awards"][number];
type SettlementWinnerInfo = {
  player_id: string;
  display_name: string;
  seat_no: number;
  hole_cards: string[];
  best_cards: string[];
  hand_name: string | null;
  amount: number;
  awardIndex: number;
};

function normalizeDateFilter(value: string) {
  const trimmed = value.trim().replace(/\//g, "-");
  const match = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(trimmed);
  if (!match) return "";
  const [, year, month, day] = match;
  const monthNumber = Number(month);
  const dayNumber = Number(day);
  if (monthNumber < 1 || monthNumber > 12 || dayNumber < 1 || dayNumber > 31) return "";
  return `${year}-${String(monthNumber).padStart(2, "0")}-${String(dayNumber).padStart(2, "0")}`;
}

function toLocalDateValue(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "";
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function matchesRechargeFilters(order: ExchangeOrder, filters?: AdminRechargeFilters) {
  const status = filters?.status ?? "";
  const user = filters?.user.trim().toLowerCase();
  const date = normalizeDateFilter(filters?.date.trim() ?? "");
  if (status && order.status !== status) return false;
  if (user) {
    const nickname = order.nickname?.toLowerCase() ?? "";
    const username = order.username?.toLowerCase() ?? "";
    if (!nickname.includes(user) && !username.includes(user)) return false;
  }
  if (date && toLocalDateValue(order.created_at) !== date) return false;
  return true;
}

function translateAuthError(message: string, mode: "login" | "register") {
  const normalized = message.trim().toLowerCase();
  if (!normalized) return mode === "login" ? "登录失败，请检查账号和密码" : "注册失败，请检查填写的信息";
  if (normalized.includes("username already exists")) return "用户名已存在，请更换用户名";
  if (normalized.includes("username must be at least")) return "用户名至少需要 2 个字符";
  if (normalized.includes("username cannot be empty")) return "请输入用户名";
  if (normalized.includes("password must be at least")) return "密码至少需要 8 个字符";
  if (normalized.includes("password cannot be empty")) return "请输入密码";
  if (normalized.includes("nickname cannot be empty")) return "请输入昵称";
  if (normalized.includes("invalid invite code")) return "邀请码无效，请检查后重试";
  if (normalized.includes("failed to validate invite code")) return "邀请码验证失败，请稍后重试";
  if (normalized.includes("failed to bind invite code")) return "邀请码绑定失败，请稍后重试";
  if (normalized.includes("invite code requires postgresql")) return "当前服务暂不支持邀请码注册";
  if (normalized.includes("invalid username or password") || normalized.includes("invalid credentials")) {
    return "邮箱或密码错误";
  }
  if (normalized.includes("failed to hash password")) return "注册失败，请稍后重试";
  if (normalized.includes("failed to check username")) return "注册失败，请稍后重试";
  if (normalized.includes("request failed")) return mode === "login" ? "登录请求失败，请稍后重试" : "注册请求失败，请稍后重试";
  if (/[a-z]/i.test(message)) return mode === "login" ? "登录失败，请稍后重试" : "注册失败，请稍后重试";
  return message;
}

function translateOperationError(message: string, fallback: string) {
  const normalized = message.trim().toLowerCase();
  if (!normalized) return fallback;
  if (normalized.includes("insufficient") || normalized.includes("not enough")) return "余额不足，无法完成操作";
  if (normalized.includes("amount") && normalized.includes("positive")) return "请输入大于 0 的积分数量";
  if (normalized.includes("request failed")) return fallback;
  return /[a-z]/i.test(message) ? fallback : message;
}

type SettlementPotAnimation = {
  id: number;
  winnerId: string;
  amount: number;
  fromX: number;
  fromY: number;
  moveX: number;
  moveY: number;
};
type ShowdownRevealAnimation = {
  id: number;
  playerId: string;
  displayName: string;
  holeCards: string[];
  bestCards: string[];
  handName: string | null;
};
type ActionToastContent = { label: string; tone: "danger" | "green" | "gold" | "blue" | "cyan" };
type ActionToast = { id: number; playerId: string } & ActionToastContent;
type CountdownBase = {
  remainingMs: number;
  baseRemainingMs?: number;
  receivedAt: number;
  kind: "action" | "initial_start" | "settlement_restart";
  startsAtMs?: number | null;
};
type CountdownDisplay = {
  seconds: number;
  phase: "action" | "time_bank" | "initial_start" | "settlement_restart";
};
type RebuyPrompt = { handId: string; buyIn: number; minBuyIn: number; maxBuyIn: number; deadlineAt: number };
type SoundName = "deal" | "fold" | "check" | "call" | "raise" | "all_in" | "chip_collect" | "showdown" | "win";
type AssetLedgerItem =
  | { type: "entry"; entry: LedgerEntry }
  | { type: "recharge_request"; order: ExchangeOrder; balanceAfter: number | null }
  | {
      type: "game";
      id: string;
      tableId: string | null;
      handId: string | null;
      buyIn: number;
      cashOut: number;
      net: number;
      balanceAfter: number;
      createdAt: string;
    };

const blindOptions: BlindOption[] = [
  { label: "新手桌 10/20", smallBlind: 10, bigBlind: 20 },
  { label: "进阶桌 50/100", smallBlind: 50, bigBlind: 100 },
  { label: "高手桌 100/200", smallBlind: 100, bigBlind: 200 }
];
const rechargePointOptions = [25, 50, 100, 150, 200, 250, 300, 350, 400, 450, 500, 1000, 1500, 2000, 2500, 3000];

const SHOWDOWN_CARD_FLIP_MS = 850;
const ALL_IN_SHOWDOWN_PRE_RUNOUT_WAIT_MS = 500;
const SHOWDOWN_HIGHLIGHT_WAIT_MS = 1000;
const SHOWDOWN_HIGHLIGHT_MS = 720;
const SHOWDOWN_POT_WAIT_MS = 1000;
const BOARD_REVEAL_STAGGER_MS = 140;
const BOARD_REVEAL_ANIMATION_MS = 720;
const BOARD_REVEAL_BUFFER_MS = 220;
const SETTLEMENT_POT_DISPLAY_LEAD_MS = 240;
const SETTLEMENT_STACK_BOOST_DELAY_MS = 1640;
const SETTLEMENT_STACK_BOOST_MS = 1240;
const SETTLEMENT_RESULT_WAIT_MS = 1000;
const REBUY_PROMPT_TIMEOUT_MS = 10_000;

const cardSuitMap: Record<string, string> = { S: "♠", H: "♥", D: "♦", C: "♣" };

const handNameMap: Record<string, string> = {
  high_card: "高牌",
  pair: "一对",
  two_pair: "两对",
  three_of_a_kind: "三条",
  straight: "顺子",
  flush: "同花",
  full_house: "葫芦",
  four_of_a_kind: "四条",
  straight_flush: "同花顺",
  royal_flush: "皇家同花顺"
};

export function App() {
  const apiBaseUrl = useMemo(getApiBaseUrl, []);
  // 普通地址直接进入大厅，后台使用独立的 /admin 地址，不在用户界面暴露入口。
  const [screen, setScreen] = useState<Screen>(() => (
    window.location.pathname.replace(/\/+$/, "") === "/admin" ? "admin" : "lobby"
  ));
  const [lobbyTab, setLobbyTab] = useState<LobbyTab>("match");
  const [testAuthOpen, setTestAuthOpen] = useState(() => Boolean(new URLSearchParams(window.location.search).get("invite")) && !localStorage.getItem("texas_token"));
  const [testAuthMode, setTestAuthMode] = useState<"login" | "register">(() => new URLSearchParams(window.location.search).get("invite") ? "register" : "login");
  const [testUsername, setTestUsername] = useState("");
  const [testPassword, setTestPassword] = useState("");
  const [testNickname, setTestNickname] = useState("");
  const [testInviteCode, setTestInviteCode] = useState(() => new URLSearchParams(window.location.search).get("invite") ?? "");
  const [emailCode, setEmailCode] = useState("");
  const [emailCodeSending, setEmailCodeSending] = useState(false);
  const [emailCodeSentAt, setEmailCodeSentAt] = useState(0);
  const [emailCodeCooldown, setEmailCodeCooldown] = useState(0);
  const [authError, setAuthError] = useState("");
  const [authSuccess, setAuthSuccess] = useState("");
  useEffect(() => {
    if (!emailCodeSentAt) return;
    const update = () => setEmailCodeCooldown(Math.max(0, Math.ceil((60_000 - (Date.now() - emailCodeSentAt)) / 1000)));
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [emailCodeSentAt]);
  const [token, setToken] = useState(() => localStorage.getItem("texas_token") ?? "");
  const [user, setUser] = useState<AuthUser | null>(null);
  const [adminToken, setAdminToken] = useState(() => localStorage.getItem("texas_admin_token") ?? "");
  const [adminAuthReady, setAdminAuthReady] = useState(() => Boolean(localStorage.getItem("texas_admin_token")?.trim()));
  const [adminUsers, setAdminUsers] = useState<AuthUser[]>([]);
  const [adminUsersLoading, setAdminUsersLoading] = useState(false);
  const [adminError, setAdminError] = useState("");
  const [adminUsersTotal, setAdminUsersTotal] = useState(0);
  const [adminPlayingUsers, setAdminPlayingUsers] = useState(0);
  const [adminUsersNextOffset, setAdminUsersNextOffset] = useState<number | null>(null);
  const [adminSelectedUser, setAdminSelectedUser] = useState<AuthUser | null>(null);
  const [adminLedgerEntries, setAdminLedgerEntries] = useState<LedgerEntry[]>([]);
  const [adminLedgerLoading, setAdminLedgerLoading] = useState(false);
  const [adminLedgerTotal, setAdminLedgerTotal] = useState(0);
  const [adminLedgerNextOffset, setAdminLedgerNextOffset] = useState<number | null>(null);
  const [adminAdjustAmount, setAdminAdjustAmount] = useState("1000");
  const [adminAdjustNote, setAdminAdjustNote] = useState("");
  const [adminExchangeOrders, setAdminExchangeOrders] = useState<ExchangeOrder[]>([]);
  const [adminExchangeLoading, setAdminExchangeLoading] = useState(false);
  const [adminExchangeTotal, setAdminExchangeTotal] = useState(0);
  const [adminExchangeNextOffset, setAdminExchangeNextOffset] = useState<number | null>(null);
  const [adminRechargeOrders, setAdminRechargeOrders] = useState<ExchangeOrder[]>([]);
  const [adminRechargeLoading, setAdminRechargeLoading] = useState(false);
  const [adminRechargeTotal, setAdminRechargeTotal] = useState(0);
  const [adminRechargeNextOffset, setAdminRechargeNextOffset] = useState<number | null>(null);
  const [adminCouponOrders, setAdminCouponOrders] = useState<ExchangeOrder[]>([]);
  const [adminCouponLoading, setAdminCouponLoading] = useState(false);
  const [adminCouponTotal, setAdminCouponTotal] = useState(0);
  const [adminCouponNextOffset, setAdminCouponNextOffset] = useState<number | null>(null);
  const [adminReasonModal, setAdminReasonModal] = useState<AdminReasonModalState>(null);
  const [adminExchangeSettings, setAdminExchangeSettings] = useState<ExchangeSettings | null>(null);
  const [adminSettingsLoading, setAdminSettingsLoading] = useState(false);
  const [adminSettingsSaving, setAdminSettingsSaving] = useState(false);
  const [adminRakeSettings, setAdminRakeSettings] = useState<RakeSettings | null>(null);
  const [adminRakeSettingsSaving, setAdminRakeSettingsSaving] = useState(false);
  const [adminRakeStats, setAdminRakeStats] = useState<RakeStats | null>(null);
  const [adminRakeStatsFilters, setAdminRakeStatsFilters] = useState({ date: toLocalDateInput(new Date()) });
  const [adminAuditLogs, setAdminAuditLogs] = useState<AdminAuditLog[]>([]);
  const [adminCleanupLoading, setAdminCleanupLoading] = useState(false);
  const [selectedBlind, setSelectedBlind] = useState(blindOptions[0]);
  const [selectedBuyIn, setSelectedBuyIn] = useState(getMaxBuyInForBlind(blindOptions[0]));
  const [botDifficulty, setBotDifficulty] = useState<BotDifficulty>("hard");
  const [botCount, setBotCount] = useState<BotCount>(1);
  const [tableId, setTableId] = useState("");
  const [wsBaseUrl] = useState(getDefaultWsBaseUrl());
  const [status, setStatus] = useState<ConnectionStatus>("idle");
  const [state, setState] = useState<TableState | null>(null);
  const [raiseAmount, setRaiseAmount] = useState(60);
  const [actionPending, setActionPending] = useState(false);
  const [now, setNow] = useState(() => performance.now());
  const [countdownBase, setCountdownBase] = useState<CountdownBase | null>(null);
  const [handRecords, setHandRecords] = useState<HandHistorySummary[]>([]);
  const [selectedHand, setSelectedHand] = useState<HandHistoryDetail | null>(null);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyTotal, setHistoryTotal] = useState(0);
  const [historyNextOffset, setHistoryNextOffset] = useState<number | null>(null);
  const [ledgerEntries, setLedgerEntries] = useState<LedgerEntry[]>([]);
  const [ledgerLoading, setLedgerLoading] = useState(false);
  const [ledgerTotal, setLedgerTotal] = useState(0);
  const [ledgerCreditTotal, setLedgerCreditTotal] = useState(0);
  const [ledgerDebitTotal, setLedgerDebitTotal] = useState(0);
  const [ledgerNextOffset, setLedgerNextOffset] = useState<number | null>(null);
  const [adminInviteData, setAdminInviteData] = useState<any>(null);
  const [rechargeOrders, setRechargeOrders] = useState<ExchangeOrder[]>([]);
  const [rechargeOrdersLoading, setRechargeOrdersLoading] = useState(false);
  const [rechargeOrdersTotal, setRechargeOrdersTotal] = useState(0);
  const [walletSummary, setWalletSummary] = useState<WalletSummary | null>(null);
  const [walletSummaryLoading, setWalletSummaryLoading] = useState(false);
  const [exchangeOrders, setExchangeOrders] = useState<ExchangeOrder[]>([]);
  const [exchangeLoading, setExchangeLoading] = useState(false);
  const [exchangeDirection, setExchangeDirection] = useState<ExchangeOrder["direction"]>("points_to_odin");
  const [exchangePoints, setExchangePoints] = useState("");
  const [exchangeTokenAmount, setExchangeTokenAmount] = useState("");
  const [exchangeTxId, setExchangeTxId] = useState("");
  const [exchangeModalOpen, setExchangeModalOpen] = useState(false);
  const [exchangePointsPerToken, setExchangePointsPerToken] = useState<number | null>(null);
  const [externalSiteUrl, setExternalSiteUrl] = useState("");
  const [assetModalOpen, setAssetModalOpen] = useState(false);
  const [assetTab, setAssetTab] = useState<"assets" | "recharge" | "withdraw" | "benefits" | "invite">("assets");
  const [rechargePoints, setRechargePoints] = useState("25");
  const [rechargeCouponCode, setRechargeCouponCode] = useState("");
  const [rechargeNote, setRechargeNote] = useState("");
  const [rechargeImages, setRechargeImages] = useState<string[]>([]);
  const [paymentGuideUrl, setPaymentGuideUrl] = useState("");
  const [rechargeLoading, setRechargeLoading] = useState(false);
  const [rechargeError, setRechargeError] = useState("");
  const [withdrawPoints, setWithdrawPoints] = useState("");
  const [withdrawChannel, setWithdrawChannel] = useState<PaymentChannel>("wechat");
  const [withdrawNote, setWithdrawNote] = useState("");
  const [withdrawImages, setWithdrawImages] = useState<string[]>([]);
  const [withdrawLoading, setWithdrawLoading] = useState(false);
  const [withdrawError, setWithdrawError] = useState("");
  const [assetFilter, setAssetFilter] = useState<"all" | "recharge" | "withdraw" | "game">("all");
  const [rulesOpen, setRulesOpen] = useState(false);
  const [operationsSummary, setOperationsSummary] = useState<{ invite_code: string; invite_link: string; checked_in_today: boolean; total_rewards: number } | null>(null);
  const [operationsLoading, setOperationsLoading] = useState(false);
  const [inviteData, setInviteData] = useState<{ count: number; total_rebate: number; pending_rebate: number; rate_bps: number; invites: { username: string; nickname: string; created_at: string; rebate: number; pending_rebate: number }[] } | null>(null);
  const [inviteLoading, setInviteLoading] = useState(false);
  const [inviteError, setInviteError] = useState("");
  const [checkinMonth, setCheckinMonth] = useState(() => beijingDate(new Date()).slice(0, 7));
  const [checkinDates, setCheckinDates] = useState<string[]>([]);
  const [checkinCalendarLoading, setCheckinCalendarLoading] = useState(false);
  const checkinRequestId = useRef(0);
  const [supportOpen, setSupportOpen] = useState(false);
  const [adminSupportConversations, setAdminSupportConversations] = useState<SupportConversation[]>([]);
  const [adminSupportLoading, setAdminSupportLoading] = useState(false);
  // 暂停 OKX/Odin 登录状态，后续恢复钱包功能时再启用。
  // const [odinConnecting, setOdinConnecting] = useState(false);
  const [tableHistoryOpen, setTableHistoryOpen] = useState(false);
  const [tableHistoryRecords, setTableHistoryRecords] = useState<HandHistorySummary[]>([]);
  const [tableHistorySelectedHand, setTableHistorySelectedHand] = useState<HandHistoryDetail | null>(null);
  const [tableHistoryLoading, setTableHistoryLoading] = useState(false);
  const [tableHistoryTotal, setTableHistoryTotal] = useState(0);
  const [tableHistoryNextOffset, setTableHistoryNextOffset] = useState<number | null>(null);
  const [isDealing, setIsDealing] = useState(false);
  const [boardVisible, setBoardVisible] = useState(false);
  const [visibleBoardCount, setVisibleBoardCount] = useState(0);
  const [revealingBoardIndices, setRevealingBoardIndices] = useState<number[]>([]);
  const [discardingPositions, setDiscardingPositions] = useState<number[]>([]);
  const [betAnimations, setBetAnimations] = useState<BetAnimation[]>([]);
  const [potCollectAnimations, setPotCollectAnimations] = useState<PotCollectAnimation[]>([]);
  const [settlementPotAnimations, setSettlementPotAnimations] = useState<SettlementPotAnimation[]>([]);
  const [showdownRevealAnimations, setShowdownRevealAnimations] = useState<ShowdownRevealAnimation[]>([]);
  const [showdownHighlightActive, setShowdownHighlightActive] = useState(false);
  const [settlementDisplayPotAmount, setSettlementDisplayPotAmount] = useState<number | null>(null);
  const [stackBoostPlayerIds, setStackBoostPlayerIds] = useState<string[]>([]);
  const [actionToasts, setActionToasts] = useState<ActionToast[]>([]);
  const [boardRevealDelayMs, setBoardRevealDelayMs] = useState(0);
  const [dismissedSettlementHandId, setDismissedSettlementHandId] = useState<string | null>(null);
  const [rebuyPrompt, setRebuyPrompt] = useState<RebuyPrompt | null>(null);
  const socketRef = useRef<WebSocket | null>(null);
  const actionPendingRef = useRef(false);
  const betAnimationIdRef = useRef(1);
  const potCollectAnimationIdRef = useRef(1);
  const actionToastIdRef = useRef(1);
  const latestStateRef = useRef<TableState | null>(null);
  const settlementDisplayHandIdsRef = useRef<Set<string>>(new Set());
  const suppressedSettlementHandIdsRef = useRef<Set<string>>(new Set());
  const tableRef = useRef<HTMLElement | null>(null);
  const holeCardRefs = useRef<Record<number, HTMLDivElement | null>>({});
  const playerNodeRefs = useRef<Record<string, HTMLElement | null>>({});
  const settlementPotAnimationIdRef = useRef(1);
  const showdownRevealAnimationIdRef = useRef(1);
  const settlementAnimationTimersRef = useRef<number[]>([]);
  const audioContextRef = useRef<AudioContext | null>(null);
  const soundUnlockedRef = useRef(false);
  const rebuyPromptHandledHandIdsRef = useRef<Set<string>>(new Set());
  const previousHandIdRef = useRef<string | null>(null);
  const dealingAnimationHandIdsRef = useRef<Set<string>>(new Set());
  const previousBoardLengthRef = useRef(0);
  const previousPlayerStatusesRef = useRef<Record<string, string>>({});
  const previousPlayerBetsRef = useRef<Record<string, number>>({});

  useEffect(() => {
    if (!authSuccess) return;
    const timer = window.setTimeout(() => setAuthSuccess(""), 2000);
    return () => window.clearTimeout(timer);
  }, [authSuccess]);

  const self = useMemo(
    () => state?.players.find((player) => player.player_id === user?.user_id) ?? null,
    [state, user]
  );
  const actingPlayer = useMemo(
    () => state?.players.find((player) => player.seat_no === state.acting_seat) ?? null,
    [state]
  );
  const actingPlayerLabel = actingPlayer?.display_name ?? actingPlayer?.player_id ?? "等待";
  const countdownDisplay = getCountdownDisplay(state, countdownBase, now);
  const countdownSeconds = countdownDisplay?.seconds ?? null;
  const buyInMin = getMinBuyInForBlind(selectedBlind);
  const buyInMax = getMaxBuyInForBlind(selectedBlind);
  const affordableBuyInMax = getAffordableBuyInMax(selectedBlind, user?.chips ?? 0);
  const canAffordMinBuyIn = (user?.chips ?? 0) >= buyInMin;
  const seatViews = useMemo(() => buildSeatViews(state, self), [self, state]);
  const visibleBoardCards = boardVisible ? (state?.board ?? []).slice(0, visibleBoardCount) : [];
  const showdownDisplayHighlights = buildShowdownDisplayHighlights(
    visibleBoardCards,
    showdownRevealAnimations.map((animation) => ({
      player_id: animation.playerId,
      hole_cards: animation.holeCards,
      best_cards: animation.bestCards,
      hand_name: animation.handName
    }))
  );
  const isShowdownHighlightActive = showdownRevealAnimations.length > 0 && showdownHighlightActive;
  const selfLiveHandName = self ? getLiveHandDisplayName(self.hole_cards, visibleBoardCards) : "";
  const selfShowdownReveal = self
    ? showdownRevealAnimations.find((animation) => animation.playerId === self.player_id) ?? null
    : null;
  const isMyTurn = Boolean(state?.hand_active && self && actingPlayer?.player_id === self.player_id);
  const canStartNextHand = Boolean(
    state && !state.hand_active && state.players.filter((player) => player.stack > 0).length >= 2
  );
  const maxRaiseAmount = useMemo(() => getMaxMatchedStackAmount(state, self), [self, state]);
  const settlementBoard = state ? getSettlementBoard(state) : [];
  const mainSettlementWinners = state ? getMainPotWinnerInfosFromState(state) : [];
  const sideSettlementWinners = state ? getSidePotWinnerInfosFromState(state) : [];
  const settlementDisplayHighlights = buildShowdownDisplayHighlights(
    settlementBoard,
    [...mainSettlementWinners, ...sideSettlementWinners]
  );
  const shouldRevealSettlementWinnerCards = isShowdownSettlement(state?.settlement ?? null);
  const playablePlayerCount = state?.players.filter((player) => player.stack > 0).length ?? 0;
  const isWaitingForMorePlayers = Boolean(
    state &&
      self &&
      !state.hand_active &&
      !state.pending_initial_hand_start_at &&
      !state.pending_restart_hand_start_at &&
      playablePlayerCount === 1
  );
  const showSettlement = Boolean(
    state?.settlement &&
      state.hand_id &&
      state.hand_id !== dismissedSettlementHandId &&
      settlementDisplayHandIdsRef.current.has(state.hand_id) &&
      !suppressedSettlementHandIdsRef.current.has(state.hand_id) &&
      !isWaitingForMorePlayers
  );
  const settlementRestartSeconds = countdownBase?.kind === "settlement_restart" ? countdownSeconds : null;
  const rebuyPromptSeconds = rebuyPrompt ? Math.max(0, Math.ceil((rebuyPrompt.deadlineAt - now) / 1000)) : null;
  const showMatchmakingHint = isWaitingForMorePlayers;
  const isActionCountdownLocked = Boolean(
    countdownBase?.kind === "action" &&
      countdownBase.startsAtMs !== undefined &&
      countdownBase.startsAtMs !== null &&
      now < countdownBase.startsAtMs
  );

  useEffect(() => {
    if (!token) return;
    void loadMe(token);
  }, [token]);

  useEffect(() => {
    return () => {
      socketRef.current?.close();
      clearSettlementAnimationTimers();
    };
  }, []);

  useEffect(() => {
    const timer = window.setInterval(() => setNow(performance.now()), 250);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    const unlockSound = () => {
      const context = getAudioContext();
      if (!context) return;
      soundUnlockedRef.current = true;
      if (context.state === "suspended") void context.resume();
    };
    window.addEventListener("pointerdown", unlockSound, { once: true });
    window.addEventListener("keydown", unlockSound, { once: true });
    return () => {
      window.removeEventListener("pointerdown", unlockSound);
      window.removeEventListener("keydown", unlockSound);
    };
  }, []);

  useEffect(() => {
    if (screen === "lobby" && lobbyTab === "history" && user) void loadHandHistory();
  }, [screen, lobbyTab, user]);

  useEffect(() => {
    if (screen !== "lobby" || !assetModalOpen) return;
    void loadAccountLedger();
    void loadRechargeOrders();
    void loadWalletSummary();
    // 暂停玩家侧兑换功能，恢复时启用 loadExchangeOrders。
    if (token) void loadMe(token);
  }, [screen, assetModalOpen, token]);

  useEffect(() => {
    if (screen !== "lobby") return;
    // 暂停玩家侧兑换功能，恢复时启用 loadExchangeRate。
  }, [screen]);

  useEffect(() => {
    if (screen !== "admin" || !adminAuthReady || !adminToken.trim()) return;
    void loadAdminUsers();
    void loadAdminRechargeOrders();
    void loadAdminCouponOrders();
  }, [screen, adminAuthReady, adminToken]);

  useEffect(() => {
    if (screen !== "admin" || !adminAuthReady || !adminToken.trim()) return;
    void loadAdminRakeSettings();
    void loadAdminRakeStats();
    void loadAdminAuditLogs();
    void loadAdminSupportConversations();
    const timer = window.setInterval(() => void loadAdminSupportConversations(), 5000);
    return () => window.clearInterval(timer);
  }, [screen, adminAuthReady, adminToken]);

  useEffect(() => {
    if (screen !== "admin" || !adminAuthReady || !adminToken.trim()) return;
    void loadAdminStats(true);
    const timer = window.setInterval(() => void loadAdminStats(true), 3000);
    return () => window.clearInterval(timer);
  }, [screen, adminAuthReady, adminToken]);

  useEffect(() => {
    if (!user) return;
    setSelectedBuyIn((current) => clampBuyInForBlind(current, selectedBlind, user?.chips ?? 0));
  }, [selectedBlind, user]);

  useEffect(() => {
    if (screen !== "table" || !tableHistoryOpen || !tableId) return;
    void loadTableHandHistory();
  }, [screen, tableHistoryOpen, tableId]);

  useEffect(() => {
    const handId = state?.hand_id ?? null;
    if (!handId || handId === previousHandIdRef.current) return;

    previousHandIdRef.current = handId;
    previousBoardLengthRef.current = 0;
    if (!dealingAnimationHandIdsRef.current.has(handId)) {
      const currentBoardLength = state?.board.length ?? 0;
      previousBoardLengthRef.current = currentBoardLength;
      setVisibleBoardCount(currentBoardLength);
      setIsDealing(false);
      setBoardVisible(true);
      return;
    }

    setVisibleBoardCount(0);
    setIsDealing(true);
    setBoardVisible(false);
    const timer = window.setTimeout(() => {
      setIsDealing(false);
      setBoardVisible(true);
    }, 2700);
    return () => window.clearTimeout(timer);
  }, [state?.hand_id]);

  useEffect(() => {
    if (!state?.hand_id) return;
    if (dismissedSettlementHandId === state.hand_id) return;
    if (state.settlement) return;
    setDismissedSettlementHandId(null);
  }, [dismissedSettlementHandId, state?.hand_id, state?.settlement]);

  useEffect(() => {
    if (!boardVisible) return;
    const nextBoardLength = state?.board.length ?? 0;
    if (nextBoardLength <= visibleBoardCount) return;
    const previousBoardLength = visibleBoardCount;
    const timer = window.setTimeout(() => {
      setVisibleBoardCount(nextBoardLength);
      previousBoardLengthRef.current = nextBoardLength;
      const newIndices = Array.from(
        { length: nextBoardLength - previousBoardLength },
        (_, offset) => previousBoardLength + offset
      );
      setRevealingBoardIndices(newIndices);
      setBoardRevealDelayMs(0);
      window.setTimeout(
        () => setRevealingBoardIndices([]),
        getBoardRevealAnimationDurationMs(newIndices.length)
      );
    }, boardRevealDelayMs);
    return () => window.clearTimeout(timer);
  }, [boardRevealDelayMs, boardVisible, state?.board.length, visibleBoardCount]);

  useEffect(() => {
    if (!rebuyPrompt) return;
    const remainingMs = rebuyPrompt.deadlineAt - performance.now();
    const timer = window.setTimeout(() => {
      rebuyPromptHandledHandIdsRef.current.add(rebuyPrompt.handId);
      setRebuyPrompt(null);
      pushLog("补码确认超时，已自动离桌", "info");
      exitTable();
    }, Math.max(0, remainingMs));
    return () => window.clearTimeout(timer);
  }, [rebuyPrompt?.handId]);

  useEffect(() => {
    const nextStatuses: Record<string, string> = {};
    const newlyFoldedPositions: number[] = [];
    for (const view of seatViews) {
      if (!view.player) continue;
      nextStatuses[view.player.player_id] = view.player.status;
      const previousStatus = previousPlayerStatusesRef.current[view.player.player_id];
      if (view.player.status === "folded" && previousStatus && previousStatus !== "folded") {
        newlyFoldedPositions.push(view.position);
      }
    }
    previousPlayerStatusesRef.current = nextStatuses;
    if (!newlyFoldedPositions.length) return;
    setDiscardingPositions(newlyFoldedPositions);
    const timer = window.setTimeout(() => setDiscardingPositions([]), 900);
    return () => window.clearTimeout(timer);
  }, [seatViews]);

  useLayoutEffect(() => {
    if (!discardingPositions.length) return;
    updateDiscardVectors(discardingPositions);
  }, [discardingPositions]);

  useEffect(() => {
    const nextBets: Record<string, number> = {};
    const nextAnimations: BetAnimation[] = [];
    for (const view of seatViews) {
      if (!view.player) continue;
      const previousBet = previousPlayerBetsRef.current[view.player.player_id];
      const currentBet = view.player.current_bet;
      nextBets[view.player.player_id] = currentBet;
      if (previousBet !== undefined && currentBet > previousBet) {
        nextAnimations.push({
          id: betAnimationIdRef.current++,
          playerId: view.player.player_id,
          amount: currentBet - previousBet
        });
      }
    }
    previousPlayerBetsRef.current = nextBets;
    if (!nextAnimations.length) return;
    setBetAnimations((current) => [...current, ...nextAnimations]);
    const timer = window.setTimeout(() => {
      setBetAnimations((current) => current.filter((item) => !nextAnimations.some((next) => next.id === item.id)));
    }, 1100);
    return () => window.clearTimeout(timer);
  }, [seatViews]);

  async function apiRequest<T>(path: string, options: RequestInit = {}) {
    const response = await fetch(`${apiBaseUrl}${path}`, {
      ...options,
      headers: {
        "Content-Type": "application/json",
        ...(token ? { Authorization: `Bearer ${token}` } : {}),
        ...options.headers
      }
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ detail: "请求失败" }));
      throw new Error(error.detail ?? "请求失败");
    }
    return (await response.json()) as T;
  }

  async function openOperations() {
    setOperationsLoading(true);
    try {
      const [data] = await Promise.all([
        apiRequest<{ invite_code: string; invite_link: string; checked_in_today: boolean; total_rewards: number }>("/operations/summary"),
        loadCheckinMonth(checkinMonth)
      ]);
      setOperationsSummary(data);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "福利中心加载失败", "error");
    } finally {
      setOperationsLoading(false);
    }
  }

  async function loadCheckinMonth(month: string) {
    const requestId = ++checkinRequestId.current;
    setCheckinCalendarLoading(true);
    try {
      const data = await apiRequest<{ checkins: { date: string; reward: number }[] }>(`/operations/checkins?month=${month}`);
      if (requestId === checkinRequestId.current) setCheckinDates(data.checkins.map((item) => item.date));
    } catch (error) {
      if (requestId === checkinRequestId.current) setCheckinDates([]);
      pushLog(error instanceof Error ? error.message : "签到记录加载失败", "error");
    } finally {
      if (requestId === checkinRequestId.current) setCheckinCalendarLoading(false);
    }
  }

  function changeCheckinMonth(offset: number) {
    const [year, month] = checkinMonth.split("-").map(Number);
    const next = new Date(Date.UTC(year, month - 1 + offset, 1)).toISOString().slice(0, 7);
    setCheckinMonth(next);
    setCheckinDates([]);
    void loadCheckinMonth(next);
  }

  async function openInvites() {
    setInviteLoading(true);
    setInviteError("");
    const [summaryResult, invitesResult] = await Promise.allSettled([
        apiRequest<{ invite_code: string; invite_link: string; checked_in_today: boolean; total_rewards: number }>("/operations/summary"),
        apiRequest<{ count: number; total_rebate: number; pending_rebate: number; rate_bps: number; invites: { username: string; nickname: string; created_at: string; rebate: number; pending_rebate: number }[] }>("/operations/invites?limit=50")
    ]);
    if (summaryResult.status === "fulfilled") setOperationsSummary(summaryResult.value);
    if (invitesResult.status === "fulfilled") setInviteData(invitesResult.value);
    else {
      setInviteData(null);
      setInviteError(invitesResult.reason instanceof Error ? invitesResult.reason.message : "邀请记录加载失败");
    }
    if (summaryResult.status === "rejected") setInviteError(summaryResult.reason instanceof Error ? summaryResult.reason.message : "邀请码加载失败");
    setInviteLoading(false);
  }

  async function submitOperationsCheckin() {
    setOperationsLoading(true);
    try {
      await apiRequest("/operations/checkin", { method: "POST" });
      await openOperations();
      pushLog("签到成功", "success");
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "签到失败", "error");
    } finally {
      setOperationsLoading(false);
    }
  }

  async function adminApiRequest<T>(path: string, options: RequestInit = {}, overrideToken?: string) {
    const activeToken = (overrideToken ?? adminToken).trim();
    const response = await fetch(`${apiBaseUrl}${path}`, {
      ...options,
      headers: {
        "Content-Type": "application/json",
        ...(activeToken ? { "x-admin-token": activeToken } : {}),
        ...options.headers
      }
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({ detail: "请求失败" }));
      throw new Error(error.detail ?? "请求失败");
    }
    return (await response.json()) as T;
  }

  async function loadMe(nextToken: string) {
    try {
      const response = await fetch(`${apiBaseUrl}/me`, {
        headers: { Authorization: `Bearer ${nextToken}` }
      });
      if (!response.ok) throw new Error("登录已过期");
      const data = (await response.json()) as { user: AuthUser };
      setUser(data.user);
      if (window.location.pathname.replace(/\/+$/, "") !== "/admin") {
        setScreen("lobby");
      }
    } catch {
      localStorage.removeItem("texas_token");
      setToken("");
      setUser(null);
      // 令牌失效时仍然停留在大厅，用户可以重新连接 OKX。
      setScreen("lobby");
    }
  }

  async function quickMatch() {
    if (!user) return;
    try {
      if (!canAffordMinBuyIn) throw new Error(`余额不足，最低买入需要 ${formatChips(buyInMin)}`);
      const data = await apiRequest<{ table: LobbyTable; created: boolean }>("/matchmaking/quick-join", {
        method: "POST",
        body: JSON.stringify({
          small_blind: selectedBlind.smallBlind,
          big_blind: selectedBlind.bigBlind,
          max_players: 6
        })
      });
      openTable(data.table.table_id);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "匹配失败", "error");
    }
  }

  async function startBotMatch() {
    if (!user) {
      setTestAuthOpen(true);
      return;
    }
    try {
      if (!canAffordMinBuyIn) throw new Error(`余额不足，最低买入需要 ${formatChips(buyInMin)}`);
      const data = await apiRequest<{ table: LobbyTable }>("/matchmaking/bot", {
        method: "POST",
        body: JSON.stringify({
          small_blind: selectedBlind.smallBlind,
          big_blind: selectedBlind.bigBlind,
          difficulty: botDifficulty,
          bot_count: botCount
        })
      });
      openTable(data.table.table_id);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "创建电脑对战失败", "error");
    }
  }

  async function loadHandHistory(offset = 0) {
    try {
      setHistoryLoading(true);
      const path = buildHistoryPath({ limit: 20, offset });
      const data = await apiRequest<HandHistoryListResponse>(path);
      setHandRecords((current) => (offset === 0 ? data.hands : [...current, ...data.hands]));
      setHistoryTotal(data.total);
      setHistoryNextOffset(data.next_offset);
      if (offset === 0 && data.hands.length === 0) setSelectedHand(null);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "牌局记录加载失败", "error");
    } finally {
      setHistoryLoading(false);
    }
  }

  function loadMoreHandHistory() {
    if (historyNextOffset !== null) void loadHandHistory(historyNextOffset);
  }

  async function openHandDetail(handId: string) {
    try {
      const data = await apiRequest<{ hand: HandHistoryDetail }>(`/hands/${encodeURIComponent(handId)}`);
      setSelectedHand(data.hand);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "牌局详情加载失败", "error");
    }
  }

  function pushLog(text: string, tone: "info" | "success" | "error" = "info") {
    if (tone === "error") {
      console.error(text);
      return;
    }
    console.log(text);
  }

  /*
  async function loginWithOdinWallet() {
    if (odinConnecting) return;
    try {
      setOdinConnecting(true);
      const odin = await connectOdinWithOkx();
      const data = await apiRequest<{ token: string; user: AuthUser }>("/auth/odin", {
        method: "POST",
        body: JSON.stringify({
          address: odin.address,
          public_key: odin.publicKey,
          principal: odin.principal,
          odin_token: odin.token,
          delegation: odin.delegation
        })
      });
      localStorage.setItem("texas_token", data.token);
      setToken(data.token);
      setUser(data.user);
      setScreen("lobby");
      pushLog(`已通过 OKX Wallet 登录：${shortAddress(odin.address)}`, "success");
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "OKX Wallet 登录失败", "error");
    } finally {
      setOdinConnecting(false);
    }
  }
  */

  async function submitTestAuth() {
    setAuthError("");
    try {
      if (!testUsername.trim() || !testPassword) {
        throw new Error("请输入邮箱和密码");
      }
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(testUsername.trim())) {
        throw new Error("请输入正确的邮箱地址");
      }
      if (testAuthMode === "register" && !testNickname.trim()) {
        throw new Error("注册昵称不能为空");
      }
      if (testAuthMode === "register" && !/^\d{6}$/.test(emailCode.trim())) {
        throw new Error("请输入 6 位邮箱验证码");
      }
      const path = testAuthMode === "login" ? "/auth/login" : "/auth/register";
      const data = await apiRequest<{ token: string; user: AuthUser }>(path, {
        method: "POST",
        body: JSON.stringify({
          username: testUsername.trim().toLowerCase(),
          email: testUsername.trim().toLowerCase(),
          email_code: emailCode.trim(),
          password: testPassword,
          nickname: testNickname.trim(),
          invite_code: testAuthMode === "register"
            ? testInviteCode.trim() || null
            : null
        })
      });
      localStorage.setItem("texas_token", data.token);
      setToken(data.token);
      setUser(data.user);
      setTestAuthOpen(false);
      setTestPassword("");
      setAuthSuccess(testAuthMode === "login" ? "登录成功" : "注册成功");
    } catch (error) {
      setAuthError(translateAuthError(error instanceof Error ? error.message : "账号操作失败", testAuthMode));
    }
  }

  async function sendRegistrationCode() {
    setAuthError("");
    const email = testUsername.trim().toLowerCase();
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) { setAuthError("请输入正确的邮箱地址"); return; }
    if (Date.now() - emailCodeSentAt < 60_000) { setAuthError("请 60 秒后再获取验证码"); return; }
    setEmailCodeSending(true);
    try {
      await apiRequest("/auth/email-code", { method: "POST", body: JSON.stringify({ email }) });
      setEmailCodeSentAt(Date.now());
      setAuthSuccess("验证码已发送，请检查邮箱");
    } catch (error) {
      setAuthError(error instanceof Error ? error.message : "验证码发送失败");
    } finally {
      setEmailCodeSending(false);
    }
  }

  async function loadAccountLedger(offset = 0) {
    try {
      setLedgerLoading(true);
      const data = await apiRequest<LedgerListResponse>(`/me/ledger?limit=30&offset=${offset}`);
      setLedgerEntries((current) => (offset === 0 ? data.entries : [...current, ...data.entries]));
      setLedgerTotal(data.total);
      setLedgerNextOffset(data.next_offset);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "资产流水加载失败", "error");
    } finally {
      setLedgerLoading(false);
    }
  }

  async function loadRechargeOrders(offset = 0) {
    try {
      setRechargeOrdersLoading(true);
      const data = await apiRequest<AdminExchangeListResponse>(`/me/recharge/orders?limit=100&offset=${offset}`);
      setRechargeOrders((current) => (offset === 0 ? data.orders : [...current, ...data.orders]));
      setRechargeOrdersTotal(data.total);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "充值申请记录加载失败", "error");
    } finally {
      setRechargeOrdersLoading(false);
    }
  }

  async function submitRechargeRequest() {
    setRechargeError("");
    const points = Number(rechargePoints);
    if (!Number.isSafeInteger(points) || points <= 0) {
      setRechargeError("请输入大于 0 的整数充值积分");
      return;
    }
    if (!rechargeNote.trim() && rechargeImages.length === 0) {
      setRechargeError("请填写付款说明或上传付款凭证");
      return;
    }
    try {
      setRechargeLoading(true);
      await apiRequest("/exchange/recharge", {
        method: "POST",
        body: JSON.stringify({
          points_amount: points,
          payment_note: rechargeNote.trim(),
          coupon_code: rechargeCouponCode.trim() || null,
          payment_images: rechargeImages
        })
      });
      setRechargePoints("");
      setRechargeNote("");
      setRechargeCouponCode("");
      setRechargeImages([]);
      setAssetTab("assets");
      void loadRechargeOrders();
      setAuthSuccess("充值申请提交成功，请等待管理员审核");
    } catch (error) {
      setRechargeError(translateOperationError(error instanceof Error ? error.message : "", "提交充值申请失败，请稍后重试"));
    } finally {
      setRechargeLoading(false);
    }
  }

  async function submitWithdrawRequest() {
    setWithdrawError("");
    if (!user) return;
    const points = Number(withdrawPoints);
    if (!Number.isSafeInteger(points) || points <= 0) {
      setWithdrawError("请输入大于 0 的整数下分积分");
      return;
    }
    if (points > user.chips) {
      setWithdrawError("下分积分不能超过当前余额");
      return;
    }
    if (!withdrawNote.trim() && withdrawImages.length === 0) {
      setWithdrawError("请填写下分说明或上传凭证");
      return;
    }
    try {
      setWithdrawLoading(true);
      const data = await apiRequest<{ user?: AuthUser }>("/exchange/withdraw", {
        method: "POST",
        body: JSON.stringify({
          points_amount: points,
          payment_channel: withdrawChannel,
          payment_note: withdrawNote.trim(),
          payment_images: withdrawImages
        })
      });
      if (data.user) setUser(data.user);
      setWithdrawPoints("");
      setWithdrawChannel("wechat");
      setWithdrawNote("");
      setWithdrawImages([]);
      setAssetTab("assets");
      await Promise.all([
        loadRechargeOrders(),
        loadAccountLedger(),
        loadWalletSummary(),
        token ? loadMe(token) : Promise.resolve()
      ]);
      setAuthSuccess("下分申请提交成功，请等待管理员审核");
    } catch (error) {
      setWithdrawError(translateOperationError(error instanceof Error ? error.message : "", "提交下分申请失败，请稍后重试"));
    } finally {
      setWithdrawLoading(false);
    }
  }

  async function handleRechargeImages(files: FileList | null) {
    if (!files) return;
    const selected = Array.from(files);
    if (selected.length > 3) {
      pushLog("付款凭证最多上传 3 张图片", "error");
      return;
    }
    const invalid = selected.find((file) => !file.type.startsWith("image/") || file.size > 5 * 1024 * 1024);
    if (invalid) {
      pushLog("请上传图片文件，单张不能超过 5MB", "error");
      return;
    }
    try {
      const images = await Promise.all(selected.map((file) => new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(new Error("读取付款凭证失败"));
        reader.readAsDataURL(file);
      })));
      setRechargeImages(images);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "读取付款凭证失败", "error");
    }
  }

  async function handleWithdrawImages(files: FileList | null) {
    if (!files) return;
    const selected = Array.from(files);
    if (selected.length > 3) {
      pushLog("下分凭证最多上传 3 张图片", "error");
      return;
    }
    const invalid = selected.find((file) => !file.type.startsWith("image/") || file.size > 5 * 1024 * 1024);
    if (invalid) {
      pushLog("请上传图片文件，单张不能超过 5MB", "error");
      return;
    }
    try {
      const images = await Promise.all(selected.map((file) => new Promise<string>((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result));
        reader.onerror = () => reject(new Error("读取下分凭证失败"));
        reader.readAsDataURL(file);
      })));
      setWithdrawImages(images);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "读取下分凭证失败", "error");
    }
  }

  function openPaymentGuide(channel: PaymentChannel) {
    setPaymentGuideUrl(`${apiBaseUrl}/recharge/payment-image/${channel}?nonce=${Date.now()}`);
  }

  async function loadExchangeOrders() {
    try {
      setExchangeLoading(true);
      const data = await apiRequest<{ orders: ExchangeOrder[] }>("/exchange/orders");
      setExchangeOrders(data.orders);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "兑换订单加载失败", "error");
    } finally {
      setExchangeLoading(false);
    }
  }

  // 通过服务端报价接口读取后台当前生效的兑换比例，避免前端写死旧配置。
  async function loadExchangeRate() {
    try {
      setExchangePointsPerToken(null);
      const data = await fetch(`${apiBaseUrl}/exchange/settings`, {
        cache: "no-store",
      });
      if (!data.ok) throw new Error("读取兑换比例失败");
      const settings = (await data.json()) as { points_per_token: number; external_site_url?: string };
      setExternalSiteUrl(settings.external_site_url?.trim() ?? "");
      if (Number.isSafeInteger(settings.points_per_token) && settings.points_per_token > 0) {
        setExchangePointsPerToken(settings.points_per_token);
      } else {
        throw new Error("服务端返回的兑换比例无效");
      }
    } catch (error) {
      setExchangePointsPerToken(null);
      pushLog(error instanceof Error ? error.message : "兑换比例加载失败", "error");
    }
  }

  async function createExchangeOrder(directionOverride?: ExchangeOrder["direction"]) {
    const activeDirection = directionOverride ?? exchangeDirection;
    const amount = Number(exchangePoints);
    if (activeDirection === "points_to_odin" && (!Number.isSafeInteger(amount) || amount <= 0)) {
      pushLog("请输入大于 0 的整数积分", "error");
      return;
    }
    if (activeDirection === "odin_to_points" && (!exchangeTokenAmount.trim() || !exchangeTxId.trim())) {
      pushLog("请输入 ODIN 数量和链上交易 ID", "error");
      return;
    }
    try {
      setExchangeLoading(true);
      await apiRequest("/exchange/orders", {
        method: "POST",
        body: JSON.stringify({
          direction: activeDirection,
          points_amount: activeDirection === "points_to_odin" ? amount : 0,
          token_amount: activeDirection === "odin_to_points" ? exchangeTokenAmount.trim() : null,
          tx_id: activeDirection === "odin_to_points" ? exchangeTxId.trim() : null
        })
      });
      setExchangePoints("");
      setExchangeTokenAmount("");
      setExchangeTxId("");
      await Promise.all([loadExchangeOrders(), loadWalletSummary(), loadAccountLedger(), token ? loadMe(token) : Promise.resolve()]);
      pushLog("兑换订单已创建，等待审核处理", "success");
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "创建兑换订单失败", "error");
    } finally {
      setExchangeLoading(false);
    }
  }

  async function submitAdminAuth() {
    const nextToken = adminToken.trim();
    if (!nextToken) {
      pushLog("请输入后台密钥", "error");
      return;
    }
    try {
      setAdminUsersLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminUserListResponse>("/admin/users?limit=30&offset=0", {}, nextToken);
      localStorage.setItem("texas_admin_token", nextToken);
      setAdminToken(nextToken);
      setAdminUsers(data.users);
      setAdminUsersTotal(data.total);
      setAdminPlayingUsers(data.playing_users);
      setAdminUsersNextOffset(data.next_offset);
      setAdminSelectedUser(data.users[0] ?? null);
      setAdminLedgerEntries([]);
      setAdminLedgerTotal(0);
      setAdminLedgerNextOffset(null);
      if (data.users[0]) {
        void loadAdminUserLedger(data.users[0].user_id, 0, nextToken);
      }
      void loadAdminRechargeOrders(0, nextToken);
      setAdminAuthReady(true);
      setScreen("admin");
    } catch (error) {
      setAdminAuthReady(false);
      setAdminError(error instanceof Error ? error.message : "后台登录失败");
      pushLog(error instanceof Error ? error.message : "后台登录失败", "error");
    } finally {
      setAdminUsersLoading(false);
    }
  }

  function loadMoreAccountLedger() {
    if (ledgerNextOffset !== null) void loadAccountLedger(ledgerNextOffset);
  }

  async function loadAdminUsers(offset = 0, overrideToken?: string) {
    try {
      setAdminUsersLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminUserListResponse>(`/admin/users?limit=30&offset=${offset}`, {}, overrideToken);
      setAdminUsers((current) => (offset === 0 ? data.users : [...current, ...data.users]));
      setAdminUsersTotal(data.total);
      setAdminPlayingUsers(data.playing_users);
      setAdminUsersNextOffset(data.next_offset);
      if (offset === 0) {
        const firstUser = data.users[0] ?? null;
        const selectedStillExists = adminSelectedUser
          ? data.users.some((item) => item.user_id === adminSelectedUser.user_id)
          : false;
        const nextSelectedUser = selectedStillExists ? adminSelectedUser : firstUser;
        setAdminSelectedUser(nextSelectedUser);
        if (nextSelectedUser) {
          void loadAdminUserLedger(nextSelectedUser.user_id, 0, overrideToken);
        } else {
          setAdminLedgerEntries([]);
          setAdminLedgerTotal(0);
          setAdminLedgerNextOffset(null);
        }
      }
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "后台用户列表加载失败");
      pushLog(error instanceof Error ? error.message : "后台用户列表加载失败", "error");
    } finally {
      setAdminUsersLoading(false);
    }
  }

  function loadMoreAdminUsers() {
    if (adminUsersNextOffset !== null) void loadAdminUsers(adminUsersNextOffset);
  }

  async function loadAdminExchangeOrders(offset = 0, overrideToken?: string) {
    try {
      setAdminExchangeLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminExchangeListResponse>(
        `/admin/exchange/orders?limit=30&offset=${offset}`,
        {},
        overrideToken
      );
      setAdminExchangeOrders((current) => (offset === 0 ? data.orders : [...current, ...data.orders]));
      setAdminExchangeTotal(data.total);
      setAdminExchangeNextOffset(data.next_offset);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "兑换订单加载失败");
      pushLog(error instanceof Error ? error.message : "兑换订单加载失败", "error");
    } finally {
      setAdminExchangeLoading(false);
    }
  }

  async function loadAdminRechargeOrders(offset = 0, overrideToken?: string, filters?: AdminRechargeFilters) {
    try {
      setAdminRechargeLoading(true);
      setAdminError("");
      const params = new URLSearchParams({
        limit: "30",
        offset: String(offset)
      });
      const status = filters?.status ?? "";
      const user = filters?.user.trim();
      const date = normalizeDateFilter(filters?.date ?? "");
      if (status) params.set("status", status);
      if (user) params.set("user", user);
      if (date) params.set("date", date);
      const data = await adminApiRequest<AdminExchangeListResponse>(
        `/admin/recharge/orders?${params.toString()}`,
        {},
        overrideToken
      );
      const filteredOrders = filters ? data.orders.filter((order) => matchesRechargeFilters(order, filters)) : data.orders;
      setAdminRechargeOrders((current) => (offset === 0 ? filteredOrders : [...current, ...filteredOrders]));
      setAdminRechargeTotal(filters ? filteredOrders.length : data.total);
      setAdminRechargeNextOffset(filters ? null : data.next_offset);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "充值申请加载失败");
      pushLog(error instanceof Error ? error.message : "充值申请加载失败", "error");
    } finally {
      setAdminRechargeLoading(false);
    }
  }

  async function loadAdminCouponOrders(offset = 0, overrideToken?: string) {
    try {
      setAdminCouponLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminExchangeListResponse>(
        `/admin/coupon-orders?limit=30&offset=${offset}`,
        {},
        overrideToken
      );
      setAdminCouponOrders((current) => (offset === 0 ? data.orders : [...current, ...data.orders]));
      setAdminCouponTotal(data.total);
      setAdminCouponNextOffset(data.next_offset);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "优惠码记录加载失败");
      pushLog(error instanceof Error ? error.message : "优惠码记录加载失败", "error");
    } finally {
      setAdminCouponLoading(false);
    }
  }

  async function updateAdminCouponRedeemPoints(order: ExchangeOrder, redeemPoints: number | null) {
    try {
      setAdminCouponLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminExchangeUpdateResponse>(
        `/admin/coupon-orders/${encodeURIComponent(order.order_id)}/redeem-points`,
        {
          method: "POST",
          body: JSON.stringify({ redeem_points: redeemPoints })
        }
      );
      setAdminCouponOrders((current) => current.map((item) => (item.order_id === data.order.order_id ? data.order : item)));
      setAdminRechargeOrders((current) => current.map((item) => (item.order_id === data.order.order_id ? data.order : item)));
      setAuthSuccess("核销积分已保存");
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "核销积分保存失败");
      pushLog(error instanceof Error ? error.message : "核销积分保存失败", "error");
    } finally {
      setAdminCouponLoading(false);
    }
  }

  async function loadAdminExchangeSettings(overrideToken?: string) {
    try {
      setAdminSettingsLoading(true);
      const data = await adminApiRequest<ExchangeSettings>("/admin/exchange/settings", {}, overrideToken);
      setAdminExchangeSettings(data);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "兑换比例加载失败");
    } finally {
      setAdminSettingsLoading(false);
    }
  }

  async function saveAdminExchangeSettings(settings: ExchangeSettings) {
    try {
      setAdminSettingsSaving(true);
      const data = await adminApiRequest<ExchangeSettings>("/admin/exchange/settings", {
        method: "PUT",
        body: JSON.stringify({
          points_per_token: Math.trunc(settings.points_per_token),
          daily_points_limit: Math.trunc(settings.daily_points_limit),
          external_site_url: settings.external_site_url.trim()
        })
      });
      setAdminExchangeSettings(data);
      pushLog("兑换比例已保存，新订单将使用新比例", "success");
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "兑换比例保存失败");
    } finally {
      setAdminSettingsSaving(false);
    }
  }

  async function loadAdminRakeSettings(
    tier: RakeSettings["tier"] = "beginner",
    overrideToken?: string
  ) {
    try {
      const data = await adminApiRequest<RakeSettings>(`/admin/rake/settings?tier=${tier}`, {}, overrideToken);
      setAdminRakeSettings(data);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "抽水配置加载失败");
    }
  }

  async function loadAdminRakeStats(
    overrideToken?: string,
    filters = adminRakeStatsFilters
  ) {
    try {
      const params = new URLSearchParams();
      if (filters.date) params.set("date", filters.date);
      const query = params.toString();
      const data = await adminApiRequest<RakeStats>(
        `/admin/rake/stats${query ? `?${query}` : ""}`,
        {},
        overrideToken
      );
      setAdminRakeStats(data);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "抽水统计加载失败");
    }
  }

  async function loadAdminAuditLogs(overrideToken?: string) {
    try {
      const data = await adminApiRequest<{ logs: AdminAuditLog[] }>("/admin/audit-logs?limit=100", {}, overrideToken);
      setAdminAuditLogs(data.logs);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "审计日志加载失败");
    }
  }

  async function loadAdminSupportConversations(overrideToken?: string) {
    try {
      setAdminSupportLoading(true);
      const data = await adminApiRequest<{ conversations: SupportConversation[] }>(
        "/admin/support/conversations",
        {},
        overrideToken
      );
      setAdminSupportConversations(data.conversations);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "客服会话加载失败");
    } finally {
      setAdminSupportLoading(false);
    }
  }

  async function submitAdminCleanup(date: string) {
    const normalizedDate = normalizeDateFilter(date);
    if (!normalizedDate) {
      pushLog("请选择需要清理的日期", "error");
      return;
    }
    try {
      setAdminCleanupLoading(true);
      setAdminError("");
      const data = await adminApiRequest<{ deleted: Record<string, number | string> }>("/admin/cleanup-data", {
        method: "POST",
        body: JSON.stringify({ date: normalizedDate })
      });
      await Promise.all([
        loadAdminUsers(),
        loadAdminRechargeOrders(),
        loadAdminRakeStats(),
        loadAdminAuditLogs(),
        adminSelectedUser ? loadAdminUserLedger(adminSelectedUser.user_id) : Promise.resolve()
      ]);
      setAuthSuccess(`清理数据成功：${normalizedDate}`);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "清理数据失败");
      pushLog(error instanceof Error ? error.message : "清理数据失败", "error");
    } finally {
      setAdminCleanupLoading(false);
    }
  }

  async function saveAdminRakeSettings(settings: RakeSettings) {
    try {
      setAdminRakeSettingsSaving(true);
      const data = await adminApiRequest<RakeSettings>("/admin/rake/settings", {
        method: "PUT",
        body: JSON.stringify(settings)
      });
      setAdminRakeSettings(data);
      setAuthSuccess("抽水设置保存成功，新牌局将使用新配置");
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "抽水配置保存失败");
    } finally {
      setAdminRakeSettingsSaving(false);
    }
  }

  async function updateAdminExchangeOrder(
    order: ExchangeOrder,
    status: ExchangeOrder["status"],
    reasonOverride?: string
  ) {
    let txId: string | null = null;
    let failureReason: string | null = null;
    if (status === "completed" && order.direction !== "recharge") {
      txId = window.prompt("请输入链上交易 ID / tx_id", order.tx_id ?? "")?.trim() ?? "";
      if (!txId) return;
    }
    if (status === "failed" || status === "cancelled") {
      if (reasonOverride === undefined) {
        setAdminReasonModal({
          order,
          status,
          value: ""
        });
        return;
      }
      failureReason = reasonOverride.trim();
      if (!failureReason) return;
    }
    try {
      setAdminExchangeLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminExchangeUpdateResponse>(
        `/admin/exchange/orders/${encodeURIComponent(order.order_id)}/status`,
        {
          method: "POST",
          body: JSON.stringify({ status, tx_id: txId, failure_reason: failureReason })
        }
      );
      setAdminExchangeOrders((current) => current.map((item) => (item.order_id === data.order.order_id ? data.order : item)));
      setAdminRechargeOrders((current) => current.map((item) => (item.order_id === data.order.order_id ? data.order : item)));
      if (data.refunded) {
        await loadAdminUsers();
        if (adminSelectedUser) void loadAdminUserLedger(adminSelectedUser.user_id);
      }
      const actionLabel = order.direction === "recharge"
        ? status === "completed" ? "充值审核通过" : status === "failed" ? "充值审核失败，已退款" : `充值申请已${translateExchangeStatus(data.order.status)}`
        : `兑换订单已更新为 ${translateExchangeStatus(data.order.status)}`;
      setAuthSuccess(actionLabel);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "兑换订单更新失败");
      pushLog(error instanceof Error ? error.message : "兑换订单更新失败", "error");
    } finally {
      setAdminExchangeLoading(false);
    }
  }

  async function loadAdminStats(silent = false) {
    try {
      const data = await adminApiRequest<AdminStatsResponse>("/admin/stats");
      setAdminUsersTotal(data.total);
      setAdminPlayingUsers(data.playing_users);
      setAdminError("");
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "后台统计刷新失败");
      if (!silent) {
        pushLog(error instanceof Error ? error.message : "后台统计刷新失败", "error");
      }
    }
  }

  async function loadAdminUserLedger(userId: string, offset = 0, overrideToken?: string) {
    try {
      setAdminLedgerLoading(true);
      setAdminError("");
      const data = await adminApiRequest<AdminUserLedgerResponse>(
        `/admin/users/${encodeURIComponent(userId)}/ledger?limit=30&offset=${offset}`,
        {},
        overrideToken
      );
      setAdminLedgerEntries((current) => (offset === 0 ? data.entries : [...current, ...data.entries]));
      setAdminLedgerTotal(data.total);
      setLedgerCreditTotal(data.credit_total ?? 0);
      setLedgerDebitTotal(data.debit_total ?? 0);
      setAdminLedgerNextOffset(data.next_offset);
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "后台用户流水加载失败");
      pushLog(error instanceof Error ? error.message : "后台用户流水加载失败", "error");
    } finally {
      setAdminLedgerLoading(false);
    }
  }

  async function selectAdminUser(userRecord: AuthUser) {
    setAdminSelectedUser(userRecord);
    await Promise.all([loadAdminUserLedger(userRecord.user_id), loadAdminUserInvites(userRecord.user_id)]);
  }

  async function loadAdminUserInvites(userId: string) {
    try { setAdminInviteData(await adminApiRequest(`/admin/users/${encodeURIComponent(userId)}/invites`)); }
    catch (error) { pushLog(error instanceof Error ? error.message : "邀请信息加载失败", "error"); }
  }

  async function submitAdminAdjust() {
    if (!adminSelectedUser) {
      pushLog("请先选择一个用户", "error");
      return;
    }
    const amount = Number(adminAdjustAmount);
    if (!Number.isFinite(amount) || amount === 0) {
      pushLog("调整金额不能为 0", "error");
      return;
    }
    try {
      setAdminError("");
      const data = await adminApiRequest<AdminAdjustResponse>(
        `/admin/users/${encodeURIComponent(adminSelectedUser.user_id)}/adjust`,
        {
          method: "POST",
          body: JSON.stringify({
            amount: Math.trunc(amount),
            note: adminAdjustNote.trim() || null
          })
        }
      );
      setAdminSelectedUser(data.user);
      setAdminUsers((current) => current.map((item) => (item.user_id === data.user.user_id ? data.user : item)));
      setAdminLedgerEntries((current) => [data.ledger_entry, ...current]);
      setAdminLedgerTotal((current) => current + 1);
      pushLog(`已调整 ${data.user.nickname} ${formatSignedChips(data.ledger_entry.amount)}`, "success");
    } catch (error) {
      setAdminError(error instanceof Error ? error.message : "后台调整失败");
      pushLog(error instanceof Error ? error.message : "后台调整失败", "error");
    }
  }

  async function loadWalletSummary() {
    try {
      setWalletSummaryLoading(true);
      const data = await apiRequest<WalletSummaryResponse>("/me/wallet/summary");
      setUser(data.user);
      setWalletSummary(data.summary);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "资产概览加载失败", "error");
    } finally {
      setWalletSummaryLoading(false);
    }
  }

  async function loadTableHandHistory(offset = 0) {
    if (!tableId) return;
    try {
      setTableHistoryLoading(true);
      const path = buildTableHistoryPath(tableId, 100, offset);
      const data = await apiRequest<HandHistoryListResponse>(path);
      setTableHistoryRecords((current) => (offset === 0 ? data.hands : [...current, ...data.hands]));
      setTableHistoryTotal(data.total);
      setTableHistoryNextOffset(data.next_offset);
      if (offset === 0) {
        const latestHand = data.hands[0];
        if (latestHand) {
          const detail = await apiRequest<{ hand: HandHistoryDetail }>(`/hands/${encodeURIComponent(latestHand.hand_id)}`);
          setTableHistorySelectedHand(detail.hand);
        } else {
          setTableHistorySelectedHand(null);
        }
      }
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "房间牌局记录加载失败", "error");
    } finally {
      setTableHistoryLoading(false);
    }
  }

  function loadMoreTableHandHistory() {
    if (tableHistoryNextOffset !== null) void loadTableHandHistory(tableHistoryNextOffset);
  }

  async function openTableHandDetail(handId: string) {
    try {
      const data = await apiRequest<{ hand: HandHistoryDetail }>(`/hands/${encodeURIComponent(handId)}`);
      setTableHistorySelectedHand(data.hand);
    } catch (error) {
      pushLog(error instanceof Error ? error.message : "房间牌局详情加载失败", "error");
    }
  }

  function openTable(nextTableId: string) {
    if (!user) return;
    setTableId(nextTableId);
    resetTableRuntimeState();
    setScreen("table");
    connectAndJoin(nextTableId, user.user_id);
  }

  function openTableHistory() {
    setTableHistoryOpen(true);
    setTableHistorySelectedHand(null);
  }

  function closeTableHistory() {
    setTableHistoryOpen(false);
    setTableHistorySelectedHand(null);
  }

  function resetTableRuntimeState() {
    actionPendingRef.current = false;
    setActionPending(false);
    clearSettlementAnimationTimers();
    setState(null);
    setCountdownBase(null);
    setIsDealing(false);
    setBoardVisible(false);
    setVisibleBoardCount(0);
    setRevealingBoardIndices([]);
    setDiscardingPositions([]);
    setBetAnimations([]);
    setPotCollectAnimations([]);
    setSettlementPotAnimations([]);
    setShowdownRevealAnimations([]);
    setShowdownHighlightActive(false);
    setSettlementDisplayPotAmount(null);
    setStackBoostPlayerIds([]);
    setActionToasts([]);
    setBoardRevealDelayMs(0);
    setDismissedSettlementHandId(null);
    setRebuyPrompt(null);
    latestStateRef.current = null;
    previousHandIdRef.current = null;
    dealingAnimationHandIdsRef.current = new Set();
    previousBoardLengthRef.current = 0;
    previousPlayerStatusesRef.current = {};
    previousPlayerBetsRef.current = {};
    settlementDisplayHandIdsRef.current = new Set();
    suppressedSettlementHandIdsRef.current = new Set();
    rebuyPromptHandledHandIdsRef.current = new Set();
    holeCardRefs.current = {};
    playerNodeRefs.current = {};
  }

  function rememberSettlementDisplayEligibility(nextState: TableState) {
    if (!nextState.hand_id || !nextState.hand_active || nextState.settlement) return;
    const selfInHand = nextState.players.find(
      (player) => player.player_id === user?.user_id && player.status !== "waiting"
    );
    if (selfInHand) settlementDisplayHandIdsRef.current.add(nextState.hand_id);
  }

  function rememberSettlementSuppression(nextState: TableState) {
    if (!nextState.hand_id || nextState.hand_active || !nextState.settlement || !user) return;
    const selfPlayer = nextState.players.find((player) => player.player_id === user.user_id);
    const playableCount = nextState.players.filter((player) => player.stack > 0).length;
    if (selfPlayer && selfPlayer.stack > 0 && playableCount <= 1) {
      suppressedSettlementHandIdsRef.current.add(nextState.hand_id);
    }
  }

  function connectAndJoin(nextTableId: string, playerId: string) {
    socketRef.current?.close();
    setStatus("connecting");
    const socket = new WebSocket(
      `${wsBaseUrl.replace(/\/$/, "")}/${encodeURIComponent(nextTableId)}?token=${encodeURIComponent(token)}`
    );
    socketRef.current = socket;
    socket.onopen = () => {
      setStatus("connected");
      pushLog("已连接牌桌", "success");
      socket.send(JSON.stringify({ type: "join_table", buy_in: selectedBuyIn, display_name: user?.nickname }));
    };
    socket.onclose = (event) => {
      actionPendingRef.current = false;
      setActionPending(false);
      setStatus("closed");
      pushLog(`连接关闭 ${event.code}`, "info");
    };
    socket.onerror = () => pushLog("WebSocket 连接错误", "error");
    socket.onmessage = (event) => handleServerMessage(JSON.parse(event.data) as ServerMessage);
  }

  function handleServerMessage(message: ServerMessage) {
    if (message.type === "error") {
      actionPendingRef.current = false;
      setActionPending(false);
      pushLog(message.message, "error");
      return;
    }
    if (message.type === "action_applied" || message.type === "state_sync" || message.type === "hand_started") {
      actionPendingRef.current = false;
      setActionPending(false);
    }
    const messageReceivedAt = performance.now();
    const previousState = latestStateRef.current;
    if (message.type === "rebuy_failed") {
      if (message.account) setUser(message.account);
      setRebuyPrompt(null);
      pushLog(message.message === "rebuy timeout" ? "补码确认超时，已自动离桌" : message.message, "error");
      closeTableFromServer();
      return;
    }
    if (message.type === "hand_started" || (previousState?.hand_id && message.state.hand_id !== previousState.hand_id)) {
      clearSettlementAnimationTimers();
      setSettlementPotAnimations([]);
      setShowdownRevealAnimations([]);
      setShowdownHighlightActive(false);
      setSettlementDisplayPotAmount(null);
      setStackBoostPlayerIds([]);
      setRebuyPrompt(null);
    }
    if (message.type === "hand_started" && message.state.hand_id) {
      dealingAnimationHandIdsRef.current.add(message.state.hand_id);
    }
    rememberSettlementDisplayEligibility(message.state);
    rememberSettlementSuppression(message.state);
    maybeOpenRebuyPrompt(message.state, messageReceivedAt);
    const revealDelayMs = getBoardRevealDelayMs(previousState, message.state, message);
    if (revealDelayMs > 0) {
      setBoardRevealDelayMs(revealDelayMs);
      startFinalActionBetAnimation(previousState, message);
      startPotCollectAnimation(previousState, message.state, message);
    }
    latestStateRef.current = message.state;
    if (shouldPlaySettlementAwardAnimation(previousState, message.state)) {
      beginSettlementAwardAnimation(previousState!, message.state, revealDelayMs, messageReceivedAt);
    } else {
      setState(message.state);
      setCountdownBase(buildCountdownBase(message.state, messageReceivedAt));
    }
    if (message.type === "table_joined") {
      if (message.account) setUser(message.account);
      pushLog(`${message.display_name} 入桌`, "success");
    }
    if (message.type === "hand_started") pushLog("新一局开始", "success");
    if (message.type === "state_sync") pushLog("状态同步", "success");
    if (message.type === "presence_update") {
      pushLog(`${message.display_name ?? message.player_id} ${message.connected ? "上线" : "离线"}`, "info");
    }
    if (message.type === "player_left") pushLog(`${message.display_name ?? message.player_id} 已离桌`, "info");
    if (message.type === "rebuy_succeeded") {
      setUser(message.account);
      setRebuyPrompt(null);
      pushLog(`补码成功 +${formatChips(message.buy_in)}`, "success");
    }
    if (message.type === "action_applied") {
      const suffix = message.result.is_timeout ? " 超时" : "";
      pushLog(`${message.result.actor_display_name ?? message.result.actor} ${translateAction(message.result.action)}${suffix}`, "info");
      playActionSound(message.result.action, message.result.amount);
      showActionToast(message);
    }
    if (message.type === "hand_started") playSound("deal");
  }

  function getAudioContext() {
    if (audioContextRef.current) return audioContextRef.current;
    const audioWindow = window as Window & typeof globalThis & { webkitAudioContext?: typeof AudioContext };
    const AudioContextCtor = window.AudioContext ?? audioWindow.webkitAudioContext;
    if (!AudioContextCtor) return null;
    audioContextRef.current = new AudioContextCtor();
    return audioContextRef.current;
  }

  function playActionSound(action: string, amount: number) {
    if (action === "fold") {
      playSound("fold");
      return;
    }
    if (action === "check") {
      playSound("check");
      return;
    }
    if (action === "all_in") {
      playSound("all_in");
      return;
    }
    if (action === "raise" || action === "bet") {
      playSound("raise");
      return;
    }
    if (action === "call" || amount > 0) playSound("call");
  }

  function playSound(name: SoundName) {
    if (!soundUnlockedRef.current) return;
    const context = getAudioContext();
    if (!context) return;
    if (context.state === "suspended") void context.resume();
    const nowTime = context.currentTime;
    switch (name) {
      case "deal":
        playTone(context, 520, 0.045, "triangle", nowTime, 0.032);
        playTone(context, 690, 0.05, "triangle", nowTime + 0.055, 0.028);
        break;
      case "fold":
        playNoise(context, 0.09, nowTime, 0.032, 620);
        break;
      case "check":
        playTone(context, 360, 0.055, "sine", nowTime, 0.025);
        break;
      case "call":
        playTone(context, 430, 0.06, "triangle", nowTime, 0.028);
        playNoise(context, 0.07, nowTime + 0.025, 0.025, 1_200);
        break;
      case "raise":
        playTone(context, 470, 0.055, "triangle", nowTime, 0.03);
        playTone(context, 760, 0.07, "triangle", nowTime + 0.065, 0.032);
        playNoise(context, 0.08, nowTime + 0.11, 0.022, 1_450);
        break;
      case "all_in":
        playTone(context, 360, 0.075, "sawtooth", nowTime, 0.032);
        playTone(context, 540, 0.085, "sawtooth", nowTime + 0.08, 0.034);
        playTone(context, 820, 0.12, "triangle", nowTime + 0.17, 0.038);
        break;
      case "chip_collect":
        playNoise(context, 0.1, nowTime, 0.028, 1_700);
        playTone(context, 610, 0.05, "triangle", nowTime + 0.035, 0.022);
        break;
      case "showdown":
        playTone(context, 300, 0.11, "triangle", nowTime, 0.026);
        playTone(context, 460, 0.12, "triangle", nowTime + 0.09, 0.03);
        break;
      case "win":
        playTone(context, 620, 0.07, "triangle", nowTime, 0.032);
        playTone(context, 820, 0.08, "triangle", nowTime + 0.08, 0.035);
        playTone(context, 1_080, 0.12, "triangle", nowTime + 0.18, 0.038);
        break;
    }
  }

  function playTone(
    context: AudioContext,
    frequency: number,
    duration: number,
    type: OscillatorType,
    startTime: number,
    volume: number
  ) {
    const oscillator = context.createOscillator();
    const gain = context.createGain();
    oscillator.type = type;
    oscillator.frequency.setValueAtTime(frequency, startTime);
    gain.gain.setValueAtTime(0.0001, startTime);
    gain.gain.exponentialRampToValueAtTime(volume, startTime + 0.008);
    gain.gain.exponentialRampToValueAtTime(0.0001, startTime + duration);
    oscillator.connect(gain);
    gain.connect(context.destination);
    oscillator.start(startTime);
    oscillator.stop(startTime + duration + 0.02);
  }

  function playNoise(
    context: AudioContext,
    duration: number,
    startTime: number,
    volume: number,
    highpassFrequency: number
  ) {
    const sampleCount = Math.max(1, Math.floor(context.sampleRate * duration));
    const buffer = context.createBuffer(1, sampleCount, context.sampleRate);
    const channel = buffer.getChannelData(0);
    for (let index = 0; index < sampleCount; index += 1) {
      const fade = 1 - index / sampleCount;
      channel[index] = (Math.random() * 2 - 1) * fade;
    }
    const source = context.createBufferSource();
    const filter = context.createBiquadFilter();
    const gain = context.createGain();
    source.buffer = buffer;
    filter.type = "highpass";
    filter.frequency.setValueAtTime(highpassFrequency, startTime);
    gain.gain.setValueAtTime(volume, startTime);
    gain.gain.exponentialRampToValueAtTime(0.0001, startTime + duration);
    source.connect(filter);
    filter.connect(gain);
    gain.connect(context.destination);
    source.start(startTime);
    source.stop(startTime + duration + 0.02);
  }

  function showActionToast(message: ServerMessage) {
    if (message.type !== "action_applied") return;
    const actor = message.state.players.find((player) => player.player_id === message.result.actor);
    if (!actor) return;
    const toast = {
      id: actionToastIdRef.current++,
      playerId: actor.player_id,
      ...getActionToastContent(message.result.action, message.result.amount, actor?.status)
    };
    setActionToasts((current) => [...current, toast]);
    window.setTimeout(() => {
      setActionToasts((current) => current.filter((item) => item.id !== toast.id));
    }, 1000);
  }

  function shouldPlaySettlementAwardAnimation(previousState: TableState | null, nextState: TableState) {
    return Boolean(
      previousState &&
        previousState.hand_id === nextState.hand_id &&
        !previousState.settlement &&
        nextState.settlement &&
        nextState.hand_id &&
        settlementDisplayHandIdsRef.current.has(nextState.hand_id) &&
        Object.values(nextState.settlement.payouts ?? {}).some((amount) => amount > 0)
    );
  }

  function beginSettlementAwardAnimation(
    previousState: TableState,
    nextState: TableState,
    pendingBoardRevealDelayMs: number,
    messageReceivedAt: number
  ) {
    clearSettlementAnimationTimers();
    setState(buildPreSettlementDisplayState(previousState, nextState));
    setCountdownBase(null);
    setSettlementPotAnimations([]);
    setShowdownRevealAnimations([]);
    setShowdownHighlightActive(false);
    // Settlement snapshots may already have cleared the live betting area.
    // Use the award amounts so the pot stays visible throughout the showdown reveal.
    setSettlementDisplayPotAmount(getSettlementTotalPotAmount(nextState));
    setStackBoostPlayerIds([]);

    const awards = getSettlementAnimationAwards(nextState);
    const boardCompletionDelayMs = getSettlementBoardCompletionDelayMs(
      nextState,
      pendingBoardRevealDelayMs,
      boardVisible,
      visibleBoardCount
    );
    const revealDelayMs = startShowdownRevealAnimation(nextState, boardCompletionDelayMs);
    if (!awards.length) {
      scheduleSettlementAnimationTimer(() => {
        if (latestStateRef.current?.hand_id !== nextState.hand_id || latestStateRef.current?.hand_active) return;
        setState(nextState);
        setCountdownBase(buildCountdownBase(nextState, messageReceivedAt));
        setSettlementDisplayPotAmount(null);
      }, revealDelayMs + SETTLEMENT_RESULT_WAIT_MS);
      return;
    }

    const initialDelayMs = revealDelayMs + 160;
    const awardStepMs =
      SETTLEMENT_POT_DISPLAY_LEAD_MS +
      SETTLEMENT_STACK_BOOST_DELAY_MS +
      SETTLEMENT_STACK_BOOST_MS +
      350;
    const nextStateDelayMs = SETTLEMENT_STACK_BOOST_DELAY_MS + SETTLEMENT_STACK_BOOST_MS;
    const remainingAwardAmount = (fromIndex: number) =>
      awards.slice(fromIndex).reduce((total, item) => total + item.amount, 0);

    awards.forEach((award, index) => {
      const startMs = initialDelayMs + index * awardStepMs;
      const flyStartMs = startMs + SETTLEMENT_POT_DISPLAY_LEAD_MS;
      scheduleSettlementAnimationTimer(() => {
        setStackBoostPlayerIds([]);
        setSettlementDisplayPotAmount(award.amount);
      }, startMs);
      scheduleSettlementAnimationTimer(() => {
        // Keep the not-yet-distributed side pots visible while the current pot flies.
        setSettlementDisplayPotAmount(remainingAwardAmount(index + 1));
        startSettlementAwardPotFlyAnimation(nextState, award);
      }, flyStartMs);
      scheduleSettlementAnimationTimer(() => {
        setStackBoostPlayerIds(getAwardPayoutWinnerIds(award));
        setState(buildAwardDisplayState(previousState, nextState, awards.slice(0, index + 1)));
      }, flyStartMs + SETTLEMENT_STACK_BOOST_DELAY_MS);
      scheduleSettlementAnimationTimer(() => {
        setSettlementPotAnimations([]);
      }, flyStartMs + nextStateDelayMs);
    });

    const finalDelayMs =
      initialDelayMs +
      (awards.length - 1) * awardStepMs +
      SETTLEMENT_POT_DISPLAY_LEAD_MS +
      SETTLEMENT_STACK_BOOST_DELAY_MS +
      SETTLEMENT_STACK_BOOST_MS +
      SETTLEMENT_RESULT_WAIT_MS;
    scheduleSettlementAnimationTimer(() => {
      if (latestStateRef.current?.hand_id !== nextState.hand_id || latestStateRef.current?.hand_active) return;
      setState(nextState);
      setCountdownBase(buildCountdownBase(nextState, messageReceivedAt));
      setSettlementDisplayPotAmount(null);
      setSettlementPotAnimations([]);
      setStackBoostPlayerIds([]);
    }, finalDelayMs);
  }

  function buildPreSettlementDisplayState(previousState: TableState, nextState: TableState): TableState {
    const previousPlayers = new Map(previousState.players.map((player) => [player.player_id, player]));
    return {
      ...nextState,
      hand_active: false,
      acting_seat: null,
      action_start_at: null,
      action_deadline_at: null,
      pending_restart_hand_start_at: null,
      settlement: null,
      players: nextState.players.map((player) => {
        const previousPlayer = previousPlayers.get(player.player_id);
        const payout = nextState.settlement?.payouts?.[player.player_id] ?? 0;
        const finalStreetContribution = Math.max(
          0,
          player.total_committed - (previousPlayer?.total_committed ?? player.total_committed)
        );
        return previousPlayer
          ? {
              ...player,
              stack: player.stack - payout,
              current_bet: previousPlayer.current_bet + finalStreetContribution,
              total_committed: player.total_committed
            }
          : player;
      })
    };
  }

  function startShowdownRevealAnimation(nextState: TableState, boardCompletionDelayMs: number) {
    if (!isShowdownSettlement(nextState.settlement)) return 0;
    const revealPlayers = (
      isAllInShowdownSettlement(nextState)
        ? getAllInShowdownRevealPlayerInfos(nextState)
        : getShowdownRevealWinnerInfos(nextState)
    )
      .filter((winner) => winner.hole_cards.length > 0);
    if (!revealPlayers.length) return 0;

    const reveals = revealPlayers.map((player) => ({
      id: showdownRevealAnimationIdRef.current++,
      playerId: player.player_id,
      displayName: player.display_name,
      holeCards: player.hole_cards,
      bestCards: player.best_cards,
      handName: player.hand_name
    }));

    setShowdownRevealAnimations(reveals);
    playSound("showdown");
    const highlightStartDelayMs = Math.max(
      SHOWDOWN_CARD_FLIP_MS + SHOWDOWN_HIGHLIGHT_WAIT_MS,
      boardCompletionDelayMs > 0 ? boardCompletionDelayMs + SHOWDOWN_HIGHLIGHT_WAIT_MS : 0
    );
    scheduleSettlementAnimationTimer(() => {
      setShowdownHighlightActive(true);
    }, highlightStartDelayMs);
    return highlightStartDelayMs + SHOWDOWN_HIGHLIGHT_MS + SHOWDOWN_POT_WAIT_MS;
  }

  function startSettlementAwardPotFlyAnimation(nextState: TableState, award: SettlementAward) {
    const table = tableRef.current;
    const pot = table?.querySelector<HTMLElement>(".pot-chip");
    if (!table || !pot) return;
    const tableRect = table.getBoundingClientRect();
    const potRect = pot.getBoundingClientRect();
    const fromX = potRect.left + potRect.width / 2 - tableRect.left;
    const fromY = potRect.top + potRect.height / 2 - tableRect.top;
    const animations = Object.entries(award.payouts ?? {})
      .filter(([, amount]) => amount > 0)
      .map(([winnerId, amount]) => {
        const target = playerNodeRefs.current[winnerId];
        if (!target) return null;
        const targetRect = target.getBoundingClientRect();
        const toX = targetRect.left + targetRect.width / 2 - tableRect.left;
        const toY = targetRect.top + targetRect.height / 2 - tableRect.top;
        return {
          id: settlementPotAnimationIdRef.current++,
          winnerId,
          amount,
          fromX,
          fromY,
          moveX: toX - fromX,
          moveY: toY - fromY
        };
      })
      .filter((item): item is SettlementPotAnimation => Boolean(item));
    setSettlementPotAnimations(animations);
    if (animations.length) playSound("win");
  }

  function getSettlementAnimationAwards(nextState: TableState) {
    const awards = (nextState.settlement?.awards ?? []).filter(
      (award) => award.amount > 0 && Object.values(award.payouts ?? {}).some((amount) => amount > 0)
    );
    if (awards.length) return awards;

    const payouts = Object.fromEntries(
      Object.entries(nextState.settlement?.payouts ?? {}).filter(([, amount]) => amount > 0)
    );
    const amount = Object.values(payouts).reduce((total, chips) => total + chips, 0);
    return amount > 0
      ? [{
          amount,
          winner_ids: Object.keys(payouts),
          payouts,
          hand_name: null,
          winning_cards: [],
          is_return: false
        }]
      : [];
  }

  function getSettlementTotalPotAmount(nextState: TableState) {
    const awardTotal = (nextState.settlement?.awards ?? [])
      .reduce((total, award) => total + Math.max(0, award.amount), 0);
    return awardTotal > 0 ? awardTotal : Math.max(0, nextState.pot_amount);
  }

  function getAwardPayoutWinnerIds(award: SettlementAward) {
    return Object.entries(award.payouts ?? {})
      .filter(([, amount]) => amount > 0)
      .map(([playerId]) => playerId);
  }

  function buildAwardDisplayState(
    previousState: TableState,
    nextState: TableState,
    settledAwards: SettlementAward[]
  ): TableState {
    const baseState = buildPreSettlementDisplayState(previousState, nextState);
    const cumulativePayouts = settledAwards.reduce<Record<string, number>>((result, award) => {
      for (const [playerId, amount] of Object.entries(award.payouts ?? {})) {
        result[playerId] = (result[playerId] ?? 0) + amount;
      }
      return result;
    }, {});

    return {
      ...baseState,
      players: baseState.players.map((player) => ({
        ...player,
        stack: player.stack + (cumulativePayouts[player.player_id] ?? 0)
      }))
    };
  }

  function scheduleSettlementAnimationTimer(callback: () => void, delayMs: number) {
    const timer = window.setTimeout(callback, delayMs);
    settlementAnimationTimersRef.current.push(timer);
  }

  function clearSettlementAnimationTimers() {
    for (const timer of settlementAnimationTimersRef.current) {
      window.clearTimeout(timer);
    }
    settlementAnimationTimersRef.current = [];
  }

  function setHoleCardsRef(position: number, node: HTMLDivElement | null) {
    holeCardRefs.current[position] = node;
  }

  function setPlayerNodeRef(playerId: string | undefined, node: HTMLElement | null) {
    if (!playerId) return;
    playerNodeRefs.current[playerId] = node;
  }

  function updateDiscardVectors(positions: number[]) {
    const table = tableRef.current;
    if (!table) return;
    const target = table.querySelector<HTMLElement>(".community-wrap") ?? table;
    const targetRect = target.getBoundingClientRect();
    const targetX = targetRect.left + targetRect.width / 2;
    const targetY = targetRect.top + targetRect.height / 2;

    for (const position of positions) {
      const cards = holeCardRefs.current[position];
      if (!cards) continue;
      const cardsRect = cards.getBoundingClientRect();
      const cardsX = cardsRect.left + cardsRect.width / 2;
      const cardsY = cardsRect.top + cardsRect.height / 2;
      cards.style.setProperty("--fold-x", `${Math.round(targetX - cardsX)}px`);
      cards.style.setProperty("--fold-y", `${Math.round(targetY - cardsY)}px`);
    }
  }

  function startFinalActionBetAnimation(previousState: TableState | null, message: ServerMessage) {
    if (!previousState || message.type !== "action_applied" || message.result.amount <= 0) return;
    const actor = previousState.players.find((player) => player.player_id === message.result.actor);
    if (!actor) return;
    const animation = {
      id: betAnimationIdRef.current++,
      playerId: actor.player_id,
      amount: message.result.amount
    };
    setBetAnimations((current) => [...current, animation]);
    window.setTimeout(() => {
      setBetAnimations((current) => current.filter((item) => item.id !== animation.id));
    }, 1100);
  }

  function startPotCollectAnimation(
    previousState: TableState | null,
    nextState: TableState,
    message: ServerMessage
  ) {
    if (!previousState) return;
    const actorId = message.type === "action_applied" ? message.result.actor : null;
    const actorAmount = message.type === "action_applied" ? message.result.amount : 0;
    const collectItems = previousState.players
      .filter((player) => player.current_bet > 0)
      .map((player) => ({
        id: potCollectAnimationIdRef.current++,
        playerId: player.player_id,
        amount: player.current_bet + (player.player_id === actorId ? actorAmount : 0)
      }))
      .filter((item) => item.amount > 0);
    if (!collectItems.length) return;
    window.setTimeout(() => {
      playSound("chip_collect");
      setPotCollectAnimations((current) => [...current, ...collectItems]);
      window.setTimeout(() => {
        setPotCollectAnimations((current) => current.filter((item) => !collectItems.some((next) => next.id === item.id)));
      }, 900);
    }, 950);
  }

  function send(payload: Record<string, unknown>) {
    if (socketRef.current?.readyState !== WebSocket.OPEN) {
      pushLog("请先连接", "error");
      return;
    }
    socketRef.current.send(JSON.stringify(payload));
  }

  function maybeOpenRebuyPrompt(nextState: TableState, receivedAt: number) {
    if (!user || !nextState.hand_id || !nextState.settlement) return;
    if (rebuyPromptHandledHandIdsRef.current.has(nextState.hand_id)) return;
    const selfPlayer = nextState.players.find((player) => player.player_id === user.user_id);
    if (!selfPlayer || !selfPlayer.connected || selfPlayer.stack > 0) return;
    setRebuyPrompt((current) => {
      if (current?.handId === nextState.hand_id) return current;
      return {
        handId: nextState.hand_id!,
        buyIn: getTableBuyIn(nextState),
        minBuyIn: getTableBuyIn(nextState),
        maxBuyIn: Math.max(getTableBuyIn(nextState), nextState.big_blind * 100),
        deadlineAt: receivedAt + REBUY_PROMPT_TIMEOUT_MS
      };
    });
  }

  function confirmRebuy() {
    if (!user || !rebuyPrompt) return;
    rebuyPromptHandledHandIdsRef.current.add(rebuyPrompt.handId);
    send({ type: "rebuy", buy_in: rebuyPrompt.buyIn });
  }

  function closeTableFromServer() {
    socketRef.current?.close();
    setStatus("closed");
    resetTableRuntimeState();
    closeTableHistory();
    setScreen("lobby");
    if (token) {
      window.setTimeout(() => {
        void loadMe(token);
      }, 300);
    }
  }

  function closeSocketAfterOutboundFlush(socket: WebSocket, maxWaitMs = 1500, minWaitMs = 350) {
    const startedAt = performance.now();
    const closeWhenReady = () => {
      if (socket.readyState !== WebSocket.OPEN) return;
      const elapsedMs = performance.now() - startedAt;
      if ((socket.bufferedAmount === 0 && elapsedMs >= minWaitMs) || elapsedMs >= maxWaitMs) {
        socket.close();
        return;
      }
      window.setTimeout(closeWhenReady, 50);
    };
    closeWhenReady();
  }

  function act(action: string, amount?: number) {
    if (isActionCountdownLocked || actionPendingRef.current) {
      pushLog("请等待翻牌完成", "info");
      return;
    }
    if (!isMyTurn || socketRef.current?.readyState !== WebSocket.OPEN) return;
    actionPendingRef.current = true;
    setActionPending(true);
    const payload = { type: "act", action, ...(amount ? { amount } : {}) };
    pushLog(amount ? `发送 ${action} ${formatChips(amount)}` : `发送 ${action}`, "info");
    send(payload);
  }

  function exitTable() {
    const socket = socketRef.current;
    if (socket?.readyState === WebSocket.OPEN && user) {
      socket.send(JSON.stringify({ type: "leave_table" }));
      closeSocketAfterOutboundFlush(socket);
    } else {
      socket?.close();
    }
    setStatus("closed");
    resetTableRuntimeState();
    closeTableHistory();
    setScreen("lobby");
    if (token) {
      window.setTimeout(() => {
        void loadMe(token);
      }, 300);
    }
  }

  function logout() {
    socketRef.current?.close();
    localStorage.removeItem("texas_token");
    setToken("");
    setUser(null);
    setScreen("lobby");
  }

  function logoutAdmin() {
    localStorage.removeItem("texas_admin_token");
    setAdminToken("");
    setAdminAuthReady(false);
    setAdminUsers([]);
    setAdminUsersTotal(0);
    setAdminPlayingUsers(0);
    setAdminUsersNextOffset(null);
    setAdminSelectedUser(null);
    setAdminLedgerEntries([]);
    setAdminLedgerTotal(0);
    setAdminLedgerNextOffset(null);
    setAdminAdjustAmount("1000");
    setAdminAdjustNote("");
    setAdminExchangeOrders([]);
    setAdminExchangeTotal(0);
    setAdminExchangeNextOffset(null);
    setAdminRechargeOrders([]);
    setAdminRechargeTotal(0);
    setAdminRechargeNextOffset(null);
      setAdminCouponOrders([]);
      setAdminCouponTotal(0);
      setAdminCouponNextOffset(null);
    window.history.pushState({}, "", "/");
    setScreen("lobby");
  }

  const tableHistoryMainWinnerInfos = tableHistorySelectedHand ? getMainPotWinnerInfosFromHistory(tableHistorySelectedHand) : [];
  const tableHistorySideWinnerInfos = tableHistorySelectedHand ? getSidePotWinnerInfosFromHistory(tableHistorySelectedHand) : [];
  const shouldRevealTableHistoryWinnerCards = Boolean(tableHistorySelectedHand && shouldRevealHistoryWinnerCards(tableHistorySelectedHand));
  const tableHistorySelfInfo = tableHistorySelectedHand && user
    ? getHistoryPlayerInfo(tableHistorySelectedHand, user.user_id)
    : null;

  if (screen === "admin") {
    if (!adminAuthReady || !adminToken.trim()) {
      return (
        <main className="auth-screen">
          <section className="auth-card admin-auth-card">
            <span className="eyebrow">后台管理</span>
            <h1>管理员登录</h1>
            <p>输入后台密钥后进入用户列表、流水查询和人工调整页面。</p>
            <input
              placeholder="ADMIN_TOKEN"
              value={adminToken}
              onChange={(event) => setAdminToken(event.target.value)}
            />
            <button onClick={submitAdminAuth} disabled={adminUsersLoading}>
              {adminUsersLoading ? "验证中" : "进入后台"}
            </button>
            {adminError && <div className="admin-error">{adminError}</div>}
            <button
              className="ghost"
              onClick={() => {
                window.history.pushState({}, "", "/");
                setScreen("lobby");
              }}
            >
              返回大厅
            </button>
          </section>
        </main>
      );
    }

    return (
      <>
        <AdminPanel
          adminToken={adminToken}
          apiBaseUrl={apiBaseUrl}
        adminError={adminError}
        users={adminUsers}
        usersLoading={adminUsersLoading}
        usersTotal={adminUsersTotal}
        playingUsers={adminPlayingUsers}
        usersNextOffset={adminUsersNextOffset}
        selectedUser={adminSelectedUser}
        ledgerEntries={adminLedgerEntries}
        ledgerLoading={adminLedgerLoading}
        ledgerTotal={adminLedgerTotal}
        ledgerCreditTotal={ledgerCreditTotal}
        ledgerDebitTotal={ledgerDebitTotal}
        inviteData={adminInviteData}
        ledgerNextOffset={adminLedgerNextOffset}
        adjustAmount={adminAdjustAmount}
        adjustNote={adminAdjustNote}
        onChangeAdjustAmount={setAdminAdjustAmount}
        onChangeAdjustNote={setAdminAdjustNote}
        onRefreshUsers={() => void loadAdminUsers()}
        onLoadMoreUsers={loadMoreAdminUsers}
        onSelectUser={(userRecord) => void selectAdminUser(userRecord)}
        onRefreshLedger={() => {
          if (adminSelectedUser) void loadAdminUserLedger(adminSelectedUser.user_id);
        }}
        onLoadMoreLedger={() => {
          if (adminSelectedUser && adminLedgerNextOffset !== null) {
            void loadAdminUserLedger(adminSelectedUser.user_id, adminLedgerNextOffset);
          }
        }}
        onSubmitAdjust={() => void submitAdminAdjust()}
        exchangeOrders={adminExchangeOrders}
        exchangeLoading={adminExchangeLoading}
        exchangeTotal={adminExchangeTotal}
        exchangeNextOffset={adminExchangeNextOffset}
        onRefreshExchange={() => void loadAdminExchangeOrders()}
        onLoadMoreExchange={() => {
          if (adminExchangeNextOffset !== null) void loadAdminExchangeOrders(adminExchangeNextOffset);
        }}
        onUpdateExchange={(order, status) => void updateAdminExchangeOrder(order, status)}
        rechargeOrders={adminRechargeOrders}
        rechargeLoading={adminRechargeLoading}
        rechargeTotal={adminRechargeTotal}
        rechargeNextOffset={adminRechargeNextOffset}
        onRefreshRecharge={(filters) => void loadAdminRechargeOrders(0, undefined, filters)}
        onLoadMoreRecharge={(filters) => {
          if (adminRechargeNextOffset !== null) void loadAdminRechargeOrders(adminRechargeNextOffset, undefined, filters);
        }}
        onUpdateRecharge={(order, status) => void updateAdminExchangeOrder(order, status)}
        couponOrders={adminCouponOrders}
        couponLoading={adminCouponLoading}
        couponTotal={adminCouponTotal}
        couponNextOffset={adminCouponNextOffset}
        onRefreshCoupons={() => void loadAdminCouponOrders()}
        onLoadMoreCoupons={() => {
          if (adminCouponNextOffset !== null) void loadAdminCouponOrders(adminCouponNextOffset);
        }}
        onSaveCouponRedeemPoints={(order, redeemPoints) => void updateAdminCouponRedeemPoints(order, redeemPoints)}
        exchangeSettings={adminExchangeSettings}
        settingsLoading={adminSettingsLoading}
        settingsSaving={adminSettingsSaving}
        onRefreshSettings={() => void loadAdminExchangeSettings()}
        onSaveSettings={(settings) => void saveAdminExchangeSettings(settings)}
        rakeSettings={adminRakeSettings}
        rakeSettingsSaving={adminRakeSettingsSaving}
        onRefreshRakeSettings={(tier) => void loadAdminRakeSettings(tier)}
        onSaveRakeSettings={(settings) => void saveAdminRakeSettings(settings)}
        rakeStats={adminRakeStats}
        onRefreshRakeStats={() => void loadAdminRakeStats()}
        rakeStatsFilters={adminRakeStatsFilters}
        onChangeRakeStatsFilters={setAdminRakeStatsFilters}
        auditLogs={adminAuditLogs}
        onRefreshAuditLogs={() => void loadAdminAuditLogs()}
        cleanupLoading={adminCleanupLoading}
        onCleanupData={(date) => void submitAdminCleanup(date)}
          supportConversations={adminSupportConversations}
          supportLoading={adminSupportLoading}
          onRefreshSupport={() => void loadAdminSupportConversations()}
          onLogout={logoutAdmin}
        />
        <AdminReasonModal
          state={adminReasonModal}
          onChange={(value) => setAdminReasonModal((current) => current ? { ...current, value } : current)}
          onClose={() => setAdminReasonModal(null)}
          onConfirm={() => {
            if (!adminReasonModal?.value.trim()) return;
            const { order, status, value } = adminReasonModal;
            setAdminReasonModal(null);
            void updateAdminExchangeOrder(order, status, value);
          }}
        />
        {authSuccess && (
          <button type="button" className="auth-success-toast" onClick={() => setAuthSuccess("")}>
            {authSuccess}
          </button>
        )}
      </>
    );
  }

  if (screen === "lobby") {
    return (
      <main className="lobby-screen">
        <header className="lobby-header">
          <div className="lobby-brand">
            <div className="lobby-brand__logo" aria-label="风月德州 Logo">风</div>
            <div>
              <h1>风月德州</h1>
              <p>FENGYUE TEXAS GAME</p>
            </div>
          </div>
          <div className="lobby-header__actions">
            <button className="icon-button" aria-label="游戏规则" title="游戏规则" onClick={() => setRulesOpen(true)}>
              <BookOpen size={18} />
            </button>
            <button className="icon-button" aria-label="联系客服" title="联系客服" onClick={() => setSupportOpen(true)}>
              <MessageCircle size={18} />
            </button>
            {false && externalSiteUrl && /^https?:\/\//i.test(externalSiteUrl) && (
              <button
                className="icon-button"
                aria-label="打开网站"
                title="打开网站"
                onClick={() => window.open(externalSiteUrl, "_blank", "noopener,noreferrer")}
              >
                <ExternalLink size={18} />
              </button>
            )}
            <button className="icon-button" aria-label="退出" title="退出" onClick={logout}>
              <LogOut size={18} />
            </button>
          </div>
        </header>

        <div className="lobby-account-strip">
          <div className="lobby-account-points">
            <span>积分</span>
            <strong>{user ? formatChips(user.chips) : "-"}</strong>
          </div>
          {user ? (
            <div className="lobby-account-actions">
              <button type="button" onClick={() => { setAssetTab("assets"); setAssetModalOpen(true); }}>资产</button>
              <button type="button" className="lobby-account-user" title="当前用户">{user.nickname}</button>
            </div>
          ) : (
            <div className="lobby-guest-actions">
              <button type="button" className="lobby-test-login" onClick={() => setTestAuthOpen(true)}>
                登录
              </button>
            </div>
          )}
        </div>

        <div className="lobby-tabs">
          <button className={lobbyTab === "match" ? "selected" : ""} onClick={() => setLobbyTab("match")}>
            <Zap size={16} />
            玩家对战
          </button>
          <button className={lobbyTab === "history" ? "selected" : ""} onClick={() => setLobbyTab("history")}>
            <History size={16} />
            牌局记录
          </button>
        </div>

        {lobbyTab === "match" ? (
          <section className="match-card">
            <strong>选择盲注</strong>
            <div className="blind-options">
              {blindOptions.map((option) => (
                <button
                  key={option.label}
                  className={option.bigBlind === selectedBlind.bigBlind ? "selected" : ""}
                  onClick={() => {
                    setSelectedBlind(option);
                    setSelectedBuyIn(clampBuyInForBlind(getMaxBuyInForBlind(option), option, user?.chips ?? 0));
                  }}
                >
                  {option.label}
                </button>
              ))}
            </div>
            <div className="buy-in-card">
              <div className="buy-in-card__head">
                <strong>买入筹码</strong>
                <span>{formatChips(selectedBuyIn)}</span>
              </div>
              <input
                type="range"
                min={buyInMin}
                max={Math.max(buyInMin, affordableBuyInMax)}
                step={selectedBlind.bigBlind}
                value={Math.min(selectedBuyIn, Math.max(buyInMin, affordableBuyInMax))}
                disabled={!canAffordMinBuyIn}
                onChange={(event) => setSelectedBuyIn(Number(event.target.value))}
              />
              <div className="buy-in-card__range">
                <span>最低 20BB · {formatChips(buyInMin)}</span>
                <span>最高 100BB · {formatChips(buyInMax)}</span>
              </div>
              {!canAffordMinBuyIn && (
                <p className="buy-in-card__warning">余额不足最低买入，请先充值。</p>
              )}
            </div>
            <button className="match-button" onClick={quickMatch} disabled={!user || !canAffordMinBuyIn}>
              <Zap size={18} />
              {user ? "开始匹配" : "请先登录"}
            </button>
          </section>
        ) : lobbyTab === "bot" ? (
          <section className="match-card bot-match-card">
            <strong>选择盲注</strong>
            <div className="blind-options">
              {blindOptions.map((option) => (
                <button
                  key={option.label}
                  className={option.bigBlind === selectedBlind.bigBlind ? "selected" : ""}
                  onClick={() => {
                    setSelectedBlind(option);
                    setSelectedBuyIn(clampBuyInForBlind(getMaxBuyInForBlind(option), option, user?.chips ?? 0));
                  }}
                >
                  {option.label}
                </button>
              ))}
            </div>
            <strong>电脑人数</strong>
            <div className="bot-difficulty-options bot-count-options">
              {([
                [1, "单挑"],
                [3, "四人桌"],
                [5, "六人桌"]
              ] as Array<[BotCount, string]>).map(([value, label]) => (
                <button
                  key={value}
                  className={botCount === value ? "selected" : ""}
                  onClick={() => setBotCount(value)}
                >
                  <strong>{label}</strong>
                </button>
              ))}
            </div>
            <strong>电脑难度</strong>
            <div className="bot-difficulty-options">
              {([
                ["hard", "困难"],
                ["expert", "专家"]
              ] as Array<[BotDifficulty, string]>).map(([value, label]) => (
                <button
                  key={value}
                  className={botDifficulty === value ? "selected" : ""}
                  onClick={() => setBotDifficulty(value)}
                >
                  <strong>{label}</strong>
                </button>
              ))}
            </div>
            <div className="buy-in-card">
              <div className="buy-in-card__head">
                <strong>买入筹码</strong>
                <span>{formatChips(selectedBuyIn)}</span>
              </div>
              <input
                type="range"
                min={buyInMin}
                max={Math.max(buyInMin, affordableBuyInMax)}
                step={selectedBlind.bigBlind}
                value={Math.min(selectedBuyIn, Math.max(buyInMin, affordableBuyInMax))}
                disabled={!canAffordMinBuyIn}
                onChange={(event) => setSelectedBuyIn(Number(event.target.value))}
              />
              <div className="buy-in-card__range">
                <span>最低 20BB · {formatChips(buyInMin)}</span>
                <span>最高 100BB · {formatChips(buyInMax)}</span>
              </div>
              {!canAffordMinBuyIn && <p className="buy-in-card__warning">余额不足最低买入，请先充值。</p>}
            </div>
            <button className="match-button" onClick={startBotMatch} disabled={!canAffordMinBuyIn}>
              <CircleDot size={18} />
              {user ? "开始电脑对战" : "请先登录"}
            </button>
          </section>
        ) : user ? (
          <HistoryPanel
            records={handRecords}
            selectedHand={selectedHand}
            currentUserId={user?.user_id ?? null}
            loading={historyLoading}
            total={historyTotal}
            hasMore={historyNextOffset !== null}
            onRefresh={() => loadHandHistory()}
            onLoadMore={loadMoreHandHistory}
            onOpen={openHandDetail}
          />
        ) : (
          <section className="match-card lobby-login-hint">
            <p>请先登录普通账号，牌局记录会与您的账号绑定。</p>
            <button className="lobby-test-login lobby-login-hint__button" onClick={() => setTestAuthOpen(true)}>
              登录
            </button>
          </section>
        )}

        {false && <ExchangeModal
          open={exchangeModalOpen}
          user={user}
          loading={exchangeLoading}
          direction={exchangeDirection}
          points={exchangePoints}
          tokenAmount={exchangeTokenAmount}
          txId={exchangeTxId}
          pointsPerToken={exchangePointsPerToken}
          onClose={() => setExchangeModalOpen(false)}
          onChangeDirection={setExchangeDirection}
          onChangePoints={setExchangePoints}
          onChangeTokenAmount={setExchangeTokenAmount}
          onChangeTxId={setExchangeTxId}
          onSubmit={createExchangeOrder}
        />}
        <AssetModal
          open={assetModalOpen}
          tab={assetTab}
          onTabChange={(nextTab) => {
            setAssetTab(nextTab);
            if (nextTab === "benefits") void openOperations();
            if (nextTab === "invite") void openInvites();
          }}
          user={user}
          entries={ledgerEntries}
          rechargeOrders={rechargeOrders}
          rechargeOrdersTotal={rechargeOrdersTotal}
          summary={walletSummary}
          loading={ledgerLoading || rechargeOrdersLoading || walletSummaryLoading}
          filter={assetFilter}
          onFilterChange={setAssetFilter}
          onClose={() => setAssetModalOpen(false)}
        >
          {assetTab === "recharge" && <RechargeModal
            open points={rechargePoints} note={rechargeNote} couponCode={rechargeCouponCode}
            images={rechargeImages} error={rechargeError} loading={rechargeLoading}
            onChangePoints={setRechargePoints} onChangeNote={setRechargeNote}
            onChangeCouponCode={setRechargeCouponCode} onChangeImages={handleRechargeImages}
            onOpenPaymentGuide={openPaymentGuide} onSubmit={() => void submitRechargeRequest()}
            onClose={() => setAssetTab("assets")} embedded
          />}
          {assetTab === "withdraw" && <WithdrawModal
            open balance={user?.chips ?? 0} points={withdrawPoints} channel={withdrawChannel}
            note={withdrawNote} images={withdrawImages} error={withdrawError} loading={withdrawLoading}
            onChangePoints={setWithdrawPoints} onChangeChannel={setWithdrawChannel}
            onChangeNote={setWithdrawNote} onChangeImages={handleWithdrawImages}
            onSubmit={() => void submitWithdrawRequest()} onClose={() => setAssetTab("assets")} embedded
          />}
          {assetTab === "benefits" && <OperationsModal
            open summary={operationsSummary} loading={operationsLoading}
            month={checkinMonth} dates={checkinDates} calendarLoading={checkinCalendarLoading}
            onChangeMonth={changeCheckinMonth}
            onClose={() => setAssetTab("assets")}
            onCheckin={() => void submitOperationsCheckin()} embedded
          />}
          {assetTab === "invite" && <InvitePanel summary={operationsSummary} data={inviteData} loading={inviteLoading} error={inviteError} onRetry={() => void openInvites()} onClaim={async () => { await apiRequest("/operations/invites/claim", { method: "POST" }); await openOperations(); }} />}
        </AssetModal>
        <PaymentGuideModal url={paymentGuideUrl} onClose={() => setPaymentGuideUrl("")} />
        <TestAuthModal
          open={testAuthOpen}
          mode={testAuthMode}
          username={testUsername}
          password={testPassword}
          nickname={testNickname}
          emailCode={emailCode}
          emailCodeSending={emailCodeSending}
          emailCodeCooldown={emailCodeCooldown}
          inviteCode={testInviteCode}
          error={authError}
          loading={false}
          onClose={() => setTestAuthOpen(false)}
          onChangeMode={(value) => { setTestAuthMode(value); setAuthError(""); }}
          onChangeUsername={(value) => { setTestUsername(value); setEmailCode(""); setEmailCodeSentAt(0); setAuthError(""); }}
          onChangePassword={(value) => { setTestPassword(value); setAuthError(""); }}
          onChangeNickname={(value) => { setTestNickname(value); setAuthError(""); }}
          onChangeEmailCode={(value) => { setEmailCode(value); setAuthError(""); }}
          onSendEmailCode={() => void sendRegistrationCode()}
          onSendResetCode={async (email) => { await apiRequest("/auth/password-reset-code", { method: "POST", body: JSON.stringify({ email }) }); }}
          onResetPassword={async (email, code, newPassword) => { await apiRequest("/auth/password-reset", { method: "POST", body: JSON.stringify({ email, email_code: code, new_password: newPassword }) }); }}
          onChangeInviteCode={(value) => { setTestInviteCode(value); setAuthError(""); }}
          onSubmit={() => void submitTestAuth()}
        />
        {authSuccess && (
          <button type="button" className="auth-success-toast" onClick={() => setAuthSuccess("")}>
            {authSuccess}
          </button>
        )}
        <RulesModal open={rulesOpen} onClose={() => setRulesOpen(false)} />
        <SupportChatModal
          open={supportOpen}
          apiBaseUrl={apiBaseUrl}
          token={token}
          onClose={() => setSupportOpen(false)}
        />
      </main>
    );
  }

  return (
    <main className="mobile-game">
      <header className="mobile-topbar">
        <div className="table-top-summary">
          <button onClick={exitTable}>退出</button>
          <strong className="table-room-title">{tableId}</strong>
          <button
            className="table-history-trigger"
            title="牌局记录"
            aria-label="牌局记录"
            onClick={openTableHistory}
          >
            <History size={15} />
            牌局记录
          </button>
        </div>
      </header>

      <section className="mobile-table" ref={tableRef}>
        <div className="table-status">
          <StatusPill status={status} />
          <button onClick={() => send({ type: "state_sync" })}>
            <RotateCcw size={14} />
          </button>
        </div>

        <div className="community-wrap">
          <div className={`mobile-board ${boardVisible ? "board-visible" : "board-hidden"}`}>
            {visibleBoardCards.map((card, index) => (
              <div
                key={index}
                className={`community-card-shell ${revealingBoardIndices.includes(index) ? "revealing" : ""} ${isShowdownHighlightActive ? (showdownDisplayHighlights.board.has(card) ? "showdown-hit" : "showdown-miss") : ""}`}
                style={{ "--reveal-delay": `${revealingBoardIndices.indexOf(index) * BOARD_REVEAL_STAGGER_MS}ms` } as CSSProperties}
              >
                <CardView card={card} highlight={isShowdownHighlightActive && showdownDisplayHighlights.board.has(card)} />
              </div>
            ))}
          </div>
          <div className="pot-chip">
            <CircleDot size={14} />
            底池 {formatChips(settlementDisplayPotAmount ?? state?.pot_amount ?? 0)}
          </div>
        </div>

        {isDealing && <DealAnimation seatViews={seatViews} buttonSeat={state?.button_seat ?? null} />}

        {countdownSeconds !== null && countdownBase && (
          <div
            className={`turn-timer ${countdownDisplay?.phase === "action" && countdownSeconds <= 5 ? "danger" : ""} ${countdownDisplay?.phase === "time_bank" ? "time-bank" : ""} ${countdownBase.kind === "initial_start" ? "pending" : ""}`}
          >
            <Clock3 size={16} />
            {countdownBase.kind === "initial_start" && <span>等待开局</span>}
            <strong>{countdownSeconds}s</strong>
          </div>
        )}

        <RulesModal open={rulesOpen} onClose={() => setRulesOpen(false)} />

        {showMatchmakingHint && (
          <div className="matchmaking-hint">
            <span className="matchmaking-hint__dot" />
            <strong>牌局匹配中</strong>
          </div>
        )}

        <div className="mobile-seats">
          {seatViews.map((view) => (
            <Seat
              key={`${view.position}-${view.label}`}
              player={view.player}
              state={state}
              toasts={actionToasts.filter((toast) => toast.playerId === view.player?.player_id)}
              position={view.position}
              label={view.label}
              isSelf={view.player?.player_id === user?.user_id}
              marker={getSeatMarker(state, view.player)}
              isActing={state?.acting_seat === view.player?.seat_no}
              isStackBoosting={Boolean(view.player && stackBoostPlayerIds.includes(view.player.player_id))}
              isDiscarding={discardingPositions.includes(view.position)}
              showdownReveal={showdownRevealAnimations.find((animation) => animation.playerId === view.player?.player_id) ?? null}
              showdownHighlightActive={showdownHighlightActive}
              showdownHighlightCards={view.player ? showdownDisplayHighlights.byPlayer[view.player.player_id] ?? new Set<string>() : new Set<string>()}
              onHoleCardsRef={setHoleCardsRef}
              onPlayerNodeRef={setPlayerNodeRef}
            />
          ))}
        </div>

        <div className="table-bets" aria-hidden="true">
          {seatViews.map((view) => (
            <BetBadge key={`bet-${view.position}-${view.player?.player_id ?? view.label}`} view={view} />
          ))}
          {betAnimations.map((animation) => {
            const view = seatViews.find((item) => item.player?.player_id === animation.playerId);
            if (!view) return null;
            return (
              <div key={animation.id} className={`table-bet-pop table-bet-${view.position}`}>
                +{formatChips(animation.amount)}
              </div>
            );
          })}
          {potCollectAnimations.map((animation) => {
            const view = seatViews.find((item) => item.player?.player_id === animation.playerId);
            if (!view) return null;
            return (
              <div key={animation.id} className={`pot-collect-chip table-bet-${view.position}`}>
                {formatChips(animation.amount)}
              </div>
            );
          })}
        </div>

        {settlementPotAnimations.map((animation) => (
          <div
            key={animation.id}
            className="settlement-pot-fly"
            style={
              {
                "--from-x": `${animation.fromX}px`,
                "--from-y": `${animation.fromY}px`,
                "--move-x": `${animation.moveX}px`,
                "--move-y": `${animation.moveY}px`
              } as CSSProperties
            }
          >
            +{formatChips(animation.amount)}
          </div>
        ))}

        {self && (
          <SelfPlayerCard
            player={self}
            state={state}
            toasts={actionToasts.filter((toast) => toast.playerId === self.player_id)}
            marker={getSeatMarker(state, self)}
            isActing={isMyTurn}
            isStackBoosting={stackBoostPlayerIds.includes(self.player_id)}
            onPlayerNodeRef={setPlayerNodeRef}
          />
        )}

        {self && self.status !== "waiting" && self.hole_cards.length > 0 && (
          <div className={`my-hand ${self.status === "folded" ? "folded" : ""} ${selfShowdownReveal ? "revealing" : ""}`}>
            {(selfShowdownReveal?.holeCards ?? self.hole_cards).map((card, index) => (
              <div
                key={card ?? index}
                className={`my-hand-card my-hand-card-${index} ${
                  selfShowdownReveal && showdownHighlightActive
                    ? (showdownDisplayHighlights.byPlayer[self.player_id]?.has(card) ? "showdown-hit" : "showdown-miss")
                    : ""
                }`}
                style={{ "--showdown-card-delay": `${index * 110}ms` } as CSSProperties}
              >
                <CardView
                  card={card}
                  highlight={Boolean(
                    selfShowdownReveal &&
                      showdownHighlightActive &&
                      showdownDisplayHighlights.byPlayer[self.player_id]?.has(card)
                  )}
                />
              </div>
            ))}
            {(selfShowdownReveal?.handName || selfLiveHandName) && (
              <strong className="my-hand-type">
                {selfShowdownReveal?.handName ? formatHistoryHandName(selfShowdownReveal.handName) : selfLiveHandName}
              </strong>
            )}
          </div>
        )}

        {showSettlement && (
          <div className="mobile-result-backdrop" onClick={() => setDismissedSettlementHandId(state?.hand_id ?? null)}>
            <div className="mobile-result" onClick={(event) => event.stopPropagation()}>
              <div className="mobile-result__header">
                <strong>结算完成</strong>
              </div>

              <div className="mobile-result__section">
                <span className="mobile-result__label">公共牌</span>
                <div className="mobile-result__cards">
                  {settlementBoard.map((card) => (
                    <div
                      key={card}
                      className={getSettlementCardClassName(card, settlementDisplayHighlights.board)}
                    >
                      <CardView card={card} highlight={settlementDisplayHighlights.board.has(card)} />
                    </div>
                  ))}
                </div>
              </div>

              {state && state.settlement && (
                <div className="mobile-result__fee-summary">
                  <span>底池总额 {formatChips(getSettlementTotalPotAmount(state))}</span>
                  <span className="mobile-result__fee">服务费 -{formatChips(state.settlement.total_rake ?? 0)}</span>
                </div>
              )}

              {shouldRevealSettlementWinnerCards && mainSettlementWinners.length > 0 && (
                <div className="mobile-result__section">
                  <span className="mobile-result__label">主池赢家牌</span>
                  <div className="mobile-result__winners">
                    {mainSettlementWinners.map((winner) => (
                      <SettlementWinnerCard
                        key={`main-${winner.awardIndex}-${winner.player_id}`}
                        winner={winner}
                        highlightCards={settlementDisplayHighlights.byPlayer[winner.player_id] ?? new Set<string>()}
                      />
                    ))}
                  </div>
                </div>
              )}

              {shouldRevealSettlementWinnerCards && sideSettlementWinners.length > 0 && (
                <div className="mobile-result__section">
                  <span className="mobile-result__label">分池赢家牌</span>
                  <div className="mobile-result__winners">
                    {sideSettlementWinners.map((winner) => (
                      <SettlementWinnerCard
                        key={`side-${winner.awardIndex}-${winner.player_id}`}
                        winner={winner}
                        highlightCards={settlementDisplayHighlights.byPlayer[winner.player_id] ?? new Set<string>()}
                      />
                    ))}
                  </div>
                </div>
              )}

              <div className="mobile-result__auto-next">
                {rebuyPrompt ? "等待补码确认" : settlementRestartSeconds !== null ? `自动进入下一轮 ${settlementRestartSeconds}s` : "自动进入下一轮"}
              </div>
            </div>
          </div>
        )}

        {rebuyPrompt && (
          <div className="rebuy-prompt" onClick={(event) => event.stopPropagation()}>
            <div className="rebuy-prompt__timer">{rebuyPromptSeconds}s</div>
            <div>
              <strong>筹码已输完</strong>
              <p>选择补充筹码，范围为 20BB–100BB。</p>
              <input
                className="rebuy-prompt__range"
                type="range"
                min={rebuyPrompt.minBuyIn}
                max={rebuyPrompt.maxBuyIn}
                step={state?.big_blind ?? rebuyPrompt.minBuyIn}
                value={rebuyPrompt.buyIn}
                onChange={(event) => setRebuyPrompt((current) => current ? { ...current, buyIn: Number(event.target.value) } : current)}
              />
              <div className="rebuy-prompt__range-labels">
                <span>{formatChips(rebuyPrompt.minBuyIn)}</span>
                <strong>{formatChips(rebuyPrompt.buyIn)}</strong>
                <span>{formatChips(rebuyPrompt.maxBuyIn)}</span>
              </div>
              <small>
                {(user?.chips ?? 0) < rebuyPrompt.minBuyIn
                  ? `当前余额不足 ${formatChips(rebuyPrompt.minBuyIn)}，倒计时结束后自动退出房间。`
                  : "余额不足或超时将自动退出房间。"}
              </small>
            </div>
            <div className="rebuy-prompt__actions">
              <button onClick={confirmRebuy} disabled={(user?.chips ?? 0) < rebuyPrompt.buyIn}>继续玩</button>
              <button className="ghost" onClick={exitTable}>离开</button>
            </div>
          </div>
        )}

        {tableHistoryOpen && (
          <div className="table-history-modal" onClick={closeTableHistory}>
            <div className="table-history-panel" onClick={(event) => event.stopPropagation()}>
              <div className="table-history-panel__header">
                <div>
                  <strong>牌局记录</strong>
                </div>
                <div className="table-history-panel__actions">
                  <button onClick={() => loadTableHandHistory()} disabled={tableHistoryLoading}>
                    <RotateCcw size={15} />
                    {tableHistoryLoading ? "刷新中" : "刷新"}
                  </button>
                  <button onClick={closeTableHistory}>
                    <X size={15} />
                    关闭
                  </button>
                </div>
              </div>

              <div className="table-history-panel__scroll">
                <div className="table-history-list-pane">
                  <p className="table-history-count">本房间共 {tableHistoryTotal} 手，当前显示 {tableHistoryRecords.length} 手</p>
                  <div className="table-history-list">
                    {tableHistoryRecords.length === 0 && (
                      <p className="empty-lobby">这个房间还没有完成过牌局。</p>
                    )}
                    {tableHistoryRecords.map((record) => {
                      const winRole = getHistorySummaryWinRole(record, user?.user_id ?? null);
                      return (
                        <button
                          key={record.hand_id}
                          className={`history-item ${tableHistorySelectedHand?.hand_id === record.hand_id ? "active" : ""}`}
                          onClick={() => openTableHandDetail(record.hand_id)}
                        >
                          <span>{formatDateTime(record.ended_at)}</span>
                          <strong>
                            {formatBlind(record.small_blind, record.big_blind)}
                          </strong>
                          <em>{translateEndReason(record.end_reason)}</em>
                          {winRole && <i className={`history-win-badge ${winRole}`}>{getHistoryWinRoleLabel(winRole)}</i>}
                        </button>
                      );
                    })}
                  </div>

                  {tableHistoryNextOffset !== null && (
                    <button className="history-more" onClick={loadMoreTableHandHistory} disabled={tableHistoryLoading}>
                      {tableHistoryLoading ? "加载中" : "加载更多"}
                    </button>
                  )}
                </div>

                <div className="table-history-detail-pane">
                  {tableHistorySelectedHand ? (
                    <HistoryDetail
                      hand={tableHistorySelectedHand}
                      mainWinnerInfos={tableHistoryMainWinnerInfos}
                      sideWinnerInfos={tableHistorySideWinnerInfos}
                      shouldRevealWinnerCards={shouldRevealTableHistoryWinnerCards}
                      selfInfo={tableHistorySelfInfo}
                    />
                  ) : (
                    <p className="empty-lobby">选择左侧牌局查看详情。</p>
                  )}
                </div>
              </div>
            </div>
          </div>
        )}
      </section>

      {state?.hand_active && self?.status === "active" ? (
      <ActionBarV2
          isMyTurn={isMyTurn}
          canFold
          isDealing={isDealing}
          isActionLocked={isActionCountdownLocked}
          pendingStartSeconds={countdownBase?.kind === "initial_start" ? countdownSeconds : null}
          stack={self.stack}
          currentRoundBet={self.current_bet}
          tableCurrentBet={state.current_bet}
          minRaise={state.min_raise}
          bigBlind={state.big_blind}
          potAmount={state.settled_pot_amount}
          isPreflop={state.street === "preflop"}
          maxRaiseAmount={maxRaiseAmount}
          raiseAmount={raiseAmount}
          setRaiseAmount={setRaiseAmount}
          actionPending={actionPending}
          onAction={act}
        />
      ) : (
        <div className="mobile-action-bar waiting">等待下一轮</div>
      )}

    </main>
  );
}

function LedgerPanel({
  user,
  entries,
  loading,
  summary,
  summaryLoading,
  total,
  hasMore,
  onRefresh,
  onLoadMore,
  exchangeOrders,
  exchangePoints,
  exchangeLoading,
  onChangeExchangePoints,
  onExchange,
  exchangeDirection,
  onChangeExchangeDirection,
  exchangeTokenAmount,
  onChangeExchangeTokenAmount,
  exchangeTxId,
  onChangeExchangeTxId,
  exchangeModalOpen,
  onOpenExchange,
  onCloseExchange
}: {
  user: AuthUser | null;
  entries: LedgerEntry[];
  loading: boolean;
  summary: WalletSummary | null;
  summaryLoading: boolean;
  total: number;
  hasMore: boolean;
  onRefresh: () => void;
  onLoadMore: () => void;
  exchangeOrders: ExchangeOrder[];
  exchangePoints: string;
  exchangeLoading: boolean;
  onChangeExchangePoints: (value: string) => void;
  onExchange: () => void;
  exchangeDirection: ExchangeOrder["direction"];
  onChangeExchangeDirection: (value: ExchangeOrder["direction"]) => void;
  exchangeTokenAmount: string;
  onChangeExchangeTokenAmount: (value: string) => void;
  exchangeTxId: string;
  onChangeExchangeTxId: (value: string) => void;
  exchangeModalOpen: boolean;
  onOpenExchange: () => void;
  onCloseExchange: () => void;
}) {
  return (
    <section className="ledger-card">
      <div className="ledger-balance">
        <div className="ledger-balance__content">
          <span>账户余额</span>
          <strong>{formatChips(user?.chips ?? 0)}</strong>
          <p>上桌买入和补码会扣除余额；离桌会返还桌面剩余筹码。</p>
        </div>
        <div className="ledger-balance__actions">
          <button type="button" onClick={onOpenExchange}>兑换</button>
        </div>
      </div>

      <div className="wallet-summary-grid" aria-busy={summaryLoading}>
        <WalletSummaryItem label="上桌支出" value={summary?.table_spend ?? 0} tone="negative" />
        <WalletSummaryItem label="离桌返还" value={summary?.table_cash_out ?? 0} tone="positive" />
        <WalletSummaryItem label="牌桌净额" value={summary?.table_net ?? 0} tone={(summary?.table_net ?? 0) >= 0 ? "positive" : "negative"} />
      </div>

      {false && exchangeModalOpen && (
      <div className="exchange-modal" onClick={onCloseExchange}>
        <section className="exchange-modal__dialog" onClick={(event) => event.stopPropagation()}>
      <div className="exchange-card">
        <div>
          <strong>积分 / ODIN 兑换</strong>
          <span>兑换比例（动态）积分：1 ODIN</span>
        </div>
        <div className="exchange-direction-tabs">
          <button
            className={exchangeDirection === "points_to_odin" ? "selected" : ""}
            onClick={() => onChangeExchangeDirection("points_to_odin")}
          >
            积分 → ODIN
          </button>
          <button
            className={exchangeDirection === "odin_to_points" ? "selected" : ""}
            onClick={() => onChangeExchangeDirection("odin_to_points")}
          >
            ODIN → 积分
          </button>
        </div>
        <div className="exchange-form">
          {exchangeDirection === "points_to_odin" ? (
            <input
              inputMode="numeric"
              min="1"
              placeholder="输入兑换积分"
              value={exchangePoints}
              onChange={(event) => onChangeExchangePoints(event.target.value.replace(/[^\d]/g, ""))}
            />
          ) : (
            <input
              inputMode="decimal"
              placeholder="输入已转入的 ODIN 数量"
              value={exchangeTokenAmount}
              onChange={(event) => onChangeExchangeTokenAmount(event.target.value.replace(/[^\d.]/g, ""))}
            />
          )}
          <button
            type="button"
            onClick={onExchange}
            disabled={exchangeLoading || (exchangeDirection === "points_to_odin" ? !exchangePoints : !exchangeTokenAmount || !exchangeTxId)}
          >
            {exchangeLoading ? "处理中" : "创建兑换订单"}
          </button>
        </div>
        {exchangeDirection === "odin_to_points" && (
          <input
            className="exchange-tx-input"
            placeholder="粘贴链上交易 ID / tx_id"
            value={exchangeTxId}
            onChange={(event) => onChangeExchangeTxId(event.target.value.trim())}
          />
        )}
        {!user?.wallet_address && <p className="exchange-warning">请先连接并绑定 Odin 钱包后再兑换。</p>}
        <div className="exchange-orders">
          <strong>最近兑换订单</strong>
          {exchangeOrders.length === 0 ? (
            <span>暂无兑换订单</span>
          ) : exchangeOrders.map((order) => (
            <div key={order.order_id} className="exchange-order">
              <span>{order.direction === "points_to_odin"
                ? `${formatChips(order.points_amount)} 积分 → ${order.token_amount} ${order.token_ticker}`
                : `${order.token_amount} ${order.token_ticker} → ${formatChips(order.points_amount)} 积分`}</span>
              <em>{translateExchangeStatus(order.status)}</em>
            </div>
          ))}
        </div>
      </div>
        </section>
      </div>
      )}

      <div className="history-title">
        <strong>资金流水</strong>
        <button onClick={onRefresh} disabled={loading}>
          <RotateCcw size={15} />
          {loading ? "刷新中" : "刷新"}
        </button>
      </div>

      <div className="ledger-list">
        <p className="table-history-count">共 {total} 条，当前显示 {entries.length} 条</p>
        {entries.length === 0 && <p className="empty-lobby">暂无资产流水，签到或入桌后会出现记录。</p>}
        {entries.map((entry) => (
          <article key={entry.ledger_id} className="ledger-item">
            <div>
              <strong>{translateLedgerKind(entry.kind)}</strong>
              <span>{formatDateTime(entry.created_at)}</span>
              {(entry.table_id || entry.hand_id) && (
                <em>
                  {entry.table_id ? `桌 ${entry.table_id}` : ""}
                  {entry.hand_id ? " · 本手记录" : ""}
                </em>
              )}
            </div>
            <div className="ledger-item__amount">
              <strong className={entry.amount >= 0 ? "positive" : "negative"}>
                {formatSignedChips(entry.amount)}
              </strong>
              <span>余额 {formatChips(entry.balance_after)}</span>
            </div>
          </article>
        ))}
      </div>

      {hasMore && (
        <button className="history-more" onClick={onLoadMore} disabled={loading}>
          {loading ? "加载中" : "加载更多"}
        </button>
      )}
    </section>
  );
}

function AssetModal({
  open,
  tab,
  onTabChange,
  children,
  user,
  entries,
  rechargeOrders,
  rechargeOrdersTotal,
  summary,
  loading,
  filter,
  onFilterChange,
  onClose
}: {
  open: boolean;
  tab: "assets" | "recharge" | "withdraw" | "benefits" | "invite";
  onTabChange: (tab: "assets" | "recharge" | "withdraw" | "benefits" | "invite") => void;
  children?: React.ReactNode;
  user: AuthUser | null;
  entries: LedgerEntry[];
  rechargeOrders: ExchangeOrder[];
  rechargeOrdersTotal: number;
  summary: WalletSummary | null;
  loading: boolean;
  filter: "all" | "recharge" | "withdraw" | "game";
  onFilterChange: (value: "all" | "recharge" | "withdraw" | "game") => void;
  onClose: () => void;
}) {
  if (!open) return null;
  const mergedAllItems = buildAssetLedgerItems(entries, rechargeOrders);
  const displayedItems = mergedAllItems.filter((item) => matchesAssetItemFilter(item, filter));
  const filterCounts = {
    all: mergedAllItems.length,
    recharge: mergedAllItems.filter((item) => matchesAssetItemFilter(item, "recharge")).length,
    withdraw: mergedAllItems.filter((item) => matchesAssetItemFilter(item, "withdraw")).length,
    game: mergedAllItems.filter((item) => matchesAssetItemFilter(item, "game")).length
  };
  const filterItems: Array<[typeof filter, string]> = [
    ["all", "全部"],
    ["recharge", "充值"],
    ["withdraw", "提现"],
    ["game", "对局"]
  ];
  return (
    <div className="asset-modal" onClick={onClose}>
      <section className="asset-modal__dialog" onClick={(event) => event.stopPropagation()}>
        <div className="asset-modal__brand">
          <div className="lobby-brand__logo">风</div>
          <div>
            <span>FENGYUE CARD GAMES</span>
            <h2>资产</h2>
          </div>
          <button className="asset-modal__close" type="button" onClick={onClose} aria-label="关闭资产">
            <X size={18} />
          </button>
        </div>

        <nav className="asset-main-tabs" aria-label="资产功能">
          {([ ["assets", "资产"], ["recharge", "充值"], ["withdraw", "下分"], ["benefits", "签到"], ["invite", "邀请"] ] as const).map(([value, label]) => (
            <button key={value} type="button" className={tab === value ? "selected" : ""} onClick={() => onTabChange(value)}>{label}</button>
          ))}
        </nav>

        {tab === "assets" ? <>

        <div className="asset-modal__summary">
          <div>
            <span>当前资产</span>
            <strong>{formatChips(user?.chips ?? 0)}</strong>
          </div>
          <div>
            <span>累计记录</span>
            <strong>
              {formatChips(ledgerTotalForAssetDisplay(mergedAllItems.length, rechargeOrders.length, rechargeOrdersTotal))}
            </strong>
          </div>
        </div>

        <div className="asset-modal__filters">
          {filterItems.map(([value, label]) => (
            <button key={value} className={filter === value ? "selected" : ""} onClick={() => onFilterChange(value)}>
              {label} <small>({filterCounts[value]})</small>
            </button>
          ))}
        </div>

        <div className="asset-modal__list">
          {loading ? (
            <p className="asset-modal__empty">正在加载记录...</p>
          ) : displayedItems.length === 0 ? (
            <p className="asset-modal__empty">暂无记录</p>
          ) : (
            displayedItems.map((item) => item.type === "game" ? (
              <article key={item.id} className="asset-modal__item asset-modal__item--game">
                <div>
                  <strong>对局结算</strong>
                  <span>{formatDateTime(item.createdAt)}</span>
                  <em>买入 {formatChips(Math.abs(item.buyIn))} / 返还 {formatChips(item.cashOut)}</em>
                </div>
                <div>
                  <span>此次输赢</span>
                  <strong className={item.net >= 0 ? "positive" : "negative"}>
                    {formatSignedChips(item.net)}
                  </strong>
                  <span>余额 {formatChips(item.balanceAfter)}</span>
                </div>
              </article>
            ) : item.type === "recharge_request" ? (
              <article key={item.order.order_id} className="asset-modal__item asset-modal__item--recharge">
                <div>
                  <strong>{item.order.direction === "withdraw" ? "申请下分" : "申请充值"}</strong>
                  <span>{formatDateTime(item.order.created_at)}</span>
                  {item.order.status === "failed" && item.order.failure_reason && (
                    <em className="asset-modal__recharge-failure">
                      {item.order.failure_reason}
                    </em>
                  )}
                </div>
                <div>
                  <strong className={item.order.direction === "withdraw" ? "negative" : "positive"}>
                    {item.order.direction === "withdraw" ? "-" : "+"}{formatChips(item.order.points_amount)}
                  </strong>
                  <span className={`asset-modal__status asset-modal__status--${item.order.status}`}>
                    {translateRechargeStatus(item.order.status)}
                  </span>
                  <span>
                    余额 {formatChips(item.balanceAfter ?? user?.chips ?? 0)}
                  </span>
                </div>
              </article>
            ) : (
              <article key={item.entry.ledger_id} className="asset-modal__item">
                <div>
                  <strong>{translateLedgerKind(item.entry.kind)}</strong>
                  <span>{formatDateTime(item.entry.created_at)}</span>
                </div>
                <div>
                  <strong className={item.entry.amount >= 0 ? "positive" : "negative"}>
                    {formatSignedChips(item.entry.amount)}
                  </strong>
                  <span>余额 {formatChips(item.entry.balance_after)}</span>
                </div>
              </article>
            ))
          )}
        </div>

        </> : <div className="asset-modal__embedded">{children}</div>}

      </section>
    </div>
  );
}

function RechargeModal({
  open,
  embedded = false,
  points,
  note,
  couponCode,
  images,
  error,
  loading,
  onChangePoints,
  onChangeNote,
  onChangeCouponCode,
  onChangeImages,
  onOpenPaymentGuide,
  onSubmit,
  onClose
}: {
  open: boolean;
  embedded?: boolean;
  points: string;
  note: string;
  couponCode: string;
  images: string[];
  error: string;
  loading: boolean;
  onChangePoints: (value: string) => void;
  onChangeNote: (value: string) => void;
  onChangeCouponCode: (value: string) => void;
  onChangeImages: (files: FileList | null) => void;
  onOpenPaymentGuide: (channel: PaymentChannel) => void;
  onSubmit: () => void;
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <div className={embedded ? "recharge-modal recharge-modal--embedded" : "recharge-modal"} onClick={embedded ? undefined : onClose}>
      <section className="recharge-modal__dialog" onClick={(event) => event.stopPropagation()}>
        {!embedded && <header className="recharge-modal__header">
          <div>
            <span>账户资产</span>
            <h2>申请充值</h2>
          </div>
          <button type="button" onClick={onClose} aria-label="关闭充值窗口">
            <X size={18} />
          </button>
        </header>}
        <p className="recharge-modal__notice">
          提交申请后不会立即增加积分，管理员审核通过后才会到账。
        </p>
        <div className="recharge-modal__amount-field">
          <span>充值积分</span>
          <div className="recharge-modal__amount-options" role="radiogroup" aria-label="充值积分">
            {rechargePointOptions.map((option) => (
              <button
                key={option}
                type="button"
                className={points === String(option) ? "selected" : ""}
                role="radio"
                aria-checked={points === String(option)}
                onClick={() => onChangePoints(String(option))}
              >
                {formatChips(option)}
              </button>
            ))}
          </div>
        </div>
        <label>
          优惠码（选填）
          <input
            type="text"
            maxLength={100}
            placeholder="请输入优惠码"
            value={couponCode}
            onChange={(event) => onChangeCouponCode(event.target.value)}
          />
        </label>
        <div className="recharge-modal__payment-guides">
          <span>付款方式</span>
          <div>
            <button type="button" onClick={() => onOpenPaymentGuide("wechat")}>微信</button>
            <button type="button" onClick={() => onOpenPaymentGuide("alipay")}>支付宝</button>
            <button type="button" onClick={() => onOpenPaymentGuide("usdt")}>USDT</button>
          </div>
        </div>
        <label>
          付款凭证 / 付款说明
          <textarea
            rows={4}
            placeholder="请填写付款渠道、付款时间、订单号或其他凭证信息"
            value={note}
            onChange={(event) => onChangeNote(event.target.value)}
          />
        </label>
        <label>
          上传付款凭证图片（最多 3 张）
          <input
            type="file"
            accept="image/png,image/jpeg,image/webp,image/gif"
            multiple
            onChange={(event) => onChangeImages(event.target.files)}
          />
        </label>
        {images.length > 0 && (
          <div className="recharge-modal__image-preview">
            {images.map((image, index) => (
              <img key={`${image.slice(0, 24)}-${index}`} src={image} alt={`付款凭证 ${index + 1}`} />
            ))}
          </div>
        )}
        {error && <p className="recharge-modal__error">{error}</p>}
        <div className="recharge-modal__actions">
          <button type="button" className="ghost" onClick={onClose}>取消</button>
          <button type="button" onClick={onSubmit} disabled={loading}>
            {loading ? "提交中" : "提交充值申请"}
          </button>
        </div>
      </section>
    </div>
  );
}

function WithdrawModal({
  open,
  embedded = false,
  balance,
  points,
  channel,
  note,
  images,
  error,
  loading,
  onChangePoints,
  onChangeChannel,
  onChangeNote,
  onChangeImages,
  onSubmit,
  onClose
}: {
  open: boolean;
  embedded?: boolean;
  balance: number;
  points: string;
  channel: PaymentChannel;
  note: string;
  images: string[];
  error: string;
  loading: boolean;
  onChangePoints: (value: string) => void;
  onChangeChannel: (value: PaymentChannel) => void;
  onChangeNote: (value: string) => void;
  onChangeImages: (files: FileList | null) => void;
  onSubmit: () => void;
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <div className={embedded ? "recharge-modal recharge-modal--embedded" : "recharge-modal"} onClick={embedded ? undefined : onClose}>
      <section className="recharge-modal__dialog" onClick={(event) => event.stopPropagation()}>
        {!embedded && <header className="recharge-modal__header">
          <div>
            <span>账户资产</span>
            <h2>申请下分</h2>
          </div>
          <button type="button" onClick={onClose} aria-label="关闭下分窗口">
            <X size={18} />
          </button>
        </header>}
        <p className="recharge-modal__notice">
          提交申请后会冻结对应积分，管理员审核失败或取消时自动退回。
        </p>
        <label>
          下分积分
          <input
            inputMode="numeric"
            placeholder="请输入下分积分"
            value={points}
            onChange={(event) => {
              const next = event.target.value.replace(/[^\d]/g, "");
              const amount = Number(next);
              onChangePoints(next && Number.isFinite(amount) && amount > balance ? String(balance) : next);
            }}
          />
        </label>
        <p className="recharge-modal__balance">当前余额 {formatChips(balance)}</p>
        <div className="recharge-modal__payment-guides">
          <span>下分方式</span>
          <div>
            {([
              ["wechat", "微信"],
              ["alipay", "支付宝"],
              ["usdt", "USDT"]
            ] as const).map(([value, label]) => (
              <button
                key={value}
                type="button"
                className={channel === value ? "selected" : ""}
                onClick={() => onChangeChannel(value)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        <label>
          下分说明
          <textarea
            rows={4}
            placeholder="请填写收款账号、姓名、链地址或其他说明"
            value={note}
            onChange={(event) => onChangeNote(event.target.value)}
          />
        </label>
        <label>
          上传下分凭证图片（最多 3 张）
          <input
            type="file"
            accept="image/png,image/jpeg,image/webp,image/gif"
            multiple
            onChange={(event) => onChangeImages(event.target.files)}
          />
        </label>
        {images.length > 0 && (
          <div className="recharge-modal__image-preview">
            {images.map((image, index) => (
              <img key={`${image.slice(0, 24)}-${index}`} src={image} alt={`下分凭证 ${index + 1}`} />
            ))}
          </div>
        )}
        {error && <p className="recharge-modal__error">{error}</p>}
        <div className="recharge-modal__actions">
          <button type="button" className="ghost" onClick={onClose}>取消</button>
          <button type="button" onClick={onSubmit} disabled={loading}>
            {loading ? "提交中" : "提交下分申请"}
          </button>
        </div>
      </section>
    </div>
  );
}

function PaymentGuideModal({ url, onClose }: { url: string; onClose: () => void }) {
  if (!url) return null;
  const downloadUrl = url.startsWith("data:") ? url : `${url}&download=true`;
  return (
    <div className="payment-guide-modal" onClick={onClose}>
      <section className="payment-guide-modal__dialog" onClick={(event) => event.stopPropagation()}>
        <header className="recharge-modal__header">
          <div>
            <span>付款方式</span>
            <h2>扫码付款</h2>
          </div>
          <button type="button" onClick={onClose} aria-label="关闭付款图片">
            <X size={18} />
          </button>
        </header>
        <img className="payment-guide-modal__image" src={url} alt="付款收款码" />
        <a className="payment-guide-modal__download" href={downloadUrl} download="payment-code">
          下载图片
        </a>
      </section>
    </div>
  );
}

function PaymentImageGallery({ images, onOpen }: { images?: string[]; onOpen: (image: string) => void }) {
  if (!images?.length) return null;
  return (
    <div className="admin-payment-images">
      <div>
        {images.slice(0, 3).map((image, index) => (
          <button
            type="button"
            key={`${image.slice(0, 24)}-${index}`}
            onClick={() => onOpen(image)}
            aria-label={`查看用户付款凭证 ${index + 1}`}
          >
            <img src={image} alt={`用户付款凭证 ${index + 1}`} />
          </button>
        ))}
      </div>
    </div>
  );
}

function ExchangeModal({
  open,
  user,
  loading,
  direction,
  points,
  tokenAmount,
  txId,
  pointsPerToken,
  onClose,
  onChangeDirection,
  onChangePoints,
  onChangeTokenAmount,
  onChangeTxId,
  onSubmit
}: {
  open: boolean;
  user: AuthUser | null;
  loading: boolean;
  direction: ExchangeOrder["direction"];
  points: string;
  tokenAmount: string;
  txId: string;
  pointsPerToken: number | null;
  onClose: () => void;
  onChangeDirection: (value: ExchangeOrder["direction"]) => void;
  onChangePoints: (value: string) => void;
  onChangeTokenAmount: (value: string) => void;
  onChangeTxId: (value: string) => void;
  onSubmit: (direction?: ExchangeOrder["direction"]) => void;
}) {
  if (!open) return null;
  const rechargeDisabled = loading || !tokenAmount || !txId;
  const withdrawDisabled = loading || !points;
  return (
    <div className="exchange-modal" onClick={onClose}>
      <section className="exchange-modal__dialog" onClick={(event) => event.stopPropagation()}>
        <div className="history-title">
          <strong>充值提现 <small className="exchange-rate-inline">
            兑换比例：{pointsPerToken === null ? "读取中..." : `${formatChips(pointsPerToken)} = 1 ODIN`}
          </small></strong>
          <button type="button" onClick={onClose}>关闭</button>
        </div>
        <div className="exchange-card exchange-card--section">
          <div>
            <strong>充值</strong>
          </div>
          <div className="exchange-form exchange-form--stacked">
            <input
              inputMode="decimal"
              placeholder="输入已转入的 ODIN 数量"
              value={tokenAmount}
              onChange={(event) => onChangeTokenAmount(event.target.value.replace(/[^\d.]/g, ""))}
            />
            <input
              className="exchange-tx-input"
              placeholder="粘贴链上交易 ID / tx_id"
              value={txId}
              onChange={(event) => onChangeTxId(event.target.value.trim())}
            />
            <button
              type="button"
              onClick={() => onSubmit("odin_to_points")}
              disabled={rechargeDisabled}
            >
              {loading ? "处理中" : "提交充值申请"}
            </button>
          </div>
        </div>
        <div className="exchange-card exchange-card--section">
          <div>
            <strong>提现</strong>
          </div>
          <div className="exchange-form">
            <input
              inputMode="numeric"
              placeholder="输入兑换积分"
              value={points}
              onChange={(event) => onChangePoints(event.target.value.replace(/[^\d]/g, ""))}
            />
            <button
              type="button"
              onClick={() => onSubmit("points_to_odin")}
              disabled={withdrawDisabled}
            >
              {loading ? "处理中" : "提交提现申请"}
            </button>
          </div>
        </div>
        <div className="exchange-notice">
          <div className="exchange-notice__title">玩家钱包 <span>→</span> 官方资金链 <span>→</span> 积分账本</div>
          <p>赢家收益按照底池 5% 收取平台服务费，最低 1 积分，封顶 3BB。</p>
          <p>玩家钱包充值到资金链属于风月平台内部转账，手续费为 0，转多少到账多少。</p>
          <p>玩家提现手续费为 0，由风月平台足额处理，玩家收到的金额不会减少。</p>
          <p>代币转账产生的工费与转账路由方资金链承担，不从玩家钱包或积分余额中扣除。</p>
          <p>资金链手续费余额不足时暂停提现并通知管理员补充，不要求玩家垫付。</p>
          <p>每笔操作上关联链交易哈希。</p>
        </div>
      </section>
    </div>
  );
}

// 账号登录与注册弹窗。
function OperationsModal({
  open,
  embedded = false,
  summary,
  loading,
  month,
  dates,
  calendarLoading,
  onChangeMonth,
  onClose,
  onCheckin
}: {
  open: boolean;
  embedded?: boolean;
  summary: { invite_code: string; invite_link: string; checked_in_today: boolean; total_rewards: number } | null;
  loading: boolean;
  month: string;
  dates: string[];
  calendarLoading: boolean;
  onChangeMonth: (offset: number) => void;
  onClose: () => void;
  onCheckin: () => void;
}) {
  if (!open) return null;
  const [year, monthNumber] = month.split("-").map(Number);
  const firstWeekday = (new Date(Date.UTC(year, monthNumber - 1, 1)).getUTCDay() + 6) % 7;
  const daysInMonth = new Date(Date.UTC(year, monthNumber, 0)).getUTCDate();
  const today = beijingDate(new Date());
  const checkedDates = new Set(dates);
  return (
    <div className={embedded ? "rules-modal rules-modal--embedded" : "rules-modal"} onClick={embedded ? undefined : onClose}>
      <section className="rules-modal__dialog" onClick={(event) => event.stopPropagation()}>
        {!embedded && <div className="history-title">
          <strong>签到</strong>
          <button className="icon-button" aria-label="关闭签到" onClick={onClose}><X size={18} /></button>
        </div>}
        {loading && !summary ? <p>加载中...</p> : summary && (
          <div className="rules-modal__content">
            <div className="checkin-calendar">
              <div className="checkin-calendar__header">
                <strong>{year} 年 {monthNumber} 月</strong>
                <div>
                  <button type="button" aria-label="上个月" title="上个月" onClick={() => onChangeMonth(-1)}><ChevronLeft size={18} /></button>
                  <button type="button" aria-label="下个月" title="下个月" onClick={() => onChangeMonth(1)}><ChevronRight size={18} /></button>
                </div>
              </div>
              <div className="checkin-calendar__grid" aria-busy={calendarLoading}>
                {["一", "二", "三", "四", "五", "六", "日"].map((day) => <span className="checkin-calendar__weekday" key={day}>{day}</span>)}
                {Array.from({ length: firstWeekday }, (_, index) => <span key={`empty-${index}`} />)}
                {Array.from({ length: daysInMonth }, (_, index) => {
                  const date = `${month}-${String(index + 1).padStart(2, "0")}`;
                  const checked = checkedDates.has(date);
                  return <div key={date} className={`checkin-calendar__day${checked ? " is-checked" : ""}${date === today ? " is-today" : ""}`} aria-label={`${date} ${checked ? "已签到" : "未签到"}`} title={`${date} ${checked ? "已签到" : "未签到"}`}>
                    <span>{index + 1}</span>{checked && <Check size={14} aria-hidden="true" />}
                  </div>;
                })}
              </div>
              {calendarLoading && <p>签到记录加载中...</p>}
              <button className="checkin-calendar__action" type="button" onClick={onCheckin} disabled={loading || summary.checked_in_today}>
                {summary.checked_in_today ? "今日已签到" : "今日签到"}
              </button>
            </div>
            <p>累计奖励：{formatChips(summary.total_rewards)} 积分</p>
          </div>
        )}
      </section>
    </div>
  );
}

function AdminInvitePanel({ data }: { data: any }) {
  if (!data) return <p className="invite-panel__empty">邀请信息加载中...</p>;
  return <div className="invite-panel admin-invite-panel">
    <div className="invite-panel__stats">
      <div><span>邀请人</span><strong>{data.inviter_name || "无"}</strong></div>
      <div><span>邀请码</span><strong>{data.invite_code || "-"}</strong></div>
      <div><span>返利比例</span><strong>{(data.rate_bps / 100).toFixed(2)}%</strong></div>
      <div><span>邀请人数</span><strong>{data.count}</strong></div>
      <div><span>已入账返利</span><strong>{formatChips(data.total_rebate)} 积分</strong></div>
      <div><span>未入账返利</span><strong>{formatChips(data.pending_rebate)} 积分</strong></div>
    </div>
    <div className="invite-panel__section"><h3>已邀请用户</h3>
      {data.invites.length === 0 ? <p>暂无邀请记录</p> : <div className="invite-panel__list">{data.invites.map((invite: any, index: number) => <div className="invite-panel__item" key={`${invite.username}-${index}`}><div><strong>{invite.nickname || invite.username}</strong><span>{formatDateTime(invite.created_at)}</span></div><span>{invite.pending_rebate > 0 ? `未入账 ${formatChips(invite.pending_rebate)}` : `已入账 ${formatChips(invite.rebate)}`} 积分</span></div>)}</div>}
    </div>
  </div>;
}

function InvitePanel({ summary, data, loading, error, onRetry, onClaim }: {
  summary: { invite_code: string; invite_link: string } | null;
  data: { count: number; total_rebate: number; pending_rebate: number; rate_bps: number; invites: { username: string; nickname: string; created_at: string; rebate: number; pending_rebate: number }[] } | null;
  loading: boolean;
  error: string;
  onRetry: () => void;
  onClaim: () => Promise<void>;
}) {
  const [copyStatus, setCopyStatus] = useState("");
  const [claiming, setClaiming] = useState(false);
  async function copyValue(value: string, label: string) {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(value);
      } else {
        const input = document.createElement("textarea");
        input.value = value;
        input.style.position = "fixed";
        input.style.opacity = "0";
        document.body.appendChild(input);
        input.select();
        const copied = document.execCommand("copy");
        input.remove();
        if (!copied) throw new Error("复制失败");
      }
      setCopyStatus(`${label}已复制`);
    } catch {
      setCopyStatus("复制失败，请长按文字手动复制");
    }
  }
  if (loading && !summary) return <p className="invite-panel__empty">邀请信息加载中...</p>;
  const link = summary?.invite_link ? new URL(summary.invite_link, "https://game.wpk3233.com").href : "";
  return <div className="invite-panel">
    {error && <div className="invite-panel__error" role="alert"><span>{error}</span><button type="button" onClick={onRetry}>重试</button></div>}
    {!summary && <p className="invite-panel__empty">邀请码暂不可用</p>}
    {summary && <>
    <div className="invite-panel__stats">
      <div><span>返利比例</span><strong>{data?.rate_bps != null ? `${(data.rate_bps / 100).toFixed(2)}%` : "--"}</strong></div>
      <div><span>邀请人数</span><strong>{data?.count ?? "--"}</strong></div>
      <div><span>已入账返利</span><strong>{data?.total_rebate != null ? `${formatChips(data.total_rebate)} 积分` : "--"}</strong></div>
      <div><span>待入账返利</span><strong>{formatChips(data?.pending_rebate ?? 0)} 积分</strong></div>
    </div>
    <div className="invite-panel__section">
      <h3>邀请好友</h3>
      <div className="benefit-copy-row"><span>邀请码：<strong>{summary.invite_code}</strong></span><button type="button" aria-label="复制邀请码" title="复制邀请码" onClick={() => void copyValue(summary.invite_code, "邀请码")}><Clipboard size={16} /></button></div>
      <div className="benefit-copy-row"><span>分享链接：<strong>{link}</strong></span><button type="button" aria-label="复制分享链接" title="复制分享链接" onClick={() => void copyValue(link, "分享链接")}><Clipboard size={16} /></button></div>
      <span className="benefit-copy-status" role="status">{copyStatus}</span>
      <p>好友完成符合条件的首次充值后，返利会先进入待入账，点击下方按钮后再进入积分余额。</p>
      <button type="button" className="match-button" disabled={claiming || !data?.pending_rebate} onClick={async () => { setClaiming(true); try { await onClaim(); } finally { setClaiming(false); } }}>
        {claiming ? "入账中" : data?.pending_rebate ? `入账 ${formatChips(data.pending_rebate)} 积分` : "暂无待入账返利"}
      </button>
    </div>
    </>}
    <div className="invite-panel__section">
      <h3>已邀请用户</h3>
      {!data ? <p>{loading ? "邀请记录加载中..." : "邀请记录暂不可用"}</p> : data.invites.length === 0 ? <p>暂无邀请记录</p> : <div className="invite-panel__list">
        {data.invites.map((invite, index) => <div className="invite-panel__item" key={`${invite.username}-${index}`}>
          <div><strong>{invite.nickname || invite.username}</strong><span>{formatDateTime(invite.created_at)}</span></div>
          <span>{invite.pending_rebate > 0 ? `待入账 ${formatChips(invite.pending_rebate)}` : `已入账 ${formatChips(invite.rebate)}`} 积分</span>
        </div>)}
      </div>}
      {data && data.count > data.invites.length && <p>显示最近 {data.invites.length} 位受邀用户</p>}
    </div>
  </div>;
}

// 独立的 NLHE 规则弹窗，大厅和牌桌都可以直接打开。
function RulesModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  if (!open) return null;
  return (
    <div className="rules-modal" onClick={onClose}>
      <section className="rules-modal__dialog" onClick={(event) => event.stopPropagation()}>
        <div className="history-title">
          <strong>德州游戏规则</strong>
          <button className="icon-button" aria-label="关闭规则" onClick={onClose}>
            <X size={18} />
          </button>
        </div>
        <div className="rules-modal__content">
          <p>本游戏采用标准无限注德州扑克（NLHE）规则。</p>
          <h3>牌型从大到小</h3>
          <ol>
            <li><strong>皇家同花顺</strong>：同一花色的 A、K、Q、J、10。</li>
            <li><strong>同花顺</strong>：五张同花色且连续的牌，比较最大牌；A2345 为最小同花顺。</li>
            <li><strong>四条</strong>：四张同点数的牌，先比四条点数，再比踢脚。</li>
            <li><strong>葫芦</strong>：三条加一对，先比三条点数，再比对子点数。</li>
            <li><strong>同花</strong>：五张同花色但不连续，从最大牌开始逐张比较。</li>
            <li><strong>顺子</strong>：五张连续牌；A2345 是最小顺子，10JQKA 是最大顺子，不能 QKA23。</li>
            <li><strong>三条</strong>：三张同点数的牌，再依次比较两个踢脚。</li>
            <li><strong>两对</strong>：先比大对子，再比小对子，最后比踢脚。</li>
            <li><strong>一对</strong>：先比对子，再依次比较三张踢脚。</li>
            <li><strong>高牌</strong>：从最大单牌开始依次比较。</li>
          </ol>
          <h3>核心规则</h3>
          <p>正常德州不比较花色大小，只比较牌型和点数。</p>
          <p>牌型和点数完全相同即为和局，底池由所有并列赢家平分。</p>
          <p>玩家只能输掉自己投入的筹码；短码玩家只能竞争其投入档位对应的主池或边池。</p>
          <p>主池和每个边池独立比较牌力、独立结算；不同池可以由不同玩家获胜。</p>
        </div>
      </section>
    </div>
  );
}

function TestAuthModal({
  open,
  mode,
  username,
  password,
  nickname,
  inviteCode,
  emailCode,
  emailCodeSending,
  emailCodeCooldown,
  error,
  loading,
  onClose,
  onChangeMode,
  onChangeUsername,
  onChangePassword,
  onChangeNickname,
  onChangeInviteCode,
  onChangeEmailCode,
  onSendEmailCode,
  onSendResetCode,
  onResetPassword,
  onSubmit
}: {
  open: boolean;
  mode: "login" | "register";
  username: string;
  password: string;
  nickname: string;
  inviteCode: string;
  emailCode: string;
  emailCodeSending: boolean;
  emailCodeCooldown: number;
  error: string;
  loading: boolean;
  onClose: () => void;
  onChangeMode: (value: "login" | "register") => void;
  onChangeUsername: (value: string) => void;
  onChangePassword: (value: string) => void;
  onChangeNickname: (value: string) => void;
  onChangeInviteCode: (value: string) => void;
  onChangeEmailCode: (value: string) => void;
  onSendEmailCode: () => void;
  onSendResetCode: (email: string) => Promise<void>;
  onResetPassword: (email: string, code: string, newPassword: string) => Promise<void>;
  onSubmit: () => void;
}) {
  const [recovering, setRecovering] = useState(false);
  const [resetCode, setResetCode] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [resetError, setResetError] = useState("");
  const [resetNotice, setResetNotice] = useState("");
  const [loginNotice, setLoginNotice] = useState("");
  const [resetBusy, setResetBusy] = useState(false);
  const [resetSentAt, setResetSentAt] = useState(0);
  const [resetCooldown, setResetCooldown] = useState(0);
  useEffect(() => {
    if (!resetSentAt) return;
    const update = () => setResetCooldown(Math.max(0, Math.ceil((60_000 - Date.now() + resetSentAt) / 1000)));
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [resetSentAt]);
  async function sendResetCode() {
    setResetError("");
    const email = username.trim().toLowerCase();
    if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) { setResetError("请输入正确的邮箱地址"); return; }
    setResetBusy(true);
    try {
      await onSendResetCode(email);
      setResetSentAt(Date.now());
      setResetNotice("如果该邮箱已注册，验证码会发送到该邮箱，请检查收件箱");
    } catch (cause) { setResetError(cause instanceof Error ? cause.message : "验证码发送失败"); }
    finally { setResetBusy(false); }
  }
  async function submitReset() {
    setResetError("");
    if (!/^\d{6}$/.test(resetCode)) { setResetError("请输入 6 位验证码"); return; }
    if (newPassword.length < 8) { setResetError("新密码至少需要 8 个字符"); return; }
    setResetBusy(true);
    try {
      await onResetPassword(username.trim().toLowerCase(), resetCode, newPassword);
      setRecovering(false);
      setResetNotice("");
      setResetCode("");
      setNewPassword("");
      setResetSentAt(0);
      setResetError("");
      onChangePassword("");
      setLoginNotice("密码已重置，请使用新密码登录");
    } catch (cause) { setResetError(cause instanceof Error ? cause.message : "密码重置失败"); }
    finally { setResetBusy(false); }
  }
  if (!open) return null;
  return (
    <div className="test-auth-modal" onClick={onClose}>
      <section className="test-auth-dialog" onClick={(event) => event.stopPropagation()}>
        <div className="test-auth-dialog__header">
          <div>
            <h2>{recovering ? "找回密码" : mode === "login" ? "账号登录" : "创建账号"}</h2>
          </div>
          <button type="button" className="asset-modal__close" onClick={onClose} aria-label="关闭登录弹窗">
            <X size={18} />
          </button>
        </div>
        {!recovering && <div className="test-auth-tabs">
          <button
            type="button"
            className={mode === "login" ? "selected" : ""}
            onClick={() => onChangeMode("login")}
          >
            登录
          </button>
          <button
            type="button"
            className={mode === "register" ? "selected" : ""}
            onClick={() => onChangeMode("register")}
          >
            注册
          </button>
        </div>}
        <div className="test-auth-form">
          <input
            autoFocus
            type="email"
            autoComplete="email"
            placeholder="邮箱地址"
            value={username}
            onChange={(event) => onChangeUsername(event.target.value)}
          />
          {!recovering && <input
            type="password"
            placeholder="密码"
            value={password}
            onChange={(event) => onChangePassword(event.target.value)}
          />}
          {recovering && <>
            <div className="test-auth-code-row">
              <input inputMode="numeric" autoComplete="one-time-code" maxLength={6} placeholder="邮箱验证码" value={resetCode} onChange={(event) => { setResetCode(event.target.value.replace(/\D/g, "")); setResetError(""); }} />
              <button type="button" onClick={() => void sendResetCode()} disabled={resetBusy || resetCooldown > 0}>{resetBusy ? "发送中" : resetCooldown > 0 ? `${resetCooldown} 秒后重发` : "发送验证码"}</button>
            </div>
            <input type="password" autoComplete="new-password" placeholder="新密码（至少 8 位）" value={newPassword} onChange={(event) => { setNewPassword(event.target.value); setResetError(""); }} />
            {resetNotice && <p className="test-auth-notice">{resetNotice}</p>}
            {resetError && <p className="test-auth-error">{resetError}</p>}
            <button type="button" className="match-button" onClick={() => void submitReset()} disabled={resetBusy}>重置密码</button>
            <button type="button" className="test-auth-back" onClick={() => { setRecovering(false); setResetError(""); }}>返回登录</button>
          </>}
          {!recovering && mode === "register" && (
            <input
              placeholder="昵称（必填）"
              value={nickname}
              onChange={(event) => onChangeNickname(event.target.value)}
            />
          )}
          {!recovering && mode === "register" && <input
            placeholder="邀请码（选填）"
            aria-label="邀请码（选填）"
            autoComplete="off"
            value={inviteCode}
            onChange={(event) => onChangeInviteCode(event.target.value)}
          />}
          {!recovering && mode === "register" && <div className="test-auth-code-row">
            <input inputMode="numeric" autoComplete="one-time-code" maxLength={6} placeholder="邮箱验证码" value={emailCode} onChange={(event) => onChangeEmailCode(event.target.value.replace(/\D/g, ""))} />
            <button type="button" onClick={onSendEmailCode} disabled={emailCodeSending || emailCodeCooldown > 0}>{emailCodeSending ? "发送中" : emailCodeCooldown > 0 ? `${emailCodeCooldown} 秒后重发` : "发送验证码"}</button>
          </div>}
          {!recovering && error && <p className="test-auth-error">{error}</p>}
          {!recovering && loginNotice && <p className="test-auth-notice" role="status">{loginNotice}</p>}
          {!recovering && <button type="button" className="match-button" onClick={onSubmit} disabled={loading}>
            {mode === "login" ? "登录" : "注册"}
          </button>}
          {!recovering && mode === "login" && <button type="button" className="test-auth-back" onClick={() => { setRecovering(true); setResetError(""); setResetNotice(""); }}>忘记密码？</button>}
        </div>
      </section>
    </div>
  );
}

function translateExchangeStatus(status: ExchangeOrder["status"]) {
  return {
    pending: "待审核",
    processing: "处理中",
    completed: "已完成",
    failed: "失败",
    cancelled: "已取消"
  }[status];
}

function WalletSummaryItem({
  label,
  value,
  tone
}: {
  label: string;
  value: number;
  tone: "positive" | "negative";
}) {
  return (
    <article className="wallet-summary-item">
      <span>{label}</span>
      <strong className={tone}>{formatSignedChips(value)}</strong>
    </article>
  );
}

function AdminReasonModal({
  state,
  onChange,
  onClose,
  onConfirm
}: {
  state: AdminReasonModalState;
  onChange: (value: string) => void;
  onClose: () => void;
  onConfirm: () => void;
}) {
  if (!state) return null;
  const isFailure = state.status === "failed";
  return (
    <div className="admin-reason-modal" role="presentation" onMouseDown={onClose}>
      <section
        className="admin-reason-modal__dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="admin-reason-modal-title"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <header className="admin-reason-modal__header">
          <div>
            <span>充值审核</span>
            <h2 id="admin-reason-modal-title">{isFailure ? "填写审核失败原因" : "填写取消原因"}</h2>
          </div>
          <button type="button" className="admin-reason-modal__close" aria-label="关闭" onClick={onClose}>
            <X size={18} />
          </button>
        </header>
        <label className="admin-reason-modal__field">
          <textarea
            autoFocus
            rows={4}
            value={state.value}
            onChange={(event) => onChange(event.target.value)}
            placeholder={isFailure ? "请输入审核失败原因" : "请输入取消原因"}
          />
        </label>
        <div className="admin-reason-modal__actions">
          <button type="button" className="ghost" onClick={onClose}>取消</button>
          <button type="button" onClick={onConfirm} disabled={!state.value.trim()}>
            确定
          </button>
        </div>
      </section>
    </div>
  );
}

function SupportChatModal({
  open,
  apiBaseUrl,
  token,
  onClose
}: {
  open: boolean;
  apiBaseUrl: string;
  token: string;
  onClose: () => void;
}) {
  const [conversation, setConversation] = useState<SupportConversation | null>(null);
  const [messages, setMessages] = useState<SupportMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [loading, setLoading] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [statusConnected, setStatusConnected] = useState(false); // 断线时不把旧状态显示为实时状态。
  const socketRef = useRef<WebSocket | null>(null);
  const messagesEndRef = useRef<HTMLDivElement | null>(null);

  function connectSupportSocket(conversationId: string) {
    socketRef.current?.close();
    setStatusConnected(false);
    const socket = new WebSocket(
      `${getSupportWsBaseUrl()}/support/${encodeURIComponent(conversationId)}?token=${encodeURIComponent(token)}`
    );
    socketRef.current = socket;
    // 每次连接成功只补读一次历史，覆盖首次发送和建立连接之间可能错过的推送。
    socket.onopen = async () => {
      try {
        const response = await fetch(
          `${apiBaseUrl}/support/conversations/${encodeURIComponent(conversationId)}`,
          { headers: { Authorization: `Bearer ${token}` }, cache: "no-store" }
        );
        if (!response.ok) throw new Error("客服状态同步失败，请重新打开客服窗口。");
        const detail = await response.json() as { conversation: SupportConversation; messages: SupportMessage[] };
        if (socketRef.current !== socket || socket.readyState !== WebSocket.OPEN) return;
        setConversation((current) => current?.conversation_id === conversationId &&
          Date.parse(current.updated_at) <= Date.parse(detail.conversation.updated_at)
          ? detail.conversation : current);        // 较晚返回的连接快照不覆盖更新的实时状态。
        setMessages((current) => {
          const saved = new Map(detail.messages.map((message) => [message.message_id, message]));
          for (const message of current) saved.set(message.message_id, message);
          return [...saved.values()].sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
        });
        setStatusConnected(true);
      } catch {
        if (socketRef.current === socket) setError("客服状态同步失败，请重新打开客服窗口。");
      }
    };
    socket.onclose = () => {
      if (socketRef.current === socket) setStatusConnected(false);
    };
    socket.onerror = () => {
      if (socketRef.current === socket) setStatusConnected(false);
    };
    socket.onmessage = (event) => {
      if (socketRef.current !== socket) return;     // 忽略已经替换的连接，防止跨账号或会话串消息。
      try {
        const payload = JSON.parse(event.data) as {
          type?: string;
          message?: SupportMessage | string;
          conversation?: SupportConversation;
        };
        // 后端事务提交后推送状态，用户不再定时请求会话接口。
        if (payload.type === "conversation_updated" && payload.conversation?.conversation_id === conversationId) {
          const updated = payload.conversation;
          setConversation((current) => current?.conversation_id === conversationId &&
            Date.parse(current.updated_at) <= Date.parse(updated.updated_at)
            ? updated : current);
          setStatusConnected(true);
        }
        if (payload.type === "message_created" && payload.message) {
          const message = payload.message as SupportMessage;
          setMessages((current) => current.some((item) => item.message_id === message.message_id)
            ? current
            : [...current, message]);
        }
        if (payload.type === "error" && typeof payload.message === "string") setError(payload.message);
      } catch {
        setError("客服消息格式异常");
      }
    };
  }

  useEffect(() => {
    if (!open || !token) return;
    let cancelled = false;
    setLoading(true);
    setError("");
    setMessages([]);
    setConversation(null);

    const request = async (path: string, options: RequestInit = {}) => {
      const response = await fetch(`${apiBaseUrl}${path}`, {
        ...options,
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${token}`,
          ...options.headers
        }
      });
      if (!response.ok) {
        const body = await response.json().catch(() => ({ detail: "客服请求失败" }));
        throw new Error(body.detail ?? "客服请求失败");
      }
      return response.json() as Promise<{
        conversations?: SupportConversation[];
        conversation?: SupportConversation;
        messages?: SupportMessage[];
      }>;
    };

    void (async () => {
      try {
        const list = await request("/support/conversations");
        const nextConversation = list.conversations?.[0] ?? null;
        if (!nextConversation || cancelled) return;
        const detail = await request(`/support/conversations/${encodeURIComponent(nextConversation.conversation_id)}`);
        if (cancelled) return;
        setConversation(detail.conversation ?? nextConversation);
        setMessages(detail.messages ?? []);
        connectSupportSocket(nextConversation.conversation_id);
      } catch (requestError) {
        if (!cancelled) setError(requestError instanceof Error ? requestError.message : "客服加载失败");
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();

    return () => {
      cancelled = true;
      socketRef.current?.close();
      socketRef.current = null;
    };
  }, [apiBaseUrl, open, token]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages]);

  async function sendMessage() {
    const content = draft.trim();
    if (!content || sending) return;
    const clientMessageId = typeof crypto.randomUUID === "function" ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`;
    setSending(true);
    setError("");
    try {
      let activeConversation = conversation;
      if (!activeConversation) {
        const createResponse = await fetch(`${apiBaseUrl}/support/conversations`, {
          method: "POST",
          headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` }
        });
        if (!createResponse.ok) {
          const body = await createResponse.json().catch(() => ({ detail: "客服会话创建失败" }));
          throw new Error(body.detail ?? "客服会话创建失败");
        }
        const created = await createResponse.json() as { conversation: SupportConversation };
        activeConversation = created.conversation;
        setConversation(activeConversation);
      }

      if (conversation && socketRef.current?.readyState === WebSocket.OPEN) {
        socketRef.current.send(JSON.stringify({ type: "send_message", content, client_message_id: clientMessageId }));
      } else {
        const response = await fetch(`${apiBaseUrl}/support/conversations/${encodeURIComponent(activeConversation.conversation_id)}/messages`, {
          method: "POST",
          headers: { "Content-Type": "application/json", Authorization: `Bearer ${token}` },
          body: JSON.stringify({ content, client_message_id: clientMessageId })
        });
        if (!response.ok) {
          const body = await response.json().catch(() => ({ detail: "消息发送失败" }));
          throw new Error(body.detail ?? "消息发送失败");
        }

        // HTTP首次发送时，接收用户消息及可能已经生成的AI回复。
        const data = await response.json() as {
          message: SupportMessage;               // 已保存的用户消息。
          ai_reply?: SupportMessage | null;      // 已保存的AI回复，人工处理时可以为空。
          ai_error?: string | null;              // 用户消息已保存，但后续AI处理发生错误。
        };

        // 按消息编号合并，避免HTTP返回和WebSocket推送重复显示。
        setMessages((current) => {
          const next = [...current];

          for (const item of [data.message, data.ai_reply]) {
            if (item && !next.some((existing) => existing.message_id === item.message_id)) {
              next.push(item);
            }
          }

          return next;
        });

        // 发生后续处理错误时提示用户，不将已保存的消息说成发送失败。
        if (data.ai_error) {
          setError(data.ai_error);
        }

        connectSupportSocket(activeConversation.conversation_id);

      }
      setDraft("");
    } catch (sendError) {
      setError(sendError instanceof Error ? sendError.message : "消息发送失败");
    } finally {
      setSending(false);
    }
  }

  if (!open) return null;
  return (
    <div className="support-modal" onClick={onClose}>
      <section className="support-dialog" role="dialog" aria-modal="true" aria-label="联系客服" onClick={(event) => event.stopPropagation()}>
        <header className="support-dialog__header">
          <div>
            <span>风月客服</span>
            <h2>有什么可以帮你？</h2>
          </div>
          <button type="button" className="icon-button" aria-label="关闭客服" onClick={onClose}><X size={18} /></button>
        </header>
        <div className="support-dialog__notice" role="status">
          {!token
            ? "请先登录玩家账号，再使用客服功能。"
            : loading ? "正在加载客服会话…"
              : !conversation ? "请描述你遇到的问题。请不要发送密码、验证码或密钥。"
                : !statusConnected ? "正在连接实时客服；若长时间未连接，请重新打开窗口。"
                  : conversation.status === "open" ? "AI客服接待中。请不要发送密码、验证码或密钥。"
                    : conversation.status === "pending" ? "待人工 / 人工处理中，AI自动回复已暂停。"
                      : conversation.status === "resolved" ? "本次问题已标记为解决，发送新问题可重新接待。"
                        : "本会话已关闭。"}
        </div>
        {token ? (
          <>
            <div className="support-messages" aria-live="polite">
              {loading && <p className="empty-lobby">正在连接客服...</p>}
              {!loading && messages.length === 0 && <p className="empty-lobby">你好，请输入你的问题。</p>}
              {messages.map((message) => (
                <div key={message.message_id} className={`support-message ${message.sender_type === "system" ? "support-message--system" : message.sender_type === "user" ? "support-message--user" : "support-message--admin"}`}>
                  {/* 按后端返回的消息类型显示身份。 */}
                  <span>
                    {message.sender_type === "user"
                      ? "我"
                      : message.sender_type === "ai"
                        ? "AI客服"
                        : message.sender_type === "system" ? "系统通知" : "人工客服"}
                    {" · "}
                    {formatDateTime(message.created_at)}
                  </span>

                  <p>{message.content}</p>
                </div>
              ))}
              <div ref={messagesEndRef} />
            </div>
            {error && <p className="support-error">{error}</p>}
            <form className="support-composer" onSubmit={(event) => { event.preventDefault(); void sendMessage(); }}>
              <textarea
                rows={2}
                value={draft}
                maxLength={2000}
                onChange={(event) => setDraft(event.target.value)}
                placeholder="输入消息，最多 2000 个字符"
              />
              <button type="submit" disabled={sending || !draft.trim()}>
                <Send size={16} /> {sending ? "发送中" : "发送"}
              </button>
            </form>
          </>
        ) : (
          <p className="empty-lobby">登录后即可联系管理员。</p>
        )}
      </section>
    </div>
  );
}

function AdminSupportPanel({
  apiBaseUrl,
  adminToken,
  conversations,
  loading,
  onRefresh
}: {
  apiBaseUrl: string;
  adminToken: string;
  conversations: SupportConversation[];
  loading: boolean;
  onRefresh: () => void;
}) {
  const [selectedId, setSelectedId] = useState("");
  const [messages, setMessages] = useState<SupportMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [detailLoading, setDetailLoading] = useState(false);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState("");
  const [statusUpdating, setStatusUpdating] = useState(false); // 切换期间禁用重复操作和人工发送。
  const [pushedConversation, setPushedConversation] = useState<SupportConversation | null>(null); // 实时推送与状态接口共享最新状态。
  const [statusNotice, setStatusNotice] = useState<{
    conversationId: string;                       // 提示只显示在本次操作的会话中。
    text: string;                                 // 展示成功结果或可处理的失败原因。
    isError: boolean;                             // 错误使用警示语义，成功使用状态提示。
  } | null>(null);
  const statusUpdatingRef = useRef(false);         // 同步拦截快速连续点击，不等待React重新渲染。
  const socketRef = useRef<WebSocket | null>(null);
  const messagesEndRef = useRef<HTMLDivElement | null>(null);
  const onRefreshRef = useRef(onRefresh);
  const swipeStartXRef = useRef<number | null>(null);
  const [swipedConversationId, setSwipedConversationId] = useState<string | null>(null);

  const listedConversation = conversations.find((item) => item.conversation_id === selectedId) ?? null;
  const selectedConversation = pushedConversation?.conversation_id === selectedId && listedConversation &&
    Date.parse(pushedConversation.updated_at) >= Date.parse(listedConversation.updated_at)
    ? { ...listedConversation, ...pushedConversation } : listedConversation; // 状态接口结果不必等待列表轮询。
  const selectedIdRef = useRef(selectedId);          // 异步返回时确认管理员仍在查看目标会话。
  selectedIdRef.current = selectedId;

  useEffect(() => {
    onRefreshRef.current = onRefresh;
  }, [onRefresh]);

  useEffect(() => {
    if (!selectedId && conversations[0]) setSelectedId(conversations[0].conversation_id);
    if (selectedId && !conversations.some((item) => item.conversation_id === selectedId)) {
      setSelectedId(conversations[0]?.conversation_id ?? "");
    }
  }, [conversations, selectedId]);

  useEffect(() => {
    if (!selectedId) return;
    let cancelled = false;
    socketRef.current?.close();
    setDetailLoading(true);
    setError("");
    const request = async (path: string, options: RequestInit = {}) => {
      const response = await fetch(`${apiBaseUrl}${path}`, {
        ...options,
        headers: { "Content-Type": "application/json", "x-admin-token": adminToken, ...options.headers }
      });
      if (!response.ok) {
        const body = await response.json().catch(() => ({ detail: "客服请求失败" }));
        throw new Error(body.detail ?? "客服请求失败");
      }
      return response.json() as Promise<{ conversation?: SupportConversation; messages?: SupportMessage[]; ticket?: string }>;
    };

    void (async () => {
      try {
        const detail = await request(`/admin/support/conversations/${encodeURIComponent(selectedId)}`);
        if (cancelled) return;
        setMessages(detail.messages ?? []);
        const ticketData = await request("/admin/support/ws-ticket", { method: "POST" });
        if (cancelled || !ticketData.ticket) return;
        const socket = new WebSocket(
          `${getSupportWsBaseUrl()}/admin/support/${encodeURIComponent(selectedId)}?ticket=${encodeURIComponent(ticketData.ticket)}`
        );
        socketRef.current = socket;
        socket.onmessage = (event) => {
          if (cancelled || socketRef.current !== socket) return;
          try {
            const payload = JSON.parse(event.data) as {
              type?: string;
              message?: SupportMessage | string;
              conversation?: SupportConversation;
            };
            if (payload.type === "conversation_updated" && payload.conversation?.conversation_id === selectedId) {
              const updated = payload.conversation;
              setPushedConversation((current) => current?.conversation_id === selectedId &&
                Date.parse(current.updated_at) > Date.parse(updated.updated_at) ? current : updated);
            }
            if (payload.type === "message_created" && payload.message) {
              const message = payload.message as SupportMessage;
              setMessages((current) => current.some((item) => item.message_id === message.message_id)
                ? current
                : [...current, message]);
              onRefreshRef.current();
            }
            if (payload.type === "error" && typeof payload.message === "string") setError(payload.message);
          } catch {
            setError("客服消息格式异常");
          }
        };
      } catch (requestError) {
        if (!cancelled) setError(requestError instanceof Error ? requestError.message : "客服详情加载失败");
      } finally {
        if (!cancelled) setDetailLoading(false);
      }
    })();
    return () => {
      cancelled = true;
      socketRef.current?.close();
      socketRef.current = null;
    };
  }, [adminToken, apiBaseUrl, selectedId]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages]);

  async function sendMessage() {
    const content = draft.trim();
    if (!content || !selectedId || sending || statusUpdatingRef.current) return;
    setSending(true);
    setError("");
    try {
      const response = await fetch(`${apiBaseUrl}/admin/support/conversations/${encodeURIComponent(selectedId)}/messages`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "x-admin-token": adminToken },
        body: JSON.stringify({ content, client_message_id: typeof crypto.randomUUID === "function" ? crypto.randomUUID() : `${Date.now()}` })
      });
      if (!response.ok) {
        const body = await response.json().catch(() => ({ detail: "消息发送失败" }));
        throw new Error(body.detail ?? "消息发送失败");
      }
      const data = await response.json() as { message: SupportMessage };
      setMessages((current) => current.some((item) => item.message_id === data.message.message_id) ? current : [...current, data.message]);
      setDraft("");
      onRefreshRef.current();
    } catch (sendError) {
      setError(sendError instanceof Error ? sendError.message : "消息发送失败");
    } finally {
      setSending(false);
    }
  }

  // 由管理员将待人工会话恢复为AI接待，只影响随后发送的新问题。
  async function resumeAi() {
    if (!selectedConversation || selectedConversation.status !== "pending") return;
    if (statusUpdatingRef.current || sending || detailLoading) return;

    const conversationId = selectedConversation.conversation_id; // 固定请求目标，切换会话不会改错对象。
    const controller = new AbortController();      // 网络异常时停止等待，允许管理员刷新核对。
    const timer = window.setTimeout(() => controller.abort(), 10000);
    statusUpdatingRef.current = true;
    setStatusUpdating(true);
    setStatusNotice(null);

    try {
      const response = await fetch(
        `${apiBaseUrl}/admin/support/conversations/${encodeURIComponent(conversationId)}/status`,
        {
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            "x-admin-token": adminToken,           // 沿用后端管理员认证，不向Python转发令牌。
          },
          body: JSON.stringify({ status: "open" }), // open允许AI接待新消息，不补答人工期间的历史。
          signal: controller.signal,
        }
      );

      if (!response.ok) {
        const body = await response.json().catch(() => null);
        throw new Error(
          typeof body?.detail === "string" ? body.detail : "恢复AI接待失败，请刷新会话确认。"
        );
      }

      const data = await response.json() as { conversation?: SupportConversation; message?: SupportMessage | null };
      if (data.conversation?.conversation_id !== conversationId || data.conversation.status !== "open") {
        throw new Error("返回状态与预期不一致，请刷新会话确认。");
      }

      // WebSocket尚未建立时也能显示本次通知；按消息编号去重，避免推送和HTTP重复显示。
      if (selectedIdRef.current === conversationId) {
        const updated = data.conversation;
        setPushedConversation((current) => current?.conversation_id === conversationId &&
          Date.parse(current.updated_at) > Date.parse(updated.updated_at) ? current : updated);
        const notice = data.message;
        if (notice) {
          setMessages((current) => current.some((item) => item.message_id === notice.message_id)
            ? current : [...current, notice]);
        }
      }

      setStatusNotice({
        conversationId,
        text: "已恢复AI接待，服务结束通知已保存并推送给在线用户。",
        isError: false,
      });
    } catch (requestError) {
      setStatusNotice({
        conversationId,
        text: controller.signal.aborted
          ? "切换请求超时，状态可能已更新，请刷新会话确认。"
          : requestError instanceof Error ? requestError.message : "恢复AI接待失败，请刷新会话确认。",
        isError: true,
      });
    } finally {
      window.clearTimeout(timer);
      statusUpdatingRef.current = false;
      setStatusUpdating(false);
      onRefreshRef.current();                      // 成功或失败后都重新读取服务端状态，不凭本地提示修改状态。
    }
  }

  async function deleteConversation(conversationId: string) {
    if (statusUpdatingRef.current) return;          // 切换完成前不删除目标会话。
    if (!window.confirm("确定删除这个客服会话及其聊天记录吗？删除后不可恢复。")) return;
    try {
      const response = await fetch(`${apiBaseUrl}/admin/support/conversations/${encodeURIComponent(conversationId)}`, {
        method: "DELETE",
        headers: { "x-admin-token": adminToken }
      });
      if (!response.ok) {
        const body = await response.json().catch(() => ({ detail: "删除客服会话失败" }));
        throw new Error(body.detail ?? "删除客服会话失败");
      }
      if (selectedId === conversationId) {
        socketRef.current?.close();
        setMessages([]);
        setSelectedId("");
      }
      setSwipedConversationId(null);
      onRefreshRef.current();
    } catch (deleteError) {
      setError(deleteError instanceof Error ? deleteError.message : "删除客服会话失败");
    }
  }

  return (
    <section className="support-admin-layout">
      <aside className="support-admin-list">
        <div className="history-title">
          <strong>客服会话</strong>
          <button type="button" onClick={onRefresh} disabled={loading}><RotateCcw size={15} />{loading ? "刷新中" : "刷新"}</button>
        </div>
        <p className="table-history-count">共 {conversations.length} 个会话</p>
        <div className="support-admin-list__items">
          {conversations.length === 0 && <p className="empty-lobby">暂时没有客服会话。</p>}
          {conversations.map((item) => {
            const swiped = swipedConversationId === item.conversation_id;
            return (
              <div
                key={item.conversation_id}
                className={`support-admin-item ${item.conversation_id === selectedId ? "active" : ""} ${swiped ? "swiped" : ""}`}
                onPointerDown={(event) => { swipeStartXRef.current = event.clientX; }}
                onPointerUp={(event) => {
                  const startX = swipeStartXRef.current;
                  swipeStartXRef.current = null;
                  if (startX !== null && startX - event.clientX > 40) {
                    setSwipedConversationId(item.conversation_id);
                  } else if (startX !== null && event.clientX - startX > 20) {
                    setSwipedConversationId(null);
                  } else if (!swiped) {
                    setSelectedId(item.conversation_id);
                  }
                }}
              >
                <div className="support-admin-item__content">
                  <strong>{item.nickname || item.username || item.user_id}</strong>
                  {item.unread_admin_count > 0 && <em>{item.unread_admin_count}</em>}
                  <small>{item.last_message_at ? formatDateTime(item.last_message_at) : "暂无消息"}</small>
                </div>
                <button
                  type="button"
                  className="support-admin-item__delete"
                  onClick={(event) => { event.stopPropagation(); void deleteConversation(item.conversation_id); }}
                  aria-label={`删除 ${item.nickname || item.username || item.user_id} 会话`}
                >
                  删除
                </button>
              </div>
            );
          })}
        </div>
      </aside>
      <section className="support-admin-chat">
        {selectedConversation ? (
          <>
            <header className="support-admin-chat__header">
              <div>
                <span>玩家会话</span>
                <strong>{selectedConversation.nickname || selectedConversation.username || selectedConversation.user_id}</strong>
              </div>
              <div className="support-admin-chat__actions">
                {/* 接待状态取自后端；pending可能是等待人工，也可能已开始人工处理。 */}
                <span>
                  {selectedConversation.status === "open"
                    ? "AI接待"
                    : selectedConversation.status === "pending"
                      ? "待人工 / 人工处理中"
                      : selectedConversation.status === "resolved" ? "已解决" : "已关闭"}
                </span>
                {selectedConversation.status === "pending" && (
                  <button
                    type="button"
                    disabled={statusUpdating || sending || detailLoading}
                    onClick={() => void resumeAi()}
                  >
                    {statusUpdating ? "切换中…" : "恢复AI接待"}
                  </button>
                )}
                <button type="button" onClick={onRefresh} disabled={statusUpdating} aria-label="刷新客服会话">
                  <RotateCcw size={15} aria-hidden="true" />
                </button>
              </div>
            </header>
            {/* 提示按会话隔离，切换到其他玩家时不显示此前操作的结果。 */}
            {statusNotice?.conversationId === selectedId && (
              <p className={statusNotice.isError ? "support-error" : "support-dialog__notice"} role={statusNotice.isError ? "alert" : "status"}>
                {statusNotice.text}
              </p>
            )}
            <div className="support-messages support-messages--admin">
              {detailLoading && <p className="empty-lobby">正在加载会话...</p>}
              {!detailLoading && messages.length === 0 && <p className="empty-lobby">暂无消息。</p>}
              {messages.map((message) => (
                <div
                  key={message.message_id}
                  className={`support-message ${
                    message.sender_type === "system"
                      ? "support-message--system"
                      : message.sender_type === "user"
                      ? "support-message--admin"
                      : "support-message--user"
                  }`}
                >
                  {/* 玩家显示在一侧，人工客服与AI客服显示在回复一侧。 */}
                  <span>
                    {message.sender_type === "user"
                      ? "玩家"
                      : message.sender_type === "ai"
                        ? "AI客服"
                        : message.sender_type === "system" ? "系统通知" : "管理员"}
                    {" · "}
                    {formatDateTime(message.created_at)}
                  </span>
                  <p>{message.content}</p>
                </div>
              ))}
              <div ref={messagesEndRef} />
            </div>
            {error && <p className="support-error">{error}</p>}
            <form className="support-composer" onSubmit={(event) => { event.preventDefault(); void sendMessage(); }}>
              <textarea rows={2} maxLength={2000} value={draft} onChange={(event) => setDraft(event.target.value)} disabled={statusUpdating} placeholder="回复玩家，最多 2000 个字符" />
              <button type="submit" disabled={sending || statusUpdating || !draft.trim()}><Send size={16} />{sending ? "发送中" : "回复"}</button>
            </form>
          </>
        ) : (
          <p className="empty-lobby">选择左侧会话开始处理。</p>
        )}
      </section>
    </section>
  );
}

function AdminPanel({
  adminToken,
  apiBaseUrl,
  adminError,
  users,
  usersLoading,
  usersTotal,
  playingUsers,
  usersNextOffset,
  selectedUser,
  ledgerEntries,
  ledgerLoading,
  ledgerTotal,
  ledgerCreditTotal,
  ledgerDebitTotal,
  inviteData,
  ledgerNextOffset,
  adjustAmount,
  adjustNote,
  onChangeAdjustAmount,
  onChangeAdjustNote,
  onRefreshUsers,
  onLoadMoreUsers,
  onSelectUser,
  onRefreshLedger,
  onLoadMoreLedger,
  onSubmitAdjust,
  exchangeOrders,
  exchangeLoading,
  exchangeTotal,
  exchangeNextOffset,
  onRefreshExchange,
  onLoadMoreExchange,
  onUpdateExchange,
  rechargeOrders,
  rechargeLoading,
  rechargeTotal,
  rechargeNextOffset,
  onRefreshRecharge,
  onLoadMoreRecharge,
  onUpdateRecharge,
  couponOrders,
  couponLoading,
  couponTotal,
  couponNextOffset,
  onRefreshCoupons,
  onLoadMoreCoupons,
  onSaveCouponRedeemPoints,
  exchangeSettings,
  settingsLoading,
  settingsSaving,
  onRefreshSettings,
  onSaveSettings,
  rakeSettings,
  rakeSettingsSaving,
  onRefreshRakeSettings,
  onSaveRakeSettings,
  rakeStats,
  onRefreshRakeStats,
  rakeStatsFilters,
  onChangeRakeStatsFilters,
  auditLogs,
  onRefreshAuditLogs,
  cleanupLoading,
  onCleanupData,
  supportConversations,
  supportLoading,
  onRefreshSupport,
  onLogout
}: {
  adminToken: string;
  apiBaseUrl: string;
  adminError: string;
  users: AuthUser[];
  usersLoading: boolean;
  usersTotal: number;
  playingUsers: number;
  usersNextOffset: number | null;
  selectedUser: AuthUser | null;
  ledgerEntries: LedgerEntry[];
  ledgerLoading: boolean;
  ledgerTotal: number;
  ledgerCreditTotal: number;
  ledgerDebitTotal: number;
  inviteData: any;
  ledgerNextOffset: number | null;
  adjustAmount: string;
  adjustNote: string;
  onChangeAdjustAmount: (value: string) => void;
  onChangeAdjustNote: (value: string) => void;
  onRefreshUsers: () => void;
  onLoadMoreUsers: () => void;
  onSelectUser: (user: AuthUser) => void;
  onRefreshLedger: () => void;
  onLoadMoreLedger: () => void;
  onSubmitAdjust: () => void;
  exchangeOrders: ExchangeOrder[];
  exchangeLoading: boolean;
  exchangeTotal: number;
  exchangeNextOffset: number | null;
  onRefreshExchange: () => void;
  onLoadMoreExchange: () => void;
  onUpdateExchange: (order: ExchangeOrder, status: ExchangeOrder["status"]) => void;
  rechargeOrders: ExchangeOrder[];
  rechargeLoading: boolean;
  rechargeTotal: number;
  rechargeNextOffset: number | null;
  onRefreshRecharge: (filters?: AdminRechargeFilters) => void;
  onLoadMoreRecharge: (filters?: AdminRechargeFilters) => void;
  onUpdateRecharge: (order: ExchangeOrder, status: ExchangeOrder["status"]) => void;
  couponOrders: ExchangeOrder[];
  couponLoading: boolean;
  couponTotal: number;
  couponNextOffset: number | null;
  onRefreshCoupons: () => void;
  onLoadMoreCoupons: () => void;
  onSaveCouponRedeemPoints: (order: ExchangeOrder, redeemPoints: number | null) => void;
  exchangeSettings: ExchangeSettings | null;
  settingsLoading: boolean;
  settingsSaving: boolean;
  onRefreshSettings: () => void;
  onSaveSettings: (settings: ExchangeSettings) => void;
  rakeSettings: RakeSettings | null;
  rakeSettingsSaving: boolean;
  onRefreshRakeSettings: (tier: RakeSettings["tier"]) => void;
  onSaveRakeSettings: (settings: RakeSettings) => void;
  rakeStats: RakeStats | null;
  onRefreshRakeStats: () => void;
  rakeStatsFilters: { date: string };
  onChangeRakeStatsFilters: (filters: { date: string }) => void;
  auditLogs: AdminAuditLog[];
  onRefreshAuditLogs: () => void;
  cleanupLoading: boolean;
  onCleanupData: (date: string) => void;
  supportConversations: SupportConversation[];
  supportLoading: boolean;
  onRefreshSupport: () => void;
  onLogout: () => void;
}) {
  const [detailOpen, setDetailOpen] = useState(false);
  const [detailTab, setDetailTab] = useState<"profile" | "adjust" | "ledger" | "invite">("profile");
  const [adminTab, setAdminTab] = useState<"dashboard" | "users" | "exchange" | "recharge" | "coupon" | "settings" | "rake" | "rake_stats" | "audit" | "cleanup" | "support" | "operations" | "email">("dashboard");
  const [emailSettings, setEmailSettings] = useState({ from_address: "", from_name: "风月德州", api_key_configured: false, code_secret_configured: false });
  const [emailSettingsMessage, setEmailSettingsMessage] = useState("");
  const [operationSettings, setOperationSettings] = useState({ checkin_reward: 10, streak_bonus: 50, invite_rate_bps: 200, min_recharge: 100, single_rebate_cap: 100, user_rebate_cap: 500 });
  const [operationRewards, setOperationRewards] = useState<Array<{ reward_id: string; user_id?: string; reward_type: string; amount: number; note?: string }>>([]);
  const [draftSettings, setDraftSettings] = useState<ExchangeSettings | null>(exchangeSettings);
  const [draftRakeSettings, setDraftRakeSettings] = useState<RakeSettings | null>(rakeSettings);
  const [rakeTier, setRakeTier] = useState<RakeSettings["tier"]>("beginner");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const [rechargeFilters, setRechargeFilters] = useState<AdminRechargeFilters>({ status: "", user: "", date: "" });
  const [cleanupDate, setCleanupDate] = useState("");
  const [paymentImagePreview, setPaymentImagePreview] = useState("");
  const [couponEditOrder, setCouponEditOrder] = useState<ExchangeOrder | null>(null);
  const [couponRedeemDraft, setCouponRedeemDraft] = useState("");
  const quickAdjustAmounts = [1000, 10000, -1000, -10000];
  const parsedAmount = Number(adjustAmount);
  const canSubmit = Number.isFinite(parsedAmount) && parsedAmount !== 0;
  useEffect(() => setDraftSettings(exchangeSettings), [exchangeSettings]);
  useEffect(() => setDraftRakeSettings(rakeSettings), [rakeSettings]);
  useEffect(() => {
    if (rakeSettings?.tier) setRakeTier(rakeSettings.tier);
  }, [rakeSettings]);
  useEffect(() => {
    if (!rakeStatsFilters.date) {
      onChangeRakeStatsFilters({ date: toLocalDateInput(new Date()) });
    }
  }, [rakeStatsFilters.date, onChangeRakeStatsFilters]);
  useEffect(() => {
    if (adminTab !== "operations") return;
    const headers = { "x-admin-token": adminToken };
    void Promise.all([
      fetch(`${apiBaseUrl}/admin/operations/settings`, { headers }).then((response) => response.json()),
      fetch(`${apiBaseUrl}/admin/operations/rewards?limit=50`, { headers }).then((response) => response.json())
    ]).then(([settings, rewards]) => {
      if (settings && typeof settings === "object") setOperationSettings((current) => ({ ...current, ...settings }));
      if (Array.isArray(rewards?.rewards)) setOperationRewards(rewards.rewards);
    });
  }, [adminTab, adminToken, apiBaseUrl]);
  useEffect(() => {
    if (adminTab !== "email") return;
    void fetch(`${apiBaseUrl}/admin/email-settings`, { headers: { "x-admin-token": adminToken } })
      .then(async (response) => { if (!response.ok) throw new Error("读取邮件配置失败"); return response.json(); })
      .then((data) => setEmailSettings(data))
      .catch((error) => setEmailSettingsMessage(error.message));
  }, [adminTab, adminToken, apiBaseUrl]);

  const adminNavigation: Array<{ id: typeof adminTab; label: string; badge?: number }> = [
    { id: "dashboard", label: "仪表盘" },
    { id: "users", label: "玩家管理" },
    { id: "recharge", label: "充值审核", badge: rechargeOrders.filter((order) => order.status === "pending").length },
    { id: "coupon", label: "优惠码管理", badge: couponTotal },
    { id: "rake", label: "抽水设置" },
    { id: "rake_stats", label: "抽水统计" },
    {
      id: "support",
      label: "客服中心",
      badge: supportConversations.reduce((total, item) => total + item.unread_admin_count, 0)
    },
    { id: "audit", label: "操作日志" },
    { id: "cleanup", label: "清理数据" },
    { id: "operations", label: "运营管理" },
    { id: "email", label: "发信设置" }
  ];

  const adminPageTitle = adminNavigation.find((item) => item.id === adminTab)?.label ?? "仪表盘";

  return (
    <main className={`admin-screen admin-desktop-shell ${sidebarCollapsed ? "admin-desktop-shell--collapsed" : ""} ${mobileMenuOpen ? "admin-mobile-menu-open" : ""}`}>
      <aside className="admin-sidebar">
        <div className="admin-sidebar__brand">
          <div>
            <span>FENGYUE TEXAS GAME</span>
            <strong>后台管理</strong>
          </div>
          <button
            className="admin-sidebar__toggle"
            type="button"
            onClick={() => {
              if (window.matchMedia("(max-width: 760px)").matches) {
                setMobileMenuOpen(false);
                setSidebarCollapsed(false);
                return;
              }
              setSidebarCollapsed((current) => !current);
            }}
            aria-label={sidebarCollapsed ? "展开左侧菜单" : "收起左侧菜单"}
            title={sidebarCollapsed ? "展开菜单" : "收起菜单"}
          >
            {sidebarCollapsed ? "»" : "«"}
          </button>
        </div>
        <nav className="admin-sidebar__nav" aria-label="后台功能">
          {adminNavigation.map((item) => (
            <button
              key={item.id}
              className={adminTab === item.id ? "selected" : ""}
              onClick={() => {
                setAdminTab(item.id);
                setMobileMenuOpen(false);
              }}
            >
              <span>{item.label}</span>
              {item.badge ? <em>{item.badge}</em> : null}
            </button>
          ))}
        </nav>
        <div className="admin-sidebar__footer">FENGYUE · ADMIN</div>
      </aside>

      <div className="admin-workspace">
      <header className="admin-header">
        <div className="admin-header__title">
          <button
            className="admin-mobile-menu-toggle"
            type="button"
            onClick={() => setMobileMenuOpen((current) => !current)}
            aria-label={mobileMenuOpen ? "隐藏菜单" : "展示菜单"}
          >
            {mobileMenuOpen ? "×" : "☰"}
          </button>
          <h1>{adminPageTitle}</h1>
        </div>
        <div className="admin-header__actions">
          <button className="icon-button" aria-label="退出" title="退出" onClick={onLogout}>
            <LogOut size={18} />
          </button>
        </div>
      </header>

      {adminTab === "dashboard" && (
        <section className="admin-stats">
          <article>
            <span>用户总数</span>
            <strong>{formatChips(usersTotal)}</strong>
          </article>
          <article>
            <span>在玩用户</span>
            <strong>{formatChips(playingUsers)}</strong>
          </article>
          <article>
            <span>后台状态</span>
            <strong className={adminError ? "negative" : ""}>{adminError ? "连接异常" : "已连接"}</strong>
          </article>
        </section>
      )}

      {adminError && <div className="admin-error">{adminError}</div>}

      <section className={`admin-content admin-content--${adminTab}`}>
      {adminTab === "dashboard" && (
        <section className="admin-dashboard">
          <div className="admin-dashboard__heading">
            <div>
              <span>运营概览</span>
              <strong>实时数据面板</strong>
            </div>
            <button onClick={onRefreshRakeStats}>
              <RotateCcw size={15} />
              刷新数据
            </button>
          </div>
          <div className="admin-dashboard__table">
            <div className="admin-dashboard__table-head">
              <strong>最近抽水记录</strong>
              <span>按主池/边池分别统计</span>
            </div>
            {rakeStats?.entries.length ? rakeStats.entries.slice(0, 8).map((entry, index) => (
              <article key={`${entry.hand_id}-${index}`}>
                <span>{entry.pot_type === "main" ? "主池" : "边池"}</span>
                <span>{entry.table_id}</span>
                <span>底池 {formatChips(entry.pot_amount)}</span>
                <span>服务费 {formatChips(entry.rake_amount)}</span>
                <strong>发放 {formatChips(entry.distributable_amount)}</strong>
              </article>
            )) : <p className="empty-lobby">暂无抽水记录。</p>}
          </div>
        </section>
      )}

      {adminTab === "users" && <div className="admin-layout">
        <aside className="admin-users-pane">
          <div className="history-title">
            <strong>用户列表</strong>
            <button onClick={onRefreshUsers} disabled={usersLoading}>
              <RotateCcw size={15} />
              {usersLoading ? "刷新中" : "刷新"}
            </button>
          </div>

          <div className="admin-user-list">
            {users.map((item) => (
              <button
                key={item.user_id}
                className={`admin-user-item ${selectedUser?.user_id === item.user_id ? "active" : ""}`}
                onClick={() => {
                  setDetailOpen(true);
                  setDetailTab("profile");
                  onSelectUser(item);
                }}
              >
                <strong>{item.nickname}</strong>
                <span>@{item.username}</span>
                <small>邀请码 {item.invite_code || "-"} · 注册 {item.created_at ? formatDateTime(item.created_at) : "-"}</small>
                <em>{formatChips(item.chips)}</em>
              </button>
            ))}
          </div>

          {usersNextOffset !== null && (
            <button className="history-more" onClick={onLoadMoreUsers} disabled={usersLoading}>
              {usersLoading ? "加载中" : "加载更多"}
            </button>
          )}
        </aside>
      </div>}

      {adminTab === "exchange" && <section id="admin-exchange-orders" className="admin-exchange-pane">
        <div className="history-title">
          <strong>兑换订单审核</strong>
          <button onClick={onRefreshExchange} disabled={exchangeLoading}>
            <RotateCcw size={15} />
            {exchangeLoading ? "刷新中" : "刷新"}
          </button>
        </div>
        <p className="table-history-count">共 {exchangeTotal} 单，当前显示 {exchangeOrders.length} 单</p>
        <div className="admin-exchange-list">
          {exchangeOrders.length === 0 && <p className="empty-lobby">暂无兑换订单。</p>}
          {exchangeOrders.map((order) => {
            const finished = ["completed", "failed", "cancelled"].includes(order.status);
            return (
              <article key={order.order_id} className={`admin-exchange-item ${order.status}`}>
                <div className="admin-exchange-main">
                  <strong>{order.nickname ?? order.username ?? "未知用户"}</strong>
                  <span>{order.direction === "recharge"
                    ? `充值申请：${formatChips(order.points_amount)} 积分`
                    : order.direction === "points_to_odin"
                    ? `${formatChips(order.points_amount)} 积分 → ${order.token_amount} ${order.token_ticker}`
                    : `${order.token_amount} ${order.token_ticker} → ${formatChips(order.points_amount)} 积分`}</span>
                  <em>{shortAddress(order.wallet_address)}</em>
                </div>
                <div className="admin-exchange-meta">
                  <span>{translateExchangeStatus(order.status)}</span>
                  <em>{formatDateTime(order.created_at)}</em>
                </div>
                <div className="admin-exchange-actions">
                  <button type="button" disabled={finished || order.status === "processing"} onClick={() => onUpdateExchange(order, "processing")}>
                    处理中
                  </button>
                  <button type="button" disabled={finished} onClick={() => onUpdateExchange(order, "completed")}>
                    完成
                  </button>
                  <button type="button" disabled={finished} onClick={() => onUpdateExchange(order, "failed")}>
                    失败退款
                  </button>
                  <button type="button" disabled={finished} onClick={() => onUpdateExchange(order, "cancelled")}>
                    取消退款
                  </button>
                </div>
                {order.tx_id && <p className="admin-exchange-note">TX {order.tx_id}</p>}
                {order.payment_note && <p className="admin-exchange-note">凭证：{order.payment_note}</p>}
                {order.failure_reason && <p className="admin-exchange-note">原因：{order.failure_reason}</p>}
              </article>
            );
          })}
        </div>
        {exchangeNextOffset !== null && (
          <button className="history-more" onClick={onLoadMoreExchange} disabled={exchangeLoading}>
            {exchangeLoading ? "加载中" : "加载更多"}
          </button>
        )}
      </section>}

      {adminTab === "recharge" && <section id="admin-recharge-orders" className="admin-exchange-pane">
        <form
          className="admin-recharge-filters"
          onSubmit={(event) => {
            event.preventDefault();
            const formData = new FormData(event.currentTarget);
            const nextFilters: AdminRechargeFilters = {
              status: (String(formData.get("status") ?? "") || "") as AdminRechargeStatusFilter,
              user: String(formData.get("user") ?? ""),
              date: String(formData.get("date") ?? "")
            };
            setRechargeFilters(nextFilters);
            onRefreshRecharge(nextFilters);
          }}
        >
          <label>
            <select
              name="status"
              aria-label="审核状态"
              value={rechargeFilters.status}
              onChange={(event) => setRechargeFilters((current) => ({
                ...current,
                status: event.target.value as AdminRechargeStatusFilter
              }))}
            >
              <option value="">全部</option>
              <option value="completed">审核通过</option>
              <option value="failed">审核失败</option>
              <option value="pending">待审核</option>
            </select>
          </label>
          <label>
            <input
              type="text"
              name="user"
              aria-label="用户名称"
              value={rechargeFilters.user}
              onChange={(event) => setRechargeFilters((current) => ({ ...current, user: event.target.value }))}
              placeholder="输入用户名称"
            />
          </label>
          <label>
            <input
              type="date"
              name="date"
              aria-label="日期"
              min="0001-01-01"
              max="9999-12-31"
              value={normalizeDateFilter(rechargeFilters.date)}
              onChange={(event) => setRechargeFilters((current) => ({
                ...current,
                date: normalizeDateFilter(event.target.value)
              }))}
            />
          </label>
          <button type="submit" disabled={rechargeLoading}>
            {rechargeLoading ? "查询中" : "查询"}
          </button>
        </form>
        <div className="admin-exchange-list">
          {rechargeOrders.length === 0 && <p className="empty-lobby">暂无充值/下分申请。</p>}
          {rechargeOrders.map((order) => {
            const finished = ["completed", "failed", "cancelled"].includes(order.status);
            const isWithdraw = order.direction === "withdraw";
            return (
              <article key={order.order_id} className={`admin-exchange-item admin-recharge-item ${order.status}`}>
                <div className="admin-recharge-item__row admin-recharge-item__row--primary">
                  <strong>{order.nickname ?? order.username ?? "未知用户"}</strong>
                  <span>{isWithdraw ? "申请下分" : "申请充值"}：{formatChips(order.points_amount)}</span>
                  <span className={`admin-recharge-item__status admin-recharge-item__status--${order.status}`}>
                    {translateRechargeStatus(order.status)}
                  </span>
                </div>
                <div className="admin-recharge-item__row admin-recharge-item__row--secondary">
                  <em>订单 {shortAddress(order.order_id)}</em>
                  <em>{formatDateTime(order.created_at)}</em>
                  {isWithdraw && <em>{translatePaymentChannel(order.wallet_address)}</em>}
                  {!isWithdraw && <em>优惠码：{order.coupon_code || "未填写"}</em>}
                </div>
                {!finished && (
                  <div className="admin-exchange-actions">
                    <button type="button" onClick={() => onUpdateRecharge(order, "completed")}>
                      {isWithdraw ? "审核通过" : "审核通过并入账"}
                    </button>
                    <button type="button" onClick={() => onUpdateRecharge(order, "failed")}>
                      审核失败
                    </button>
                  </div>
                )}
                {order.payment_note && <p className="admin-exchange-note">{isWithdraw ? "下分说明" : "付款凭证"}：{order.payment_note}</p>}
                <PaymentImageGallery images={order.payment_images} onOpen={setPaymentImagePreview} />
                {order.failure_reason && <p className="admin-exchange-note">原因：{order.failure_reason}</p>}
              </article>
            );
          })}
        </div>
        <p className="table-history-count admin-recharge-count">共 {rechargeTotal} 单，当前显示 {rechargeOrders.length} 单</p>
        {rechargeNextOffset !== null && (
          <button className="history-more" onClick={() => onLoadMoreRecharge(rechargeFilters)} disabled={rechargeLoading}>
            {rechargeLoading ? "加载中" : "加载更多"}
          </button>
        )}
      </section>}

      {adminTab === "coupon" && (
        <section id="admin-coupon-orders" className="admin-exchange-pane admin-coupon-pane">
          <div className="history-title">
            <strong>优惠码管理</strong>
            <button onClick={onRefreshCoupons} disabled={couponLoading}>
              <RotateCcw size={15} />
              {couponLoading ? "刷新中" : "刷新"}
            </button>
          </div>
          <div className="admin-coupon-table">
            <div className="admin-coupon-table__head">
              <span>优惠码</span>
              <span>用户</span>
              <span>核销积分</span>
              <span>订单号</span>
              <span>提交时间</span>
            </div>
            {couponOrders.length === 0 && <p className="empty-lobby">暂无用户提交优惠码。</p>}
            {couponOrders.map((order) => (
              <button
                key={order.order_id}
                type="button"
                className="admin-coupon-row"
                onClick={() => {
                  setCouponEditOrder(order);
                  setCouponRedeemDraft(order.coupon_redeem_points == null ? "" : String(order.coupon_redeem_points));
                }}
              >
                <strong>{order.coupon_code}</strong>
                <span>{order.nickname ?? order.username ?? "未知用户"}</span>
                <span>{order.coupon_redeem_points == null ? "" : formatChips(order.coupon_redeem_points)}</span>
                <em>{shortAddress(order.order_id)}</em>
                <span>{formatDateTime(order.created_at)}</span>
              </button>
            ))}
          </div>
          <p className="table-history-count admin-recharge-count">共 {couponTotal} 条，当前显示 {couponOrders.length} 条</p>
          {couponNextOffset !== null && (
            <button className="history-more" onClick={onLoadMoreCoupons} disabled={couponLoading}>
              {couponLoading ? "加载中" : "加载更多"}
            </button>
          )}
        </section>
      )}

      {couponEditOrder && (
        <div className="coupon-edit-modal" onClick={() => setCouponEditOrder(null)}>
          <section className="coupon-edit-dialog" onClick={(event) => event.stopPropagation()}>
            <div className="history-title">
              <strong>编辑核销积分</strong>
              <button type="button" onClick={() => setCouponEditOrder(null)}>
                <X size={15} />
                关闭
              </button>
            </div>
            <div className="coupon-edit-summary">
              <span>优惠码</span>
              <strong>{couponEditOrder.coupon_code}</strong>
              <span>用户</span>
              <strong>{couponEditOrder.nickname ?? couponEditOrder.username ?? "未知用户"}</strong>
            </div>
            <label className="coupon-edit-field">
              核销积分
              <input
                inputMode="numeric"
                placeholder="留空表示未填写"
                value={couponRedeemDraft}
                onChange={(event) => setCouponRedeemDraft(event.target.value.replace(/[^\d]/g, ""))}
              />
            </label>
            <div className="coupon-edit-actions">
              <button type="button" className="ghost" onClick={() => setCouponEditOrder(null)}>
                取消
              </button>
              <button
                type="button"
                onClick={() => {
                  const redeemPoints = couponRedeemDraft.trim() ? Number(couponRedeemDraft) : null;
                  onSaveCouponRedeemPoints(couponEditOrder, redeemPoints);
                  setCouponEditOrder(null);
                }}
                disabled={couponLoading}
              >
                {couponLoading ? "保存中" : "保存"}
              </button>
            </div>
          </section>
        </div>
      )}

      {adminTab === "settings" && (
        <section className="admin-settings-pane">
          <div className="history-title">
            <strong>兑换比例设置</strong>
            <button onClick={onRefreshSettings} disabled={settingsLoading}>
              <RotateCcw size={15} />
              {settingsLoading ? "读取中" : "刷新"}
            </button>
          </div>
          <p className="admin-settings-help">
            修改后只影响新的报价和新订单，已经创建的订单仍保留创建时的比例。
          </p>
          {(draftSettings || settingsLoading) && (
            <div className="admin-settings-form">
              {settingsLoading && !draftSettings && <p className="admin-settings-help">正在读取当前兑换配置...</p>}
              {draftSettings && <>
              <label>
                <span>每 1 ODIN 对应积分</span>
                <input
                  inputMode="numeric"
                  value={draftSettings.points_per_token}
                  onChange={(event) => setDraftSettings({ ...draftSettings, points_per_token: Number(event.target.value.replace(/[^\d]/g, "")) })}
                />
              </label>
              <label>
                <span>每日兑换积分上限</span>
                <input
                  inputMode="numeric"
                  value={draftSettings.daily_points_limit}
                  onChange={(event) => setDraftSettings({ ...draftSettings, daily_points_limit: Number(event.target.value.replace(/[^\d]/g, "")) })}
                />
              </label>
              <label>
                <span>顶部网站地址</span>
                <input
                  type="url"
                  placeholder="https://example.com"
                  value={draftSettings.external_site_url}
                  onChange={(event) => setDraftSettings({ ...draftSettings, external_site_url: event.target.value })}
                />
              </label>
              <button
                className="match-button"
                disabled={settingsSaving || draftSettings.points_per_token <= 0 || draftSettings.daily_points_limit <= 0}
                onClick={() => onSaveSettings(draftSettings)}
              >
                {settingsSaving ? "保存中" : "保存设置"}
              </button>
              </>}
            </div>
          )}
        </section>
      )}

      {adminTab === "rake" && (
        <section className="admin-settings-pane">
          <div className="history-title">
            <strong>抽水设置</strong>
            <button onClick={() => onRefreshRakeSettings(rakeTier)} disabled={rakeSettingsSaving}>
              <RotateCcw size={15} />
              {rakeSettingsSaving ? "读取中" : "刷新"}
            </button>
          </div>
          <p className="admin-settings-help">
            所有可争夺池合计后只计算一次抽水，再按各池原始金额比例分摊；未被跟注的筹码退还且不抽水。设置只影响新牌局。
          </p>
          <nav className="admin-tabs" aria-label="桌级抽水设置">
            {([
              ["beginner", "新手桌 10/20"],
              ["advanced", "进阶桌 50/100"],
              ["expert", "高手桌 100/200"]
            ] as const).map(([tier, label]) => (
              <button
                key={tier}
                className={rakeTier === tier ? "selected" : ""}
                onClick={() => {
                  setRakeTier(tier);
                  onRefreshRakeSettings(tier);
                }}
              >
                {label}
              </button>
            ))}
          </nav>
          {draftRakeSettings && (
            <div className="admin-settings-form">
              <label>
                <span>启用抽水</span>
                <input
                  type="checkbox"
                  checked={draftRakeSettings.enabled}
                  onChange={(event) => setDraftRakeSettings({ ...draftRakeSettings, enabled: event.target.checked })}
                />
              </label>
              {([
                ["当前比例（基点，500 = 5%）", "rate_bps"],
                ["最小抽水积分", "min_amount"],
                ["最大抽水积分", "max_amount"]
              ] as const).map(([label, key]) => (
                <label key={key}>
                  <span>{label}</span>
                  <input
                    inputMode="numeric"
                    value={draftRakeSettings[key]}
                    onChange={(event) => setDraftRakeSettings({
                      ...draftRakeSettings,
                      [key]: Number(event.target.value.replace(/[^\d]/g, ""))
                    })}
                  />
                </label>
              ))}
              <button
                className="match-button"
                disabled={
                  rakeSettingsSaving ||
                  draftRakeSettings.min_amount < 0 ||
                  draftRakeSettings.max_amount < 0 ||
                  draftRakeSettings.min_amount > draftRakeSettings.max_amount ||
                  draftRakeSettings.rate_bps < 0 ||
                  draftRakeSettings.rate_bps > 10_000
                }
                onClick={() => onSaveRakeSettings(draftRakeSettings)}
              >
                {rakeSettingsSaving ? "保存中" : "保存抽水设置"}
              </button>
            </div>
          )}
        </section>
      )}

      {adminTab === "rake_stats" && (
        <section className="admin-settings-pane">
          <div className="history-title">
            <strong>抽水统计</strong>
            <button onClick={onRefreshRakeStats}>
              <RotateCcw size={15} />
              刷新
            </button>
          </div>
          <div className="admin-settings-form">
            <label>
              <span>日期</span>
              <input
                type="date"
                value={rakeStatsFilters.date}
                onChange={(event) => onChangeRakeStatsFilters({ ...rakeStatsFilters, date: event.target.value })}
              />
            </label>
            <button className="match-button" onClick={onRefreshRakeStats}>刷新</button>
          </div>
          {rakeStats && (
            <>
              <div className="admin-stats">
                <article><span>累计抽水</span><strong>{formatChips(rakeStats.total_rake)}</strong></article>
                <article><span>今日抽水</span><strong>{formatChips(rakeStats.today_rake)}</strong></article>
                <article><span>涉及牌局</span><strong>{formatChips(rakeStats.hand_count)}</strong></article>
              </div>
              <div className="admin-user-list">
                {rakeStats.entries.map((entry, index) => (
                  <article className="admin-user-item" key={`${entry.hand_id}-${index}`}>
                    <strong>{entry.pot_type === "main" ? "主池" : "边池"} · {formatChips(entry.rake_amount)}</strong>
                    <span>房间 {entry.table_id} · 牌局 {entry.hand_id}</span>
                    <em>底池 {formatChips(entry.pot_amount)} / 发放 {formatChips(entry.distributable_amount)}</em>
                  </article>
                ))}
              </div>
            </>
          )}
        </section>
      )}

      {adminTab === "audit" && (
        <section className="admin-settings-pane">
          <div className="history-title">
            <strong>后台操作日志</strong>
            <button onClick={onRefreshAuditLogs}>
              <RotateCcw size={15} />
              刷新
            </button>
          </div>
          <div className="admin-user-list">
            {auditLogs.length === 0 && <p className="empty-lobby">暂无操作日志。</p>}
            {auditLogs.map((log) => (
              <article className="admin-user-item" key={log.audit_id}>
                <strong>{log.action} · {log.success ? "成功" : "失败"}</strong>
                <span>{log.admin_subject} · {formatDateTime(log.created_at)}</span>
                <em>
                  {log.before_value ? JSON.stringify(log.before_value) : "-"} →{" "}
                  {log.after_value ? JSON.stringify(log.after_value) : "-"}
                </em>
              </article>
            ))}
          </div>
        </section>
      )}

      {adminTab === "cleanup" && (
        <section className="admin-settings-pane">
          <div className="history-title">
            <strong>清理数据</strong>
          </div>
          <form
            className="admin-cleanup-form"
            onSubmit={(event) => {
              event.preventDefault();
              const normalizedDate = normalizeDateFilter(cleanupDate);
              if (!normalizedDate) return;
              const confirmed = window.confirm(`确定硬删除 ${normalizedDate} 的所有游戏数据、充值和下分数据吗？删除后不可恢复。`);
              if (confirmed) onCleanupData(normalizedDate);
            }}
          >
            <label>
              <input
                type="date"
                value={normalizeDateFilter(cleanupDate)}
                min="0001-01-01"
                max="9999-12-31"
                onChange={(event) => setCleanupDate(normalizeDateFilter(event.target.value))}
                aria-label="清理日期"
              />
            </label>
            <button type="submit" disabled={cleanupLoading || !normalizeDateFilter(cleanupDate)}>
              {cleanupLoading ? "清理中" : "清理数据"}
            </button>
          </form>
          <p className="admin-settings-help">
            将硬删除所选日期当天的牌局记录、游戏流水、抽水记录、充值申请和下分申请数据。
          </p>
        </section>
      )}

      {adminTab === "operations" && (
        <section className="admin-settings-pane">
          <div className="history-title"><strong>运营管理</strong></div>
          <div className="admin-settings-form">
            {([
              ["签到奖励", "checkin_reward"], ["连续签到奖励", "streak_bonus"],
              ["邀请返利比例（基点）", "invite_rate_bps"], ["最低有效充值", "min_recharge"],
              ["单笔返利上限", "single_rebate_cap"], ["累计返利上限", "user_rebate_cap"]
            ] as const).map(([label, key]) => (
              <label key={key}><span>{label}</span><input inputMode="numeric" value={operationSettings[key]} onChange={(event) => setOperationSettings({ ...operationSettings, [key]: Number(event.target.value.replace(/\D/g, "")) })} /></label>
            ))}
            <button className="match-button" onClick={() => void fetch(`${apiBaseUrl}/admin/operations/settings`, { method: "PUT", headers: { "Content-Type": "application/json", "x-admin-token": adminToken }, body: JSON.stringify(operationSettings) })}>保存运营配置</button>
          </div>
          <div className="admin-user-list">
            <strong>最近奖励记录</strong>
            {operationRewards.map((reward) => <article className="admin-user-item" key={reward.reward_id}><strong>{reward.reward_type} · +{reward.amount}</strong><span>{reward.user_id ?? "-"}</span><em>{reward.note ?? ""}</em></article>)}
          </div>
        </section>
      )}

      {adminTab === "email" && <section className="admin-settings-pane">
        <div className="history-title"><strong>发信设置</strong></div>
        <div className="admin-settings-form">
          <label><span>发件邮箱</span><input type="email" value={emailSettings.from_address} onChange={(event) => setEmailSettings({ ...emailSettings, from_address: event.target.value })} /></label>
          <label><span>发件人名称</span><input value={emailSettings.from_name} onChange={(event) => setEmailSettings({ ...emailSettings, from_name: event.target.value })} /></label>
          <button className="match-button" type="button" onClick={() => void fetch(`${apiBaseUrl}/admin/email-settings`, { method: "PUT", headers: { "Content-Type": "application/json", "x-admin-token": adminToken }, body: JSON.stringify(emailSettings) }).then(async (response) => { if (!response.ok) throw new Error((await response.json()).detail ?? "保存失败"); setEmailSettingsMessage("发件配置已保存"); }).catch((error) => setEmailSettingsMessage(error.message))}>保存发件配置</button>
          <p>Resend Key：{emailSettings.api_key_configured ? "已在服务器配置" : "未配置"}；验证码密钥：{emailSettings.code_secret_configured ? "已配置" : "未配置"}</p>
          {emailSettingsMessage && <p role="status">{emailSettingsMessage}</p>}
        </div>
      </section>}

      {adminTab === "support" && (
        <AdminSupportPanel
          apiBaseUrl={apiBaseUrl}
          adminToken={adminToken}
          conversations={supportConversations}
          loading={supportLoading}
          onRefresh={onRefreshSupport}
        />
      )}

      {adminTab === "users" && detailOpen && selectedUser && (
        <div className="admin-detail-modal" onClick={() => setDetailOpen(false)}>
          <section className="admin-detail-pane admin-detail-dialog" onClick={(event) => event.stopPropagation()}>
            <>
              <div className="history-title">
                <strong>用户详情</strong>
                <button onClick={() => setDetailOpen(false)}>
                  <X size={15} />
                  关闭
                </button>
              </div>

              <div className="admin-detail-tabs" role="tablist">
                <button type="button" className={detailTab === "profile" ? "active" : ""} onClick={() => setDetailTab("profile")}>用户详情</button>
                <button type="button" className={detailTab === "adjust" ? "active" : ""} onClick={() => setDetailTab("adjust")}>人工调整</button>
                <button type="button" className={detailTab === "ledger" ? "active" : ""} onClick={() => setDetailTab("ledger")}>用户流水</button>
                <button type="button" className={detailTab === "invite" ? "active" : ""} onClick={() => setDetailTab("invite")}>邀请</button>
              </div>

              {detailTab === "profile" && <>
              <div className="admin-user-card">
                <strong>{selectedUser.nickname}</strong>
                <p>@{selectedUser.username}</p>
                <p>邀请码：{selectedUser.invite_code || "-"}</p>
                <p>注册日期：{selectedUser.created_at ? formatDateTime(selectedUser.created_at) : "-"}</p>
                <div className="admin-user-card__financial">
                  <div className="admin-user-card__stats">
                    <div><span>已充值</span><strong>{formatChips(ledgerCreditTotal)}</strong></div>
                    <div><span>已提现</span><strong>{formatChips(ledgerDebitTotal)}</strong></div>
                  </div>
                  <div className="admin-user-card__balance">
                    <span>账户余额</span>
                    <strong>{formatChips(selectedUser.chips)}</strong>
                  </div>
                </div>
              </div>
              </>}

              {detailTab === "adjust" && <div className="wallet-deposit admin-adjust-card">
                <div>
                  <strong>人工调整</strong>
                  <span>正数加筹码，负数扣筹码，都会写入 admin_adjust 流水。</span>
                </div>
                <div className="wallet-deposit__quick">
                  {quickAdjustAmounts.map((amount) => (
                    <button key={amount} type="button" onClick={() => onChangeAdjustAmount(String(amount))}>
                      {formatSignedChips(amount)}
                    </button>
                  ))}
                </div>
                <div className="wallet-deposit__form admin-adjust-form">
                  <input
                    inputMode="numeric"
                    value={adjustAmount}
                    onChange={(event) => onChangeAdjustAmount(event.target.value.replace(/[^\d-]/g, ""))}
                    placeholder="输入调整金额"
                  />
                  <input
                    value={adjustNote}
                    onChange={(event) => onChangeAdjustNote(event.target.value)}
                    placeholder="调整备注"
                  />
                </div>
                <button className="match-button" onClick={onSubmitAdjust} disabled={!canSubmit}>
                  确认调整
                </button>
              </div>}

              {detailTab === "invite" && <AdminInvitePanel data={inviteData} />}

              {detailTab === "ledger" && <>
              <div className="history-title">
                <strong>用户流水</strong>
                <button onClick={onRefreshLedger} disabled={ledgerLoading}>
                  <RotateCcw size={15} />
                  {ledgerLoading ? "刷新中" : "刷新"}
                </button>
              </div>

              <div className="ledger-list admin-ledger-list">
                {ledgerEntries.length === 0 && <p className="empty-lobby">这个用户还没有流水记录。</p>}
                {ledgerEntries.map((entry) => (
                  <article key={entry.ledger_id} className="ledger-item">
                    <div>
                      <strong>{translateLedgerKind(entry.kind)}</strong>
                      <span>{formatDateTime(entry.created_at)}</span>
                      {(entry.table_id || entry.hand_id) && (
                        <em>
                          {entry.table_id ? `桌 ${entry.table_id}` : ""}
                          {entry.hand_id ? " · 本手记录" : ""}
                        </em>
                      )}
                    </div>
                    <div className="ledger-item__amount">
                      <strong className={entry.amount >= 0 ? "positive" : "negative"}>
                        {formatSignedChips(entry.amount)}
                      </strong>
                      <span>余额 {formatChips(entry.balance_after)}</span>
                    </div>
                  </article>
                ))}
              </div>

              <div className="admin-ledger-summary">
                <span>共 {ledgerTotal} 条，当前显示 {ledgerEntries.length} 条</span>
              </div>

              {ledgerNextOffset !== null && (
                <button className="history-more" onClick={onLoadMoreLedger} disabled={ledgerLoading}>
                  {ledgerLoading ? "加载中" : "加载更多"}
                </button>
              )}
              </>}
            </>
          </section>
        </div>
      )}
      <PaymentGuideModal
        url={paymentImagePreview}
        onClose={() => setPaymentImagePreview("")}
      />
      </section>
      </div>
    </main>
  );
}

function HistoryPanel({
  records,
  selectedHand,
  currentUserId,
  loading,
  total,
  hasMore,
  onRefresh,
  onLoadMore,
  onOpen
}: {
  records: HandHistorySummary[];
  selectedHand: HandHistoryDetail | null;
  currentUserId: string | null;
  loading: boolean;
  total: number;
  hasMore: boolean;
  onRefresh: () => void;
  onLoadMore: () => void;
  onOpen: (handId: string) => void;
}) {
  const selectedMainWinnerInfos = selectedHand ? getMainPotWinnerInfosFromHistory(selectedHand) : [];
  const selectedSideWinnerInfos = selectedHand ? getSidePotWinnerInfosFromHistory(selectedHand) : [];
  const shouldRevealSelectedWinnerCards = Boolean(selectedHand && shouldRevealHistoryWinnerCards(selectedHand));

  return (
    <section className="history-card">
      <div className="history-title">
        <strong>牌局记录</strong>
        <button onClick={onRefresh} disabled={loading}>
          <RotateCcw size={15} />
          {loading ? "刷新中" : "刷新"}
        </button>
      </div>

      <div className="lobby-history-layout">
        <div className="table-history-list-pane">
          <p className="table-history-count">我的牌局共 {total} 手，当前显示 {records.length} 手</p>
          <div className="table-history-list">
            {records.length === 0 && <p className="empty-lobby">你还没有完成的牌局，打一手后这里会出现记录。</p>}
            {records.map((record) => {
              const winRole = getHistorySummaryWinRole(record, currentUserId);
              return (
                <button
                  key={record.hand_id}
                  className={`history-item ${selectedHand?.hand_id === record.hand_id ? "active" : ""}`}
                  onClick={() => onOpen(record.hand_id)}
                >
                  <span>{formatDateTime(record.ended_at)}</span>
                  <strong>{formatBlind(record.small_blind, record.big_blind)}</strong>
                  <em>{translateEndReason(record.end_reason)}</em>
                  {winRole && <i className={`history-win-badge ${winRole}`}>{getHistoryWinRoleLabel(winRole)}</i>}
                </button>
              );
            })}
          </div>

          {hasMore && (
            <button className="history-more" onClick={onLoadMore} disabled={loading}>
              {loading ? "加载中" : "加载更多"}
            </button>
          )}
        </div>

        <div className="table-history-detail-pane">
          {selectedHand ? (
            <HistoryDetail
              hand={selectedHand}
              mainWinnerInfos={selectedMainWinnerInfos}
              sideWinnerInfos={selectedSideWinnerInfos}
              shouldRevealWinnerCards={shouldRevealSelectedWinnerCards}
            />
          ) : (
            <p className="empty-lobby">选择左侧牌局查看详情。</p>
          )}
        </div>
      </div>
    </section>
  );
}

function HistoryDetail({
  hand,
  mainWinnerInfos,
  sideWinnerInfos,
  shouldRevealWinnerCards,
  selfInfo
}: {
  hand: HandHistoryDetail;
  mainWinnerInfos: SettlementWinnerInfo[];
  sideWinnerInfos: SettlementWinnerInfo[];
  shouldRevealWinnerCards: boolean;
  selfInfo?: ReturnType<typeof getHistoryPlayerInfo>;
}) {
  return (
    <div className="history-detail">
      <div>
        <strong>详情</strong>
      </div>
      <p>公共牌：{hand.board.length ? hand.board.map(formatCardText).join(" ") : "未摊牌"}</p>
      <p>赢家：{getHistoryWinnerText(hand)}</p>
      {hand.settlement && (
        <div className="history-settlement-fees">
          <p>底池总额：{formatChips(getHistorySettlementPotTotal(hand.settlement))}</p>
          <p>服务费：-{formatChips(hand.settlement.total_rake ?? 0)}</p>
          {hand.settlement.awards
            .filter((award) => !award.is_return && (award.rake_amount ?? 0) > 0)
            .map((award, index) => (
              <p key={`rake-${index}`}>
                {index === 0 ? "主池" : "边池"}：底池 {formatChips(award.amount)} / 服务费 {formatChips(award.rake_amount ?? 0)} / 发放 {formatChips(award.distributable_amount ?? 0)}
              </p>
            ))}
        </div>
      )}
      <p>主池赢家：{formatSettlementWinnerNames(mainWinnerInfos)}</p>
      {shouldRevealWinnerCards && (
        <>
          <p>主池赢家手牌：{formatSettlementWinnerCards(mainWinnerInfos)}</p>
          <p>主池赢家牌型：{formatSettlementWinnerHandNames(mainWinnerInfos)}</p>
        </>
      )}
      {sideWinnerInfos.length > 0 && (
        <>
          <p>分池赢家：{formatSettlementWinnerNames(sideWinnerInfos)}</p>
          {shouldRevealWinnerCards && (
            <>
              <p>分池赢家手牌：{formatSettlementWinnerCards(sideWinnerInfos)}</p>
              <p>分池赢家牌型：{formatSettlementWinnerHandNames(sideWinnerInfos)}</p>
            </>
          )}
        </>
      )}
      {selfInfo !== undefined && (
        <>
          <p>本家手牌：{selfInfo ? formatHistoryCards(selfInfo.hole_cards) : "未参与"}</p>
          <p>本家牌型：{selfInfo ? formatHistoryHandName(selfInfo.hand_name) : "未参与"}</p>
        </>
      )}
      <div className="history-players">
        {hand.players.map((player) => (
          <span key={player.player_id}>
            {player.display_name}：{formatChips(player.starting_stack)} → {formatChips(player.ending_stack)}
          </span>
        ))}
      </div>
      <div className="history-actions">
        {hand.actions.slice().reverse().slice(0, 8).map((action, index) => (
          <span key={`${action.created_at}-${index}`}>
            <strong>{action.display_name ?? "System"}</strong>
            <em className={`history-action-badge tone-${getHistoryActionTone(action.action)}`}>
              {formatHistoryAction(action.action)}
            </em>
            {action.amount > 0 && <b>{formatChips(action.amount)}</b>}
          </span>
        ))}
      </div>
    </div>
  );
}

function DealAnimation({ seatViews, buttonSeat }: { seatViews: SeatView[]; buttonSeat: number | null }) {
  const occupiedSeats = seatViews
    .filter((view): view is SeatView & { player: PlayerState } => Boolean(view.player))
    .sort((left, right) => left.player.seat_no - right.player.seat_no);
  const dealerIndex = Math.max(0, occupiedSeats.findIndex((view) => view.player.seat_no === buttonSeat));
  const clockwiseSeats = [...occupiedSeats.slice(dealerIndex), ...occupiedSeats.slice(0, dealerIndex)];
  const cards = [0, 1].flatMap((round) =>
    clockwiseSeats.map((view, playerIndex) => ({
      key: `${view.position}-${round}`,
      position: view.position,
      delay: (round * clockwiseSeats.length + playerIndex) * 180
    }))
  );

  return (
    <div className="deal-animation" aria-hidden="true">
      <div className="deal-deck">
        <CardView />
        <CardView />
        <span>发牌</span>
      </div>
      {cards.map((card) => (
        <div
          key={card.key}
          className={`deal-fly-card deal-target-${card.position}`}
          style={{ "--deal-delay": `${card.delay}ms` } as CSSProperties}
        >
          <CardView />
        </div>
      ))}
    </div>
  );
}

function getSeatMarkerFromView(view: SeatView, buttonSeat: number | null): SeatMarker {
  return buttonSeat !== null && view.player?.seat_no === buttonSeat ? "D" : null;
}

function buildSeatViews(state: TableState | null, self: PlayerState | null): SeatView[] {
  if (!state) {
    return Array.from({ length: 6 }, (_, index) => ({
      player: null,
      position: index + 1,
      label: `空座${index + 1}`
    }));
  }
  const seatMap = new Map(state.players.map((player) => [player.seat_no, player]));
  const selfSeat = self?.seat_no ?? 1;
  return Array.from({ length: 6 }, (_, offset) => {
    const seatNo = ((selfSeat - 1 + offset) % 6) + 1;
    const player = seatMap.get(seatNo) ?? null;
    return {
      player,
      position: offset + 1,
      label: player?.display_name ?? `空座${seatNo}`
    };
  });
}

function getBlindSeats(state: TableState | null) {
  if (!state?.button_seat) return { smallBlindSeat: null, bigBlindSeat: null };
  const liveSeats = state.players
    .filter((player) => !["waiting", "out"].includes(player.status))
    .map((player) => player.seat_no)
    .sort((left, right) => left - right);
  if (liveSeats.length < 2) return { smallBlindSeat: null, bigBlindSeat: null };
  const nextSeatAfter = (seatNo: number) => liveSeats.find((seat) => seat > seatNo) ?? liveSeats[0];
  const smallBlindSeat = liveSeats.length === 2 ? state.button_seat : nextSeatAfter(state.button_seat);
  return { smallBlindSeat, bigBlindSeat: nextSeatAfter(smallBlindSeat) };
}

function getSeatMarker(state: TableState | null, player: PlayerState | null): SeatMarker {
  if (!state || !player) return null;
  const { smallBlindSeat, bigBlindSeat } = getBlindSeats(state);
  if (state.button_seat === player.seat_no) return "D";
  if (smallBlindSeat === player.seat_no) return "SB";
  if (bigBlindSeat === player.seat_no) return "BB";
  return null;
}

function buildCountdownBase(state: TableState | null, receivedAt = performance.now()) {
  if (!state || !state.server_now) return null;
  if (state.hand_active && state.action_deadline_at) {
    const actionStartDelayMs =
      state.action_start_at !== undefined && state.action_start_at !== null
        ? Math.max(0, (state.action_start_at - state.server_now) * 1000)
        : null;
    const baseRemainingMs =
      state.action_start_at !== undefined &&
      state.action_start_at !== null &&
      state.action_base_timeout_seconds !== undefined
        ? Math.max(0, (state.action_start_at + state.action_base_timeout_seconds - state.server_now) * 1000)
        : undefined;
    return {
      remainingMs: Math.max(0, (state.action_deadline_at - state.server_now) * 1000),
      baseRemainingMs,
      receivedAt,
      kind: "action" as const,
      startsAtMs: actionStartDelayMs === null ? null : receivedAt + actionStartDelayMs
    };
  }
  if (!state.hand_active && state.pending_restart_hand_start_at) {
    return {
      remainingMs: Math.max(0, (state.pending_restart_hand_start_at - state.server_now) * 1000),
      receivedAt,
      kind: "settlement_restart" as const,
      startsAtMs: null
    };
  }
  if (!state.hand_active && state.pending_initial_hand_start_at) {
    return {
      remainingMs: Math.max(0, (state.pending_initial_hand_start_at - state.server_now) * 1000),
      receivedAt,
      kind: "initial_start" as const,
      startsAtMs: null
    };
  }
  return null;
}

function getBoardRevealDelayMs(
  previousState: TableState | null,
  nextState: TableState,
  message: ServerMessage
) {
  if (!previousState || message.type !== "action_applied") return 0;
  if (nextState.hand_id !== previousState.hand_id) return 0;
  if (nextState.board.length <= previousState.board.length) return 0;
  if (isAllInShowdownSettlement(nextState)) {
    return SHOWDOWN_CARD_FLIP_MS + ALL_IN_SHOWDOWN_PRE_RUNOUT_WAIT_MS;
  }
  return 1900;
}

function getSettlementBoardCompletionDelayMs(
  nextState: TableState,
  pendingBoardRevealDelayMs: number,
  boardVisible: boolean,
  visibleBoardCount: number
) {
  if (!isShowdownSettlement(nextState.settlement)) return 0;
  const nextBoardLength = getSettlementBoard(nextState).length;
  if (nextBoardLength < 5) return 0;
  const currentVisibleCount = boardVisible ? visibleBoardCount : 0;
  const newCardCount = Math.max(0, nextBoardLength - currentVisibleCount);
  if (newCardCount === 0) return 0;
  return pendingBoardRevealDelayMs + getBoardRevealAnimationDurationMs(newCardCount);
}

function getBoardRevealAnimationDurationMs(cardCount: number) {
  if (cardCount <= 0) return 0;
  return BOARD_REVEAL_ANIMATION_MS + (cardCount - 1) * BOARD_REVEAL_STAGGER_MS + BOARD_REVEAL_BUFFER_MS;
}

function getCountdownDisplay(
  state: TableState | null,
  countdownBase: CountdownBase | null,
  now: number
) : CountdownDisplay | null {
  if (!state || !countdownBase) return null;
  if (
    !state.hand_active &&
    !state.pending_initial_hand_start_at &&
    !state.pending_restart_hand_start_at
  ) {
    return null;
  }
  if (!countdownBase) return null;
  if (countdownBase.kind === "action" && countdownBase.startsAtMs !== undefined && countdownBase.startsAtMs !== null && now < countdownBase.startsAtMs) {
    return null;
  }
  const elapsedMs = now - countdownBase.receivedAt;
  if (countdownBase.kind === "action") {
    const baseRemainingMs =
      countdownBase.baseRemainingMs === undefined
        ? null
        : countdownBase.baseRemainingMs - elapsedMs;
    if (baseRemainingMs !== null && baseRemainingMs > 0) {
      return {
        seconds: Math.max(0, Math.ceil(baseRemainingMs / 1000)),
        phase: "action"
      };
    }
    return {
      seconds: Math.max(0, Math.ceil((countdownBase.remainingMs - elapsedMs) / 1000)),
      phase: "time_bank"
    };
  }
  return {
    seconds: Math.max(0, Math.ceil((countdownBase.remainingMs - elapsedMs) / 1000)),
    phase: countdownBase.kind
  };
}

function getMaxMatchedStackAmount(state: TableState | null, self: PlayerState | null) {
  if (!state || !self) return 1;
  const effectiveStackCaps = state.players
    .filter((player) => ["active", "all_in"].includes(player.status))
    .map((player) => player.current_bet + player.stack)
    .filter((amount) => amount > 0);
  if (!effectiveStackCaps.length) return self.stack;
  const shortestEffectiveTotal = Math.min(...effectiveStackCaps);
  return Math.max(0, Math.min(self.stack, shortestEffectiveTotal - self.current_bet));
}

function ActionBarV2({
  isMyTurn,
  canFold,
  isDealing,
  isActionLocked,
  pendingStartSeconds,
  stack,
  currentRoundBet,
  tableCurrentBet,
  minRaise,
  bigBlind,
  potAmount,
  isPreflop,
  maxRaiseAmount,
  raiseAmount,
  setRaiseAmount,
  actionPending,
  onAction
}: {
  isMyTurn: boolean;
  canFold: boolean;
  isDealing: boolean;
  isActionLocked: boolean;
  pendingStartSeconds: number | null;
  stack: number;
  currentRoundBet: number;
  tableCurrentBet: number;
  minRaise: number;
  bigBlind: number;
  potAmount: number;
  isPreflop: boolean;
  maxRaiseAmount: number;
  raiseAmount: number;
  setRaiseAmount: (amount: number) => void;
  actionPending: boolean;
  onAction: (action: string, amount?: number) => void;
}) {
  const [raiseMenuOpen, setRaiseMenuOpen] = useState(false);
  const [manualRaiseValue, setManualRaiseValue] = useState("");
  const [raisePercent, setRaisePercent] = useState(0);
  const manualRaiseAmount = Number(manualRaiseValue);
  const toRaiseTarget = (additionalAmount: number) => currentRoundBet + additionalAmount;
  const minRaiseTarget = tableCurrentBet + minRaise;
  const maxRaiseTarget = currentRoundBet + stack;
  // 3Bet 按当前桌面下注额计算，不能固定使用大盲注的 3 倍。
  const threeBetTarget = tableCurrentBet * 3;
  const canCheck = currentRoundBet === tableCurrentBet;
  const canCall = currentRoundBet < tableCurrentBet;
  const canRaiseTo = (targetTotal: number) =>
    Number.isFinite(targetTotal) &&
    targetTotal > tableCurrentBet &&
    targetTotal <= maxRaiseTarget &&
    (targetTotal - tableCurrentBet >= minRaise || targetTotal === maxRaiseTarget);
  // Pot 按钮只允许在翻牌后且当前已有可计算底池时使用。
  // 底池为 0 时不能退化成普通最小加注，否则会出现按钮可点但牌局状态卡住。
  const canUsePot = !isPreflop && potAmount > 0;
  const getPotPercentTarget = (percent: number) =>
    toRaiseTarget(Math.round(potAmount * percent));
  const canUsePotPercent = (percent: number) => {
    if (!canUsePot || actionPending) return false;
    const targetTotal = getPotPercentTarget(percent);
    return targetTotal <= maxRaiseTarget && canRaiseTo(targetTotal);
  };
  const submitPotPercent = (percent: number) => {
    if (!canUsePotPercent(percent)) return;
    const targetTotal = getPotPercentTarget(percent);
    submitRaise(targetTotal);
  };
  const submitAllInAmount = (additionalAmount: number) => {
    const targetTotal = toRaiseTarget(Math.min(stack, additionalAmount));
    if (targetTotal <= tableCurrentBet) {
      setRaiseMenuOpen(false);
      onAction("call");
      return;
    }
    submitRaise(targetTotal);
  };
  const submitRaise = (amount: number) => {
    if (!Number.isFinite(amount) || amount <= 0) return;
    setRaiseMenuOpen(false);
    onAction("raise", amount);
  };
  const updateRaiseByPercent = (percent: number) => {
    setRaisePercent(percent);
    const nextAmount = Math.max(1, Math.round((stack * percent) / 100));
    setManualRaiseValue(String(nextAmount));
    setRaiseAmount(nextAmount);
  };
  const getDefaultManualRaiseAmount = () =>
    Math.max(1, Math.min(stack, Math.max(1, minRaiseTarget - currentRoundBet)));
  const syncManualRaiseAmount = (amount: number) => {
    const nextAmount = Math.max(1, Math.min(stack, Math.round(amount)));
    setManualRaiseValue(String(nextAmount));
    setRaiseAmount(nextAmount);
    setRaisePercent(Math.min(100, Math.round((nextAmount / Math.max(1, stack)) * 100)));
  };
  const toggleRaiseMenu = () => {
    if (!raiseMenuOpen) syncManualRaiseAmount(getDefaultManualRaiseAmount());
    setRaiseMenuOpen(!raiseMenuOpen);
  };
  const adjustManualRaise = (delta: number) => {
    const currentAmount = Number(manualRaiseValue);
    syncManualRaiseAmount((Number.isFinite(currentAmount) ? currentAmount : getDefaultManualRaiseAmount()) + delta);
  };
  const updateManualRaise = (value: string) => {
    setManualRaiseValue(value);
    const nextAmount = Number(value);
    if (!Number.isFinite(nextAmount) || nextAmount <= 0) {
      setRaisePercent(0);
      return;
    }
    setRaiseAmount(nextAmount);
    setRaisePercent(Math.min(100, Math.round((nextAmount / Math.max(1, stack)) * 100)));
  };

  if (isDealing) return <div className="mobile-action-bar waiting">Dealing...</div>;
  if (isActionLocked) return <div className="mobile-action-bar waiting">翻牌中，请稍候</div>;
  if (!canFold) {
    return (
      <div className="mobile-action-bar waiting">
        {pendingStartSeconds !== null ? `等待开局 ${pendingStartSeconds}s` : "Waiting next hand"}
      </div>
    );
  }
  if (!isMyTurn) {
    return (
      <div className="mobile-action-bar passive">
        <span className="action-slot-placeholder" />
        <span className="action-slot-placeholder" />
        <span className="action-slot-placeholder" />
        <span className="action-slot-placeholder" />
      </div>
    );
  }

  return (
    <>
      {raiseMenuOpen && (
        <div className="raise-backdrop" onClick={() => setRaiseMenuOpen(false)}>
          <div className="raise-sheet" onClick={(event) => event.stopPropagation()}>
          <button disabled={actionPending} className="all-in" onClick={() => submitAllInAmount(stack)}>All In</button>
          <button disabled={actionPending} onClick={() => submitAllInAmount(maxRaiseAmount)}>Max</button>
          <button disabled={!canUsePotPercent(0.3)} onClick={() => submitPotPercent(0.3)}>30% Pot</button>
          <button disabled={!canUsePotPercent(0.5)} onClick={() => submitPotPercent(0.5)}>50% Pot</button>
          <button disabled={!canUsePotPercent(1)} onClick={() => submitPotPercent(1)}>100% Pot</button>
          <button
            disabled={actionPending || !canRaiseTo(threeBetTarget)}
            onClick={() => submitRaise(threeBetTarget)}
          >
            3Bet
          </button>
          <label>
            Manual
            <span className="manual-raise-control">
              <input
                min={1}
                type="number"
                placeholder="Amount"
                value={manualRaiseValue}
                onChange={(event) => updateManualRaise(event.target.value)}
              />
              <button type="button" className="manual-raise-step" onClick={() => adjustManualRaise(-bigBlind)}>
                −
              </button>
              <button type="button" className="manual-raise-step" onClick={() => adjustManualRaise(bigBlind)}>
                +
              </button>
            </span>
          </label>
          <input
            className="raise-slider"
            min={0}
            max={100}
            type="range"
            value={raisePercent}
            onChange={(event) => updateRaiseByPercent(Number(event.target.value))}
          />
          <button
            className="confirm"
            disabled={actionPending || !canRaiseTo(toRaiseTarget(manualRaiseAmount))}
            onClick={() => submitRaise(toRaiseTarget(manualRaiseAmount))}
          >
            Raise
          </button>
          <button className="ghost" onClick={() => setRaiseMenuOpen(false)}>Close</button>
          </div>
        </div>
      )}
      <div className="mobile-action-bar active">
        <button disabled={actionPending} className="danger" onClick={() => onAction("fold")}>Fold</button>
        {canCheck ? (
          <button disabled={actionPending} className="green" onClick={() => onAction("check")}>Check</button>
        ) : (
          <span className="action-slot-placeholder" />
        )}
        {canCall ? (
          <button disabled={actionPending} className="gold" onClick={() => onAction("call")}>Call</button>
        ) : (
          <span className="action-slot-placeholder" />
        )}
        <button
          disabled={actionPending || raiseMenuOpen}
          className="blue"
          onClick={toggleRaiseMenu}
        >
          Raise
        </button>
      </div>
    </>
  );
}

function ActionBar({
  isMyTurn,
  canFold,
  isDealing,
  raiseAmount,
  setRaiseAmount,
  onAction
}: {
  isMyTurn: boolean;
  canFold: boolean;
  isDealing: boolean;
  raiseAmount: number;
  setRaiseAmount: (amount: number) => void;
  onAction: (action: string, amount?: number) => void;
}) {
  if (isDealing) return <div className="mobile-action-bar waiting">发牌中，请稍候</div>;
  if (!canFold) return <div className="mobile-action-bar waiting">等待入座或下一局</div>;
  if (!isMyTurn) {
    return (
      <div className="mobile-action-bar">
        <button className="danger" onClick={() => onAction("fold")}>弃牌</button>
      </div>
    );
  }
  return (
    <div className="mobile-action-bar active">
      <button className="danger" onClick={() => onAction("fold")}>弃牌</button>
      <button className="green" onClick={() => onAction("check")}>过牌</button>
      <button className="gold" onClick={() => onAction("call")}>跟注</button>
      <button className="blue" onClick={() => onAction("raise", raiseAmount)}>加注</button>
      <input min={1} type="number" value={raiseAmount} onChange={(event) => setRaiseAmount(Number(event.target.value))} />
    </div>
  );
}

function StatusPill({ status }: { status: ConnectionStatus }) {
  const online = status === "connected";
  return (
    <span className={`mobile-status ${online ? "online" : ""}`}>
      {online ? <Wifi size={13} /> : <WifiOff size={13} />}
      {translateStatus(status)}
    </span>
  );
}

function Seat({ player, state, toasts, position, label, isSelf, marker, isActing, isStackBoosting, isDiscarding, showdownReveal, showdownHighlightActive, showdownHighlightCards, onHoleCardsRef, onPlayerNodeRef }: {
  player: PlayerState | null;
  state: TableState | null;
  toasts: ActionToast[];
  position: number;
  label: string;
  isSelf: boolean;
  marker: SeatMarker;
  isActing: boolean;
  isStackBoosting: boolean;
  isDiscarding: boolean;
  showdownReveal: ShowdownRevealAnimation | null;
  showdownHighlightActive: boolean;
  showdownHighlightCards: Set<string>;
  onHoleCardsRef: (position: number, node: HTMLDivElement | null) => void;
  onPlayerNodeRef: (playerId: string | undefined, node: HTMLElement | null) => void;
}) {
  if (isSelf) return null;
  const seatActionBadge = getSeatActionBadge(state, player);
  const seatStateText = seatActionBadge?.label ?? getSeatStateText(player);
  const revealedHoleCards = showdownReveal?.holeCards ?? [];
  const shouldShowHoleCards = Boolean(
    player &&
      !isSelf &&
      (
        revealedHoleCards.length > 0 ||
        (player.hole_card_count > 0 && (player.status !== "folded" || isDiscarding))
      )
  );
  return (
    <div
      ref={(node) => onPlayerNodeRef(player?.player_id, node)}
      className={`mobile-seat mobile-seat-${position} ${player ? "occupied" : "empty"} ${isSelf ? "self" : ""} ${isActing ? "acting" : ""} ${isStackBoosting ? "stack-boosting" : ""} ${player && !player.connected ? "offline" : ""}`}
    >
      <div className="player-caption">
        <strong>{player?.display_name ?? label}</strong>
        {player && <span>{formatChips(player.stack)}</span>}
        {seatStateText && (
          <em className={seatActionBadge ? `seat-action-badge tone-${seatActionBadge.tone}` : ""}>
            {seatStateText}
          </em>
        )}
      </div>
      {shouldShowHoleCards && player && (
        <div
          ref={(node) => onHoleCardsRef(position, node)}
          className={`player-hole-cards ${isDiscarding ? "discarding" : ""} ${showdownReveal ? "revealing" : ""}`}
        >
          {(revealedHoleCards.length ? revealedHoleCards : Array.from({ length: 2 }, () => "")).map((card, index) => (
            <div
              key={`${player.player_id}-${card || "back"}-${index}`}
              className={`player-hole-card-shell ${showdownReveal && showdownHighlightActive && card ? (showdownHighlightCards.has(card) ? "showdown-hit" : "showdown-miss") : ""}`}
              style={{ "--showdown-card-delay": `${index * 110}ms` } as CSSProperties}
            >
              <CardView card={card || undefined} highlight={Boolean(showdownHighlightActive && card && showdownHighlightCards.has(card))} />
            </div>
          ))}
          {showdownReveal?.handName && (
            <strong className="player-hole-type">{formatHistoryHandName(showdownReveal.handName)}</strong>
          )}
        </div>
      )}
      {toasts.map((toast) => (
        <div key={toast.id} className={`action-toast seat-toast tone-${toast.tone}`}>
          {toast.label}
        </div>
      ))}
      {marker && <b className={`dealer-chip marker-${marker.toLowerCase()}`}>{marker}</b>}
    </div>
  );
}

/**
 * Comment.
 * Comment.
 */
function SelfPlayerCard({ player, state, toasts, marker, isActing, isStackBoosting, onPlayerNodeRef }: {
  player: PlayerState;
  state: TableState | null;
  toasts: ActionToast[];
  marker: SeatMarker;
  isActing: boolean;
  isStackBoosting: boolean;
  onPlayerNodeRef: (playerId: string | undefined, node: HTMLElement | null) => void;
}) {
  const seatActionBadge = getSeatActionBadge(state, player);
  const seatStateText = seatActionBadge?.label ?? getSeatStateText(player);
  return (
    <div
      ref={(node) => onPlayerNodeRef(player.player_id, node)}
      className={`self-player-card ${isActing ? "acting" : ""} ${isStackBoosting ? "stack-boosting" : ""} ${!player.connected ? "offline" : ""}`}
    >
      <div className="self-player-card__accent" />
      <div className="self-player-card__content">
        <strong>{player.display_name}</strong>
        <span>{formatChips(player.stack)}</span>
        {seatStateText && (
          <em className={seatActionBadge ? `seat-action-badge tone-${seatActionBadge.tone}` : ""}>
            {seatStateText}
          </em>
        )}
      </div>
      {toasts.map((toast) => (
        <div key={toast.id} className={`action-toast seat-toast self-toast tone-${toast.tone}`}>
          {toast.label}
        </div>
      ))}
      {marker && <b className={`dealer-chip marker-${marker.toLowerCase()}`}>{marker}</b>}
    </div>
  );
}

function BetBadge({ view }: { view: SeatView }) {
  if (!view.player || view.player.current_bet <= 0) return null;
  return (
    <div className={`table-bet table-bet-${view.position}`}>
      <strong>{formatChips(view.player.current_bet)}</strong>
    </div>
  );
}

function getSeatStateText(player: PlayerState | null) {
  if (!player) return "";
  if (player.leave_after_hand) return "将离桌";
  if (!player.connected) return "离线";
  if (player.status === "waiting") return "等下局";
  if (player.status === "folded") return "Fold";
  if (player.status === "all_in") return "ALL IN";
  return "";
}

function getSeatActionBadge(state: TableState | null, player: PlayerState | null): SeatActionBadge {
  if (!state || !player) return null;
  if (player.status === "folded") return { label: "Fold", tone: "danger" };
  if (player.status === "all_in") return { label: "ALL IN", tone: "cyan" };

  const currentStreetActions = (state.action_history ?? [])
    .filter((item) => item.street === state.street && item.player_id === player.player_id)
    .reverse();
  const latestAction = currentStreetActions.find((item) => item.action !== "hand_started");
  if (!latestAction) return null;

  switch (latestAction.action) {
    case "check":
      return { label: "Check", tone: "green" };
    case "call":
      return { label: "Call", tone: "gold" };
    case "raise":
      return { label: "Raise", tone: "blue" };
    case "bet":
      return { label: "Bet", tone: "blue" };
    case "fold":
      return { label: "Fold", tone: "danger" };
    default:
      return null;
  }
}

function getActionToastContent(
  action: string,
  amount: number,
  actorStatus?: PlayerState["status"]
): ActionToastContent {
  if (actorStatus === "all_in") return { label: "All In", tone: "cyan" };
  const amountText = amount > 0 ? ` ${formatChips(amount)}` : "";
  switch (action) {
    case "fold":
      return { label: "Fold", tone: "danger" };
    case "check":
      return { label: "Check", tone: "green" };
    case "call":
      return { label: `Call${amountText}`, tone: "gold" };
    case "raise":
      return { label: `Raise${amountText}`, tone: "blue" };
    case "bet":
      return { label: `Bet${amountText}`, tone: "blue" };
    default:
      return { label: action, tone: "green" };
  }
}

type ParsedCard = { rank: string; suit: string; value: number };

function getLiveHandDisplayName(holeCards: string[], boardCards: string[]) {
  const cards = [...holeCards, ...boardCards].filter(Boolean);
  if (holeCards.length < 2) return "";
  if (cards.length < 5) {
    return getCardRankValue(holeCards[0]) === getCardRankValue(holeCards[1])
      ? handNameMap.pair
      : handNameMap.high_card;
  }
  return handNameMap[evaluateBestHandName(cards)] ?? handNameMap.high_card;
}

function evaluateBestHandName(cardTexts: string[]) {
  const cards = cardTexts.map(parseCardText).filter((card): card is ParsedCard => Boolean(card));
  if (cards.length < 5) return "high_card";
  let best = { category: -1, name: "high_card" };
  for (const combo of buildCardCombinations(cards, 5)) {
    const value = evaluateFiveCardName(combo);
    if (value.category > best.category) best = value;
  }
  return best.name;
}

function evaluateFiveCardName(cards: ParsedCard[]) {
  const values = cards.map((card) => card.value).sort((left, right) => right - left);
  const counts = new Map<number, number>();
  for (const value of values) counts.set(value, (counts.get(value) ?? 0) + 1);
  const countGroups = Array.from(counts.entries()).sort(
    ([leftValue, leftCount], [rightValue, rightCount]) => rightCount - leftCount || rightValue - leftValue
  );
  const isFlush = cards.every((card) => card.suit === cards[0].suit);
  const straightHigh = getStraightHigh(values);

  if (isFlush && straightHigh) {
    return { category: straightHigh === 14 ? 9 : 8, name: straightHigh === 14 ? "royal_flush" : "straight_flush" };
  }
  if (countGroups[0]?.[1] === 4) return { category: 7, name: "four_of_a_kind" };
  if (countGroups[0]?.[1] === 3 && countGroups[1]?.[1] === 2) return { category: 6, name: "full_house" };
  if (isFlush) return { category: 5, name: "flush" };
  if (straightHigh) return { category: 4, name: "straight" };
  if (countGroups[0]?.[1] === 3) return { category: 3, name: "three_of_a_kind" };
  if (countGroups.filter(([, count]) => count === 2).length >= 2) return { category: 2, name: "two_pair" };
  if (countGroups[0]?.[1] === 2) return { category: 1, name: "pair" };
  return { category: 0, name: "high_card" };
}

function getStraightHigh(values: number[]) {
  const unique = new Set(values);
  if (unique.has(14)) unique.add(1);
  for (let high = 14; high >= 5; high -= 1) {
    if ([0, 1, 2, 3, 4].every((offset) => unique.has(high - offset))) return high;
  }
  return null;
}

function buildCardCombinations(cards: ParsedCard[], choose: number) {
  const result: ParsedCard[][] = [];
  const current: ParsedCard[] = [];
  const visit = (start: number) => {
    if (current.length === choose) {
      result.push([...current]);
      return;
    }
    for (let index = start; index < cards.length; index += 1) {
      current.push(cards[index]);
      visit(index + 1);
      current.pop();
    }
  };
  visit(0);
  return result;
}

function parseCardText(card: string): ParsedCard | null {
  if (!card) return null;
  const suit = card.at(-1) ?? "";
  const rank = card.slice(0, -1);
  return { rank, suit, value: getRankValue(rank) };
}

function getCardRankValue(card: string) {
  return getRankValue(card.slice(0, -1));
}

function getRankValue(rank: string) {
  const normalized = rank === "10" ? "T" : rank;
  const values: Record<string, number> = {
    "2": 2,
    "3": 3,
    "4": 4,
    "5": 5,
    "6": 6,
    "7": 7,
    "8": 8,
    "9": 9,
    T: 10,
    J: 11,
    Q: 12,
    K: 13,
    A: 14
  };
  return values[normalized] ?? 0;
}

function CardView({ card, highlight = false }: { card?: string; highlight?: boolean }) {
  if (!card) return <div className={`mobile-card back ${highlight ? "highlighted" : ""}`} />;
  const rawRank = card.slice(0, -1);
  const rank = rawRank === "T" ? "10" : rawRank;
  const suit = card.at(-1) ?? "";
  const red = suit === "H" || suit === "D";
  return (
    <div className={`mobile-card ${red ? "red" : "black"} ${highlight ? "highlighted" : ""}`}>
      <span>{rank}</span>
      <b>{cardSuitMap[suit] ?? suit}</b>
    </div>
  );
}

function SettlementWinnerCard({ winner, highlightCards }: { winner: SettlementWinnerInfo; highlightCards: Set<string> }) {
  return (
    <div className="mobile-result__winner">
      <div className="mobile-result__winner-head">
        <strong>{winner.display_name}</strong>
        <strong className="mobile-result__hand-name">
          {formatHistoryHandName(winner.hand_name)}
        </strong>
        <span>+{formatChips(winner.amount)}</span>
      </div>
      <div className="mobile-result__hand-row">
        <div className="mobile-result__cards">
          {winner.hole_cards.map((card) => (
            <div
              key={`${winner.awardIndex}-${winner.player_id}-hole-${card}`}
              className={getSettlementCardClassName(card, highlightCards)}
            >
              <CardView card={card} highlight={highlightCards.has(card)} />
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

function getSettlementBoard(state: TableState) {
  return state.settlement?.board?.length ? state.settlement.board : state.board;
}

function getHistorySettlementPotTotal(settlement: Settlement) {
  return settlement.awards.reduce((total, award) => total + Math.max(0, award.amount), 0);
}

function getMainPotWinnerInfosFromState(state: TableState) {
  return getMainPotWinnerInfos(state.players, state.settlement);
}

function getSidePotWinnerInfosFromState(state: TableState) {
  return getSidePotWinnerInfos(state.players, state.settlement);
}

function getMainPotWinnerInfosFromHistory(hand: HandHistoryDetail) {
  return getMainPotWinnerInfos(hand.players, hand.settlement);
}

function getSidePotWinnerInfosFromHistory(hand: HandHistoryDetail) {
  return getSidePotWinnerInfos(hand.players, hand.settlement);
}

function getShowdownRevealWinnerInfos(state: TableState) {
  const winnersById = new Map<string, SettlementWinnerInfo>();
  for (const winner of [...getMainPotWinnerInfosFromState(state), ...getSidePotWinnerInfosFromState(state)]) {
    if (!winnersById.has(winner.player_id)) winnersById.set(winner.player_id, winner);
  }
  return Array.from(winnersById.values());
}

function getAllInShowdownRevealPlayerInfos(state: TableState) {
  const winnersById = new Map(getShowdownRevealWinnerInfos(state).map((winner) => [winner.player_id, winner]));
  return state.players
    .filter((player) => ["active", "all_in"].includes(player.status))
    .map((player) => {
      const winner = winnersById.get(player.player_id);
      return {
        player_id: player.player_id,
        display_name: player.display_name,
        seat_no: player.seat_no,
        hole_cards: player.hole_cards,
        best_cards: winner?.best_cards ?? [],
        hand_name: winner?.hand_name ?? null,
        amount: winner?.amount ?? 0,
        awardIndex: winner?.awardIndex ?? -1
      };
    })
    .sort((left, right) => left.seat_no - right.seat_no || left.player_id.localeCompare(right.player_id));
}

function buildShowdownDisplayHighlights(
  board: string[],
  winners: Array<Pick<SettlementWinnerInfo, "player_id" | "hole_cards" | "best_cards" | "hand_name">>
) {
  const boardHighlights = new Set<string>();
  const byPlayer: Record<string, Set<string>> = {};

  for (const winner of winners) {
    const bestCards = new Set(winner.best_cards);
    const madeRanks = getShowdownMadeRanks(winner.hand_name, winner.best_cards);
    const shouldHighlightAllBestCards = shouldShowAllBestCards(winner.hand_name);
    const playerHighlights = new Set<string>();

    for (const card of board) {
      if (!bestCards.has(card)) continue;
      if (shouldHighlightAllBestCards || madeRanks.has(getCardRank(card))) {
        boardHighlights.add(card);
      }
    }

    const hasHoleMadeCard = winner.hole_cards.some((card) => madeRanks.has(getCardRank(card)));
    for (const card of winner.hole_cards) {
      if (!bestCards.has(card)) continue;
      if (
        shouldHighlightAllBestCards ||
        madeRanks.has(getCardRank(card)) ||
        shouldShowHoleKicker(winner.hand_name, hasHoleMadeCard)
      ) {
        playerHighlights.add(card);
      }
    }

    byPlayer[winner.player_id] = playerHighlights;
  }

  return { board: boardHighlights, byPlayer };
}

function getShowdownMadeRanks(handName: string | null, bestCards: string[]) {
  const counts = bestCards.reduce<Record<string, number>>((result, card) => {
    const rank = getCardRank(card);
    result[rank] = (result[rank] ?? 0) + 1;
    return result;
  }, {});
  const entries = Object.entries(counts);
  switch (handName) {
    case "four_of_a_kind":
      return new Set(entries.filter(([, count]) => count === 4).map(([rank]) => rank));
    case "full_house":
      return new Set(entries.filter(([, count]) => count >= 2).map(([rank]) => rank));
    case "three_of_a_kind":
      return new Set(entries.filter(([, count]) => count === 3).map(([rank]) => rank));
    case "two_pair":
    case "pair":
      return new Set(entries.filter(([, count]) => count === 2).map(([rank]) => rank));
    default:
      return new Set<string>();
  }
}

function shouldShowAllBestCards(handName: string | null) {
  return ["royal_flush", "straight_flush", "flush", "straight"].includes(handName ?? "");
}

function shouldShowHoleKicker(handName: string | null, hasHoleMadeCard: boolean) {
  if (handName === "high_card") return true;
  return !hasHoleMadeCard && ["pair", "two_pair", "three_of_a_kind", "four_of_a_kind"].includes(handName ?? "");
}

function getCardRank(card: string) {
  return card.slice(0, -1);
}

function getMainPotWinnerInfos(
  players: Array<Pick<PlayerState, "player_id" | "display_name" | "seat_no" | "hole_cards"> & Partial<Pick<PlayerState, "stack">> & {
    best_cards?: string[];
    hand_name?: string | null;
  }>,
  settlement: Settlement | null
) {
  const mainAwardEntry = getSettlementMainAwardEntry(settlement);
  if (!mainAwardEntry) return getFallbackSettlementWinnerInfos(players, settlement);
  return getAwardWinnerInfos(players, settlement, mainAwardEntry.award, mainAwardEntry.index);
}

function getSidePotWinnerInfos(
  players: Array<Pick<PlayerState, "player_id" | "display_name" | "seat_no" | "hole_cards"> & Partial<Pick<PlayerState, "stack">> & {
    best_cards?: string[];
    hand_name?: string | null;
  }>,
  settlement: Settlement | null
) {
  const mainAwardIndex = getSettlementMainAwardEntry(settlement)?.index ?? null;
  return getSettlementPayoutAwardEntries(settlement)
    .filter((entry) => entry.index !== mainAwardIndex && !entry.award.is_return)
    .flatMap((entry) => getAwardWinnerInfos(players, settlement, entry.award, entry.index));
}

function getSettlementMainAwardEntry(settlement: Settlement | null) {
  return getSettlementPayoutAwardEntries(settlement).find(({ award }) => !award.is_return) ?? null;
}

function getSettlementPayoutAwardEntries(settlement: Settlement | null) {
  return (settlement?.awards ?? [])
    .map((award, index) => ({ award, index }))
    .filter(({ award }) =>
      award.amount > 0 &&
      Object.values(award.payouts ?? {}).some((amount) => amount > 0)
    );
}

function getAwardWinnerInfos(
  players: Array<Pick<PlayerState, "player_id" | "display_name" | "seat_no" | "hole_cards"> & Partial<Pick<PlayerState, "stack">> & {
    best_cards?: string[];
    hand_name?: string | null;
  }>,
  settlement: Settlement | null,
  award: SettlementAward,
  awardIndex: number
): SettlementWinnerInfo[] {
  return Object.entries(award.payouts ?? {})
    .filter(([, amount]) => amount > 0)
    .map(([playerId, amount]) => {
      const player = players.find((item) => item.player_id === playerId);
      const settlementWinner = settlement?.winners?.find((winner) => winner.player_id === playerId);
      if (!player && !settlementWinner) return null;
      const bestCards = settlementWinner?.best_cards?.length
        ? settlementWinner.best_cards
        : player?.best_cards?.length
          ? player.best_cards
          : award.winning_cards ?? [];
      return {
        player_id: playerId,
        display_name: player?.display_name ?? settlementWinner?.display_name ?? playerId,
        seat_no: player?.seat_no ?? settlementWinner?.seat_no ?? 0,
        hole_cards: settlementWinner?.hole_cards?.length ? settlementWinner.hole_cards : player?.hole_cards ?? [],
        best_cards: bestCards,
        hand_name: settlementWinner?.hand_name ?? player?.hand_name ?? award.hand_name ?? null,
        amount,
        awardIndex
      };
    })
    .filter((item): item is SettlementWinnerInfo => Boolean(item))
    .sort((left, right) => left.seat_no - right.seat_no || left.player_id.localeCompare(right.player_id));
}

function getFallbackSettlementWinnerInfos(
  players: Array<Pick<PlayerState, "player_id" | "display_name" | "seat_no" | "hole_cards"> & {
    best_cards?: string[];
    hand_name?: string | null;
  }>,
  settlement: Settlement | null
) {
  return Object.entries(settlement?.payouts ?? {})
    .filter(([, amount]) => amount > 0)
    .map(([playerId, amount]) => {
      const player = players.find((item) => item.player_id === playerId);
      const settlementWinner = settlement?.winners?.find((winner) => winner.player_id === playerId);
      if (!player && !settlementWinner) return null;
      return {
        player_id: playerId,
        display_name: player?.display_name ?? settlementWinner?.display_name ?? playerId,
        seat_no: player?.seat_no ?? settlementWinner?.seat_no ?? 0,
        hole_cards: settlementWinner?.hole_cards?.length ? settlementWinner.hole_cards : player?.hole_cards ?? [],
        best_cards: settlementWinner?.best_cards?.length ? settlementWinner.best_cards : player?.best_cards ?? [],
        hand_name: settlementWinner?.hand_name ?? player?.hand_name ?? null,
        amount,
        awardIndex: 0
      };
    })
    .filter((item): item is SettlementWinnerInfo => Boolean(item))
    .sort((left, right) => right.amount - left.amount || left.seat_no - right.seat_no);
}

function getSettlementCardClassName(card: string, highlightCards?: Set<string>) {
  const isWinningCard = Boolean(highlightCards?.has(card));
  return `mobile-result__card-shell ${isWinningCard ? "highlighted winning-card" : "dimmed"}`;
}

function getHistoryWinnerText(hand: HandHistoryDetail) {
  const winnerNames = hand.winner_ids.map((winnerId) => hand.players.find((player) => player.player_id === winnerId)?.display_name ?? winnerId);
  return winnerNames.length ? winnerNames.join("、") : "无";
}

function getHistorySummaryWinRole(record: HandHistorySummary, currentUserId: string | null) {
  if (!currentUserId) return null;
  const mainWinnerIds = record.main_winner_ids ?? record.winner_ids ?? [];
  const sideWinnerIds = record.side_winner_ids ?? [];
  if (mainWinnerIds.includes(currentUserId)) return "main" as const;
  if (sideWinnerIds.includes(currentUserId)) return "side" as const;
  return null;
}

function getHistoryWinRoleLabel(role: "main" | "side") {
  return role === "main" ? "主池赢家" : "分池赢家";
}

function getHistoryPlayerInfo(hand: HandHistoryDetail, playerId: string) {
  const recordPlayer = hand.players.find((player) => player.player_id === playerId);
  if (!recordPlayer) return null;
  const settlementWinner = hand.settlement?.winners.find((winner) => winner.player_id === playerId);

  return {
    display_name: recordPlayer.display_name,
    hole_cards: recordPlayer.hole_cards?.length ? recordPlayer.hole_cards : settlementWinner?.hole_cards ?? [],
    best_cards: recordPlayer.best_cards?.length ? recordPlayer.best_cards : settlementWinner?.best_cards ?? [],
    hand_name: recordPlayer.hand_name ?? settlementWinner?.hand_name ?? null
  };
}

function formatHistoryCards(cards?: string[]) {
  return cards?.length ? cards.map(formatCardText).join(" ") : "未记录";
}

function formatHistoryHandName(handName?: string | null) {
  return handName ? handNameMap[handName] ?? handName : "未摊牌";
}

function isShowdownSettlement(settlement: Settlement | null) {
  return Boolean(
    settlement?.winners?.length ||
      settlement?.awards?.some((award) => award.hand_name || award.winning_cards?.length)
  );
}

function isAllInShowdownSettlement(state: TableState) {
  return Boolean(
    isShowdownSettlement(state.settlement) &&
      (
        state.players.some((player) => player.status === "all_in") ||
        state.action_history?.some((item) => item.action === "all_in")
      )
  );
}

function shouldRevealHistoryWinnerCards(hand: HandHistoryDetail) {
  return hand.end_reason === "showdown" && isShowdownSettlement(hand.settlement);
}

function formatSettlementWinnerNames(winners: SettlementWinnerInfo[]) {
  if (!winners.length) return "无";
  return winners.map((winner) => `${winner.display_name} +${formatChips(winner.amount)}`).join("；");
}

function formatSettlementWinnerCards(winners: SettlementWinnerInfo[]) {
  if (!winners.length) return "未记录";
  if (winners.length === 1) return formatHistoryCards(winners[0].hole_cards);
  return winners
    .map((winner) => `${winner.display_name} ${formatHistoryCards(winner.hole_cards)}`)
    .join("；");
}

function formatSettlementWinnerHandNames(winners: SettlementWinnerInfo[]) {
  if (!winners.length) return "未摊牌";
  if (winners.length === 1) return formatHistoryHandName(winners[0].hand_name);
  return winners
    .map((winner) => `${winner.display_name} ${formatHistoryHandName(winner.hand_name)}`)
    .join("；");
}

function translateAction(action: string) {
  const actionMap: Record<string, string> = {
    hand_started: "开局",
    fold: "弃牌",
    check: "过牌",
    call: "跟注",
    bet: "下注",
    raise: "加注"
  };
  return actionMap[action] ?? action;
}

function formatHistoryAction(action: string) {
  const actionMap: Record<string, string> = {
    hand_started: "S",
    fold: "F",
    check: "C",
    call: "C",
    bet: "B",
    raise: "R",
    all_in: "A"
  };
  return actionMap[action] ?? action;
}

function getHistoryActionTone(action: string) {
  const toneMap: Record<string, "danger" | "green" | "gold" | "blue" | "cyan" | "neutral"> = {
    fold: "danger",
    check: "green",
    call: "gold",
    bet: "blue",
    raise: "blue",
    all_in: "cyan",
    hand_started: "neutral"
  };
  return toneMap[action] ?? "neutral";
}

function translateEndReason(reason: string) {
  const reasonMap: Record<string, string> = {
    fold_win: "弃牌结束",
    showdown: "摊牌结算"
  };
  return reasonMap[reason] ?? reason;
}

function translateLedgerKind(kind: string) {
  const kindMap: Record<string, string> = {
    initial_grant: "初始入账",
    wallet_deposit: "历史入账",
    daily_checkin: "每日签到",
    invite_rebate: "邀请返利",
    admin_adjust: "后台调整",
    table_buy_in: "上桌买入",
    table_rebuy: "补码买入",
    table_cash_out: "离桌返还"
  };
  return kindMap[kind] ?? kind;
}

function translateRechargeStatus(status: ExchangeOrder["status"]) {
  return {
    pending: "待审核",
    processing: "处理中",
    completed: "审核通过",
    failed: "审核失败",
    cancelled: "已取消"
  }[status];
}

function translatePaymentChannel(value: string) {
  return {
    wechat: "微信",
    alipay: "支付宝",
    usdt: "USDT"
  }[value] ?? value;
}

function ledgerTotalForAssetDisplay(loadedCount: number, loadedRechargeCount: number, rechargeTotal: number) {
  return loadedCount - loadedRechargeCount + rechargeTotal;
}

function buildAssetLedgerItems(entries: LedgerEntry[], rechargeOrders: ExchangeOrder[] = []): AssetLedgerItem[] {
  const groups = new Map<string, LedgerEntry[]>();
  const standalone: AssetLedgerItem[] = [];
  const rechargeOrderIds = new Set(rechargeOrders.map((order) => order.order_id));
  const orderBalances = new Map<string, { balance: number; time: number }>();
  const rememberOrderBalance = (orderId: string, entry: LedgerEntry) => {
    const time = new Date(entry.created_at).getTime();
    const current = orderBalances.get(orderId);
    if (!current || time >= current.time) {
      orderBalances.set(orderId, { balance: entry.balance_after, time });
    }
  };

  for (const entry of entries) {
    // 普通充值审核成功后会额外写入 exchange_credit。
    // 该入账已经由“申请充值”记录展示，按订单号隐藏重复流水。
    if (
      entry.kind === "exchange_credit"
      && entry.note?.startsWith("recharge order ")
      && rechargeOrderIds.has(entry.note.slice("recharge order ".length).trim())
    ) {
      rememberOrderBalance(entry.note.slice("recharge order ".length).trim(), entry);
      continue;
    }
    if (
      entry.kind === "exchange_debit"
      && entry.note?.startsWith("withdraw order ")
      && rechargeOrderIds.has(entry.note.slice("withdraw order ".length).trim())
    ) {
      rememberOrderBalance(entry.note.slice("withdraw order ".length).trim(), entry);
      continue;
    }
    if (
      entry.kind === "exchange_refund"
      && entry.note?.startsWith("refund withdraw order ")
      && rechargeOrderIds.has(entry.note.slice("refund withdraw order ".length).trim())
    ) {
      rememberOrderBalance(entry.note.slice("refund withdraw order ".length).trim(), entry);
      continue;
    }
    if (!["table_buy_in", "table_rebuy", "table_cash_out"].includes(entry.kind)) {
      standalone.push({ type: "entry", entry });
      continue;
    }
    const key = entry.table_id
      ? `${entry.table_id}:${entry.hand_id ?? "open"}`
      : entry.ledger_id;
    groups.set(key, [...(groups.get(key) ?? []), entry]);
  }

  const gameItems: AssetLedgerItem[] = Array.from(groups.entries()).map(([key, group]) => {
    const sorted = group.slice().sort((left, right) => new Date(left.created_at).getTime() - new Date(right.created_at).getTime());
    const newest = sorted[sorted.length - 1];
    const buyIn = sorted
      .filter((entry) => ["table_buy_in", "table_rebuy"].includes(entry.kind))
      .reduce((total, entry) => total + entry.amount, 0);
    const cashOut = sorted
      .filter((entry) => entry.kind === "table_cash_out")
      .reduce((total, entry) => total + entry.amount, 0);
    return {
      type: "game",
      id: `game-${key}`,
      tableId: newest.table_id,
      handId: newest.hand_id,
      buyIn,
      cashOut,
      net: buyIn + cashOut,
      balanceAfter: newest.balance_after,
      createdAt: newest.created_at
    };
  });

  const rechargeItems: AssetLedgerItem[] = rechargeOrders.map((order) => ({
    type: "recharge_request",
    order,
    balanceAfter: orderBalances.get(order.order_id)?.balance ?? null
  }));

  return [...gameItems, ...standalone, ...rechargeItems].sort((left, right) => {
    const leftTime = new Date(
      left.type === "game"
        ? left.createdAt
        : left.type === "recharge_request"
          ? left.order.created_at
          : left.entry.created_at
    ).getTime();
    const rightTime = new Date(
      right.type === "game"
        ? right.createdAt
        : right.type === "recharge_request"
          ? right.order.created_at
          : right.entry.created_at
    ).getTime();
    return rightTime - leftTime;
  });
}

function matchesAssetItemFilter(item: AssetLedgerItem, filter: "all" | "recharge" | "withdraw" | "game") {
  if (filter === "all") return true;
  if (item.type === "game") return filter === "game";
  if (item.type === "recharge_request") {
    return item.order.direction === "withdraw" ? filter === "withdraw" : filter === "recharge";
  }
  const { entry } = item;
  if (filter === "recharge") {
    return ["initial_grant", "wallet_deposit", "daily_checkin", "exchange_credit"].includes(entry.kind);
  }
  if (filter === "withdraw") {
    return ["exchange_debit", "exchange_refund"].includes(entry.kind) && entry.amount < 0;
  }
  return false;
}

function translateStatus(status: ConnectionStatus) {
  const statusMap: Record<ConnectionStatus, string> = {
    idle: "未连接",
    connecting: "连接中",
    connected: "已连接",
    closed: "已关闭"
  };
  return statusMap[status];
}

function buildHistoryPath({
  limit,
  offset
}: {
  limit: number;
  offset: number;
}) {
  const params = new URLSearchParams({
    limit: String(limit),
    offset: String(offset)
  });
  return `/me/hands?${params.toString()}`;
}

function buildTableHistoryPath(tableId: string, limit = 100, offset = 0) {
  const params = new URLSearchParams({
    limit: String(limit),
    offset: String(offset)
  });
  return `/tables/${encodeURIComponent(tableId)}/hands?${params.toString()}`;
}

function getMinBuyInForBlind(blind: Pick<BlindOption, "bigBlind">) {
  return Math.max(blind.bigBlind, blind.bigBlind * 20);
}

function getMaxBuyInForBlind(blind: Pick<BlindOption, "bigBlind">) {
  return Math.max(getMinBuyInForBlind(blind), blind.bigBlind * 100);
}

function getAffordableBuyInMax(blind: Pick<BlindOption, "bigBlind">, chips: number) {
  const maxBuyIn = getMaxBuyInForBlind(blind);
  const steppedChips = Math.floor(chips / blind.bigBlind) * blind.bigBlind;
  return Math.min(maxBuyIn, steppedChips);
}

function clampBuyInForBlind(value: number, blind: Pick<BlindOption, "bigBlind">, chips: number) {
  const minBuyIn = getMinBuyInForBlind(blind);
  const maxBuyIn = getAffordableBuyInMax(blind, chips);
  if (maxBuyIn < minBuyIn) return minBuyIn;
  return Math.min(Math.max(value, minBuyIn), maxBuyIn);
}

function getTableBuyIn(state: Pick<TableState, "big_blind">) {
  return Math.max(state.big_blind, state.big_blind * 20);
}

function formatChips(value: number) {
  return new Intl.NumberFormat("en-US").format(value);
}

function formatSignedChips(value: number) {
  if (value > 0) return `+${formatChips(value)}`;
  if (value < 0) return `-${formatChips(Math.abs(value))}`;
  return formatChips(value);
}

function shortAddress(value: string) {
  if (value.length <= 14) return value;
  return `${value.slice(0, 7)}...${value.slice(-5)}`;
}

function formatBlind(smallBlind: number, bigBlind: number) {
  return `${formatChips(smallBlind)}/${formatChips(bigBlind)}`;
}

function formatDateTime(value: string | null) {
  if (!value) return "未知时间";
  return new Date(value).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" });
}

function toLocalDateInput(value: Date) {
  const year = value.getFullYear();
  const month = `${value.getMonth() + 1}`.padStart(2, "0");
  const day = `${value.getDate()}`.padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function formatCardText(card: string) {
  const rawRank = card.slice(0, -1);
  const rank = rawRank === "T" ? "10" : rawRank;
  const suit = card.at(-1) ?? "";
  return `${rank}${cardSuitMap[suit] ?? suit}`;
}
