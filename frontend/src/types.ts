export type Street = "preflop" | "flop" | "turn" | "river" | "showdown";

export type PlayerStatus = "waiting" | "active" | "folded" | "all_in" | "out";

export type PlayerState = {
  player_id: string;
  display_name: string;
  seat_no: number;
  stack: number;
  stack_display?: string;
  status: PlayerStatus;
  connected: boolean;
  current_bet: number;
  current_bet_display?: string;
  total_committed: number;
  total_committed_display?: string;
  acted_this_round: boolean;
  leave_after_hand?: boolean;
  time_bank_remaining?: number;
  hole_card_count: number;
  hole_cards: string[];
};

export type PotState = {
  amount: number;
  amount_display?: string;
  eligible_player_ids: string[];
  is_return: boolean;
  return_to_player_id: string | null;
};

export type Settlement = {
  board: string[];
  awards: Array<{
    amount: number;
    amount_display?: string;
    winner_ids: string[];
    payouts: Record<string, number>;
    payouts_display?: Record<string, string>;
    hand_name: string | null;
    winning_cards: string[];
    is_return: boolean;
    rake_amount?: number;
    rake_amount_display?: string;
    distributable_amount?: number;
    distributable_amount_display?: string;
  }>;
  payouts: Record<string, number>;
  payouts_display?: Record<string, string>;
  total_rake: number;
  total_rake_display?: string;
  winners: Array<{
    player_id: string;
    display_name: string;
    seat_no: number;
    hole_cards: string[];
    best_cards: string[];
    hand_name: string;
  }>;
};

export type ActionHistoryItem = {
  hand_id: string | null;
  player_id: string | null;
  display_name: string | null;
  action: string;
  amount: number;
  amount_display?: string;
  street: Street;
  next_to_act: number | null;
  hand_complete: boolean;
  is_timeout: boolean;
  created_at: string;
};

export type HandPlayerRecord = {
  player_id: string;
  display_name: string;
  seat_no: number;
  starting_stack: number;
  starting_stack_display?: string;
  ending_stack: number;
  ending_stack_display?: string;
  total_committed: number;
  total_committed_display?: string;
  status: PlayerStatus;
  connected: boolean;
  hole_cards: string[];
  best_cards: string[];
  hand_name: string | null;
};

export type HandHistorySummary = {
  hand_id: string;
  table_id: string;
  started_at: string | null;
  ended_at: string | null;
  end_reason: string;
  small_blind: number;
  small_blind_display?: string;
  big_blind: number;
  big_blind_display?: string;
  button_seat: number | null;
  winner_ids: string[];
  main_winner_ids?: string[];
  side_winner_ids?: string[];
};

export type HandHistoryDetail = HandHistorySummary & {
  board: string[];
  players: HandPlayerRecord[];
  actions: ActionHistoryItem[];
  settlement: Settlement | null;
};

export type HandHistoryListResponse = {
  hands: HandHistorySummary[];
  total: number;
  limit: number;
  offset: number;
  next_offset: number | null;
  has_more: boolean;
};

export type LedgerEntry = {
  ledger_id: string;
  user_id: string;
  kind: string;
  amount: number;
  amount_display?: string;
  balance_after: number;
  balance_after_display?: string;
  table_id: string | null;
  hand_id: string | null;
  note: string | null;
  created_at: string;
};

export type LedgerListResponse = {
  entries: LedgerEntry[];
  total: number;
  limit: number;
  offset: number;
  next_offset: number | null;
  has_more: boolean;
};

export type WalletSummary = {
  initial_grant: number;
  initial_grant_display?: string;
  daily_checkin: number;
  daily_checkin_display?: string;
  table_buy_in: number;
  table_buy_in_display?: string;
  table_rebuy: number;
  table_rebuy_display?: string;
  table_cash_out: number;
  table_cash_out_display?: string;
  table_spend: number;
  table_spend_display?: string;
  table_net: number;
  table_net_display?: string;
};

export type WalletSummaryResponse = {
  user: AuthUser;
  summary: WalletSummary;
  checked_in_today?: boolean;
};

export type ExchangeOrder = {
  order_id: string;
  user_id: string;
  direction: "points_to_odin" | "odin_to_points" | "recharge" | "withdraw";
  username?: string | null;
  nickname?: string | null;
  wallet_address: string;
  points_amount: number;
  points_amount_display?: string;
  token_amount: string;
  points_per_token: number;
  token_ticker: string;
  status: "pending" | "processing" | "completed" | "failed" | "cancelled";
  tx_id: string | null;
  failure_reason?: string | null;
  payment_note?: string | null;
  coupon_code?: string | null;
  coupon_redeem_points?: number | null;
  payment_images?: string[];
  created_at: string;
  updated_at?: string;
};

export type AdminExchangeListResponse = {
  orders: ExchangeOrder[];
  total: number;
  limit: number;
  offset: number;
  next_offset: number | null;
  has_more: boolean;
};

export type AdminExchangeUpdateResponse = {
  order: ExchangeOrder;
  refunded: boolean;
};

