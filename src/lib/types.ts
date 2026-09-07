export interface SlackConfig {
  /** OAuth（Slack でサインイン）で取得したユーザートークン */
  userToken?: string;
  refreshToken?: string;
  tokenExpiresAt?: number | null;
  authedUserId?: string;
  teamName?: string;
  channels?: string[];                    // 監視チャンネルID一覧
  watchedChannelData?: { [key: string]: SlackChannel }; // チャンネル詳細情報
}

export interface OAuthInfo {
  clientIdConfigured: boolean;
  redirectUrls: string[];
  userScopes: string;
}

export interface SlackConnectionResult {
  success: boolean;
  error?: string;
}

export interface ConfigSaveResult {
  success: boolean;
  error?: string;
}

export interface ConfigLoadResult {
  success: boolean;
  config: SlackConfig | null;
  error?: string;
}

export interface ImageData {
  dataUrl: string;
  name?: string;
}

export interface SlackMessage {
  text: string;
  user: string;
  userIcon: string;
  channel?: string;
  timestamp?: string;
  _queueAction?: 'addToQueue'; // TextQueue操作用の内部フラグ
  threadTs?: string;
  replyToUser?: string;
  replyToText?: string;
  images?: ImageData[];
  /** 画像を非同期取得中。テキストが空でもキューから捨てないための印（Rust が付ける） */
  hasPendingImages?: boolean;
}

export interface MessageImagesReady {
  channel: string;
  timestamp: string;
  images: ImageData[];
}

export interface DisplayMessageImagesUpdate {
  channel: string;
  timestamp: string;
  images: ImageData[];
}

export interface SlackChannel {
  id: string;
  name: string;
  is_private?: boolean;
  is_member?: boolean;
}

export interface ChannelListResult {
  success: boolean;
  channels?: SlackChannel[];
  error?: string;
}

export interface ChannelActionResult {
  success: boolean;
  error?: string;
  message?: string;
}

export interface CustomEmoji {
  name: string;
  url: string;
}

export interface EmojiListResult {
  success: boolean;
  emojis?: CustomEmoji[];
  error?: string;
}

export interface ReactionData {
  name: string;
  count: number;
  users: string[];
}

export interface SlackReactionEvent {
  action: string;
  reaction: string;
  user: string;
  channel: string;
  message_ts: string;
}

// Tauri API型定義
export interface TauriAPI {
  // 接続管理
  slackConnect: (config: SlackConfig) => Promise<SlackConnectionResult>;
  slackTestConnection: (config: SlackConfig) => Promise<SlackConnectionResult>;
  saveConfig: (config: SlackConfig) => Promise<ConfigSaveResult>;
  loadConfig: () => Promise<ConfigLoadResult>;

  // メッセージング
  displaySlackMessage: (message: SlackMessage) => void;
  onDisplaySlackMessage: (callback: (message: SlackMessage) => void) => () => void;
  onAddToTextQueue: (callback: (message: SlackMessage) => void) => () => void;
  onSlackReaction: (callback: (event: SlackReactionEvent) => void) => () => void;
  // チャンネル管理
  slackGetChannels: () => Promise<ChannelListResult>;
  addWatchChannel: (channelId: string) => Promise<ChannelActionResult>;
  removeWatchChannel: (channelId: string) => Promise<ChannelActionResult>;
  getChannelInfo: (channelId: string) => Promise<SlackChannel>;
  getWatchedChannels: () => Promise<{ ids: string[], data: { [key: string]: SlackChannel } }>;
  getCurrentChannelName: () => Promise<string>;
  onChannelUpdated: (callback: (channelName: string) => void) => () => void;

  // ユーザー管理
  slackReloadUsers: () => Promise<{ success: boolean, count?: number, error?: string }>;
  slackGetUsersCount: () => Promise<{ success: boolean, count: number, error?: string }>;
  onUserDataUpdated: (callback: (count: number) => void) => () => void;

  // 絵文字管理
  getCustomEmojis: () => Promise<EmojiListResult>;
  saveEmojisData: (emojis: any) => Promise<{ success: boolean; error?: string }>;
  onCustomEmojisData: (callback: (emojis: any) => void) => () => void;
  getEmojisLastUpdated: () => Promise<number | null>;

  // ローカルデータ管理
  setLocalUsersData: () => Promise<{ success: boolean; data?: any; error?: string }>;
  setLocalEmojisData: () => Promise<{ success: boolean; data?: any; error?: string }>;

  // 表示設定
  displaySettingsUpdate: (settings: any) => void;
  onDisplaySettingsUpdate: (callback: () => void) => () => void;
}

/** ブラウザの上に浮かせる Slack 表示パネルの位置とサイズ（ウィンドウ内の論理px） */
export interface PanelRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** 表示ウィンドウのレイアウト。float: ブラウザの上にパネルを浮かせる / split: 左右に並べる */
export type LayoutMode = 'float' | 'split';

/** 表示ウィンドウの保存状態（Rust の WindowState に対応） */
export interface DisplayLayout {
  width: number;
  height: number;
  browserUrl: string;
  panel: PanelRect;
  layoutMode: LayoutMode;
  splitRatio: number;   // 左ペインの幅の割合（0.1〜0.9）
}

/** ドラッグ開始情報（Rust → drag-surface） */
export interface DragStart {
  mode: 'move' | 'resize' | 'split';
  offsetX: number;   // パネル左上を基準にした、つかんだ位置（move / resize）
  offsetY: number;
  panel: PanelRect;
  splitRatio: number;
  windowWidth: number;
  windowHeight: number;
}
