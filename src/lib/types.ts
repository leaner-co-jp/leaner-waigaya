export interface SlackConfig {
  /** OAuth（Slack でサインイン）で取得したユーザートークン */
  userToken?: string;
  refreshToken?: string;
  tokenExpiresAt?: number | null;
  authedUserId?: string;
  teamName?: string;
  channels?: string[];                    // 監視チャンネルID一覧
  watchedChannelData?: { [key: string]: SlackChannel }; // チャンネル詳細情報
  /** Slack アプリの Client ID。空ならビルド埋め込みの値を使う */
  clientId?: string;
}

export interface OAuthInfo {
  clientIdConfigured: boolean;
  /** Client ID の出どころ。config: 設定 JSON / build: ビルド埋め込み / none: 無し */
  clientIdSource: 'config' | 'build' | 'none';
  redirectUrls: string[];
  userScopes: string;
}

/** 接続まわりの今の状態。変化は `session-changed` イベントで知らされる */
export interface SessionStatus {
  signedIn: boolean;
  connected: boolean;
  clientIdConfigured: boolean;
  channelCount: number;
  teamName: string;
  /** 切れた理由（トークン失効など）。繋がっているか未サインインなら null */
  lastError: string | null;
}

/** Rust 側に溜めているアプリ内ログの1件 */
export interface AppLogEntry {
  id: number;
  /** UNIX ミリ秒 */
  at: number;
  level: 'info' | 'warn' | 'error';
  category: string;
  message: string;
}

/**
 * ブラウザのタブ。配列は常に「固定タブ…, 普通のタブ…」の順。
 * 固定タブは再起動しても残り配布用 JSON にも入る。普通のタブはセッション限り
 */
export interface BrowserTab {
  /** そのタブで最後に開いていた URL */
  url: string;
  /** ページ自身の <title>。Rust が追従して入れる */
  documentTitle?: string;
  pinned: boolean;
  /** 固定した時点の URL（固定タブだけ）。次回起動と配布用 JSON はこれを使う */
  pinnedUrl?: string | null;
  /** 人が付けた名前。空なら documentTitle、それも無ければホスト名を出す */
  title?: string;
  /** 属するタブグループの id。無ければ「グループ化されていないタブ」 */
  group?: string | null;
}

/** タブグループ。バーはどれか1つのグループのタブだけを見せる */
export interface TabGroup {
  id: string;
  name: string;
  /** このグループで最後に開いていたタブの URL */
  lastUrl?: string | null;
}

/** メニュー（Rust）からバーに名前の入力欄を出してもらう合図 */
export interface GroupPrompt {
  kind: 'new' | 'new-from-visible' | 'new-for-tab' | 'rename';
  tab?: number;
  group?: string;
}

/** 配布用 JSON に入れる固定タブ */
export interface PinnedTab {
  title: string;
  /** タブグループの名前。空ならグループ無し */
  group?: string;
  url: string;
}

/** ブラウザのタブ一覧と開いているタブの番号 */
export interface BrowserTabs {
  /** 全グループぶん。バーは group === activeGroup のものだけ描く（番号は全体の中の番号） */
  tabs: BrowserTab[];
  active: number;
  groups: TabGroup[];
  /** 見せているグループの id。null なら「グループ化されていないタブ」 */
  activeGroup: string | null;
}

/** 配布用の設定 JSON。人に渡してよい項目だけ（トークンや端末ごとの状態は含めない） */
export interface WaigayaProfile {
  version: number;
  slackClientId: string;
  channels: string[];
  pinnedTabs: PinnedTab[];
  layoutMode?: LayoutMode | null;
  display?: Record<string, unknown> | null;
}

export interface ProfileImportResult {
  success: boolean;
  error?: string;
  /** 適用した内容の要約（ログ表示用） */
  applied: string[];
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
  tabs: BrowserTab[];
  activeTab: number;
  groups: TabGroup[];
  activeGroup?: string | null;
  panel: PanelRect;
  layoutMode: LayoutMode;
  splitRatio: number;   // 左ペインの幅の割合（0.1〜0.9）
  zoom: number;         // 文字の大きさの倍率（1.0 が等倍）。ブラウザのズームと Slack 表示に共通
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