export type ExchangeSettings = {
  points_per_token: number;
  daily_points_limit: number;
  external_site_url: string;
  token_ticker: string;
};

export type RakeSettings = {
  tier: "beginner" | "advanced" | "expert";
  enabled: boolean;
  rate_bps: number;
  min_amount: number;
  max_amount: number;
};

export type RakeStats = {
  total_rake: number;
  today_rake: number;
  hand_count: number;
  entries: Array<{
    table_id: string;
    hand_id: string;
    pot_type: string;
    pot_amount: number;
    rake_amount: number;
    distributable_amount: number;
    created_at: string;
  }>;
};

export type AdminAuditLog = {
  audit_id: string;
  admin_subject: string;
  action: string;
  target: string;
  before_value: Record<string, unknown> | null;
  after_value: Record<string, unknown> | null;
  success: boolean;
  error_message: string | null;
  created_at: string;
};

export type AdminUserListResponse = {
  users: AuthUser[];
  total: number;
  playing_users: number;
  limit: number;
  offset: number;
  next_offset: number | null;
  has_more: boolean;
};

export type AdminStatsResponse = {
  total: number;
  playing_users: number;
};

export type AdminUserLedgerResponse = LedgerListResponse & {
  credit_total: number;
  debit_total: number;
};

export type SupportConversation = {
  conversation_id: string;
  user_id: string;
  username?: string;
  nickname?: string;
  chips?: number;
  status: "open" | "pending" | "resolved" | "closed";
  assigned_admin_id?: string | null;
  unread_user_count: number;
  unread_admin_count: number;
  last_message_at: string | null;
  created_at: string;
  updated_at: string;
};

export type SupportMessage = {
  message_id: string;
  conversation_id: string;
  sender_type: "user" | "admin" | "ai" | "system";  // 系统通知独立显示，不冒充人工或AI回复。
  sender_id: string;
  content: string;
  client_message_id?: string | null;
  created_at: string;
};

export type AdminAdjustResponse = {
  user: AuthUser;
  ledger_entry: LedgerEntry;
};

export type AuthUser = {
  user_id: string;
  username: string;
  nickname: string;
  avatar_url: string;
  chips: number;
  chips_display?: string;
  wallet_address?: string | null;
  wallet_provider?: string | null;
  invite_code?: string | null;
  created_at?: string;
};

export type LobbyTable = {
  table_id: string;
  hand_active: boolean;
  street: Street;
  players: number;
  max_players: number;
  small_blind: number;
  small_blind_display?: string;
  big_blind: number;
  big_blind_display?: string;
  empty_seats: number;
  connected_players: string[];
};

export type TableState = {
  table_id: string;
  hand_id: string | null;
  hand_started_at?: string | null;
  hand_ended_at?: string | null;
  hand_active: boolean;
  pending_initial_hand_start_at?: number | null;
  pending_restart_hand_start_at?: number | null;
  button_seat: number | null;
  acting_seat: number | null;
  current_bet: number;
  current_bet_display?: string;
  min_raise: number;
  min_raise_display?: string;
  small_blind: number;
  small_blind_display?: string;
  big_blind: number;
  big_blind_display?: string;
  street: Street;
  board: string[];
  deck_remaining: number;
  players: PlayerState[];
  pots: PotState[];
  pot_amount: number;
  pot_amount_display?: string;
  settled_pot_amount: number;
  settled_pot_amount_display?: string;
  action_timeout_seconds?: number;
  action_base_timeout_seconds?: number;
  action_start_at?: number | null;
  action_deadline_at?: number | null;
  server_now?: number | null;
  action_history?: ActionHistoryItem[];
  last_action: Record<string, unknown> | null;
  settlement: Settlement | null;
};

export type ServerMessage =
  | {
      type: "table_joined";
      table_id: string;
      player_id: string;
      display_name: string;
      account?: AuthUser;
      state: TableState;
    }
  | {
      type: "action_applied";
      table_id: string;
      result: {
        action: string;
        amount: number;
        actor: string;
        actor_display_name?: string;
        street: Street;
        next_to_act: number | null;
        hand_complete: boolean;
        is_timeout: boolean;
      };
      state: TableState;
    }
  | {
      type: "presence_update";
      table_id: string;
      player_id: string;
      display_name?: string;
      connected: boolean;
      state: TableState;
    }
  | {
      type: "player_left";
      table_id: string;
      player_id: string;
      display_name?: string;
      state: TableState;
    }
  | {
      type: "state_sync";
      table_id: string;
      player_id: string;
      display_name?: string;
      state: TableState;
    }
  | {
      type: "hand_started";
      table_id: string;
      state: TableState;
    }
  | {
      type: "rebuy_succeeded";
      table_id: string;
      player_id: string;
      buy_in: number;
      account: AuthUser;
      state: TableState;
    }
  | {
      type: "rebuy_failed";
      table_id: string;
      player_id: string;
      message: string;
      account?: AuthUser;
    }
  | {
      type: "error";
      table_id: string;
      message: string;
    };
