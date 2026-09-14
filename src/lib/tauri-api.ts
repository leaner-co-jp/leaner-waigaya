import { invoke } from '@tauri-apps/api/core';
import { listen, emit } from '@tauri-apps/api/event';
import { getVersion } from '@tauri-apps/api/app';
import {
  SlackConfig, SlackConnectionResult, ConfigSaveResult, ConfigLoadResult,
  SlackMessage, ChannelListResult, ChannelActionResult, SlackChannel,
  EmojiListResult, SlackReactionEvent, DisplayLayout, PanelRect, DragStart, LayoutMode, OAuthInfo, ProfileImportResult, BrowserTabs, GroupPrompt,
  SessionStatus, AppLogEntry, MessageImagesReady
} from './types';

/** listen() の Promise を同期的な解除関数に包む（Strict Mode の二重マウントで解除漏れしないように） */
function subscribe<T>(event: string, callback: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null;
  let cancelled = false;
  listen<T>(event, (e) => callback(e.payload)).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
  return () => { cancelled = true; if (unlisten) unlisten(); };
}

/**
 * Tauri APIラッパー
 * Tauri の invoke() / listen() をラップして統一的なインターフェースを提供する
 */
export const tauriAPI = {
  // アプリ情報
  getAppVersion: (): Promise<string> => getVersion(),

  // 接続管理
  slackConnect: (config: SlackConfig): Promise<SlackConnectionResult> =>
    invoke('slack_connect', { config }),
  slackTestConnection: (config: SlackConfig): Promise<SlackConnectionResult> =>
    invoke('slack_test_connection', { config }),
  /** 「Slack でサインイン」。ブラウザで許可されるまで resolve しない（最長5分） */
  slackOAuthSignIn: (): Promise<SlackConnectionResult> =>
    invoke('slack_oauth_sign_in'),
  slackSignOut: (): Promise<SlackConnectionResult> =>
    invoke('slack_sign_out'),
  getOAuthInfo: (): Promise<OAuthInfo> =>
    invoke('get_oauth_info'),
  saveConfig: (config: SlackConfig): Promise<ConfigSaveResult> =>
    invoke('save_settings', { config }),
  loadConfig: (): Promise<ConfigLoadResult> =>
    invoke('load_settings'),

  // 配布用の設定 JSON（プロファイル）
  /** 今の設定を JSON 文字列で返す。表示設定は localStorage 側にあるので呼び出し側が渡す */
  exportProfile: (): Promise<string> => invoke('export_profile'),
  /** 貼り付けられた JSON を検証して反映する。戻り値の display はフロントが localStorage に書く */
  importProfile: (json: string): Promise<ProfileImportResult> =>
    invoke('import_profile', { json }),

  // 接続状態
  getSessionStatus: (): Promise<SessionStatus> =>
    invoke('get_session_status'),
  onSessionChanged: (callback: () => void): (() => void) =>
    subscribe<unknown>('session-changed', () => callback()),
  onSlackConnected: (callback: () => void): (() => void) =>
    subscribe<unknown>('slack-connected', () => callback()),
  onSlackDisconnected: (callback: () => void): (() => void) =>
    subscribe<unknown>('slack-disconnected', () => callback()),
  onSlackError: (callback: (message: string) => void): (() => void) =>
    subscribe<string>('slack-error', callback),
  onSlackLastEvent: (callback: (unixSeconds: number) => void): (() => void) =>
    subscribe<number>('slack-last-event', callback),

  // 設定・ログのウィンドウ
  openSettingsWindow: (): Promise<void> =>
    invoke('open_settings_window'),
  /** 設定の受け渡し（インポート / エクスポート）の小ウィンドウを開く */
  openProfileWindow: (dialog: 'import' | 'export'): Promise<void> =>
    invoke('open_profile_window', { dialog }),
  onProfileOpenDialog: (callback: (dialog: string) => void): (() => void) =>
    subscribe<string>('profile-open-dialog', callback),
  openLogWindow: (): Promise<void> =>
    invoke('open_log_window'),
  getLogs: (): Promise<AppLogEntry[]> =>
    invoke('get_logs'),
  clearLogs: (): Promise<void> =>
    invoke('clear_logs'),
  onLogAppended: (callback: (entry: AppLogEntry) => void): (() => void) =>
    subscribe<AppLogEntry>('log-appended', callback),

  // メッセージング。Rust が `add-to-text-queue` で流し、表示側の TextQueue が直接受ける。
  // 設定画面の「サンプルメッセージ」も同じイベント名で emit するので、表示側は区別しない
  addToTextQueue: (message: SlackMessage): void => {
    emit('add-to-text-queue', message);
  },
  onAddToTextQueue: (callback: (message: SlackMessage) => void): (() => void) =>
    subscribe<SlackMessage>('add-to-text-queue', callback),
  onMessageImagesReady: (callback: (payload: MessageImagesReady) => void): (() => void) =>
    subscribe<MessageImagesReady>('message-images-ready', callback),
  onSlackReaction: (callback: (event: SlackReactionEvent) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<SlackReactionEvent>('slack-reaction', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  // チャンネル管理
  slackGetChannels: (): Promise<ChannelListResult> =>
    invoke('slack_get_channels'),
  addWatchChannel: (channelId: string): Promise<ChannelActionResult> =>
    invoke('slack_add_channel', { channelId }),
  removeWatchChannel: (channelId: string): Promise<ChannelActionResult> =>
    invoke('slack_remove_channel', { channelId }),
  getChannelInfo: (channelId: string): Promise<SlackChannel> =>
    invoke('slack_get_channel_info', { channelId }),
  getWatchedChannels: (): Promise<{ ids: string[], data: { [key: string]: SlackChannel } }> =>
    invoke('slack_get_watched_channels'),
  getCurrentChannelName: (): Promise<string> =>
    invoke('get_current_channel_name'),
  onChannelUpdated: (callback: (channelName: string) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<string>('channel-updated', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },

  // ユーザー管理
  slackReloadUsers: (): Promise<{ success: boolean, count?: number, error?: string }> =>
    invoke('slack_reload_users'),
  slackGetUsersCount: (): Promise<{ success: boolean, count: number, error?: string }> =>
    invoke('get_users_count'),
  onUserDataUpdated: (callback: (count: number) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<number>('user-data-updated', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  // 絵文字管理
  getCustomEmojis: (): Promise<EmojiListResult> =>
    invoke('slack_get_custom_emojis'),
  saveEmojisData: (emojis: any): Promise<{ success: boolean; error?: string }> =>
    invoke('save_emojis_data', { emojisData: emojis }),
  onCustomEmojisData: (callback: (emojis: any) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<any>('custom-emojis-data', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },

  getEmojisLastUpdated: (): Promise<number | null> =>
    invoke('get_emojis_last_updated'),

  // ローカルデータ管理
  setLocalUsersData: (): Promise<{ success: boolean; data?: any; error?: string }> =>
    invoke('set_local_users_data'),
  setLocalEmojisData: (): Promise<{ success: boolean; data?: any; error?: string }> =>
    invoke('set_local_emojis_data'),

  // 表示ウィンドウ（ブラウザ・レイアウト）
  getDisplayLayout: (): Promise<DisplayLayout> =>
    invoke('get_display_layout'),
  // 文字の大きさの倍率。Rust が保存してブラウザのズームに当て、zoom-changed で各 webview に配る
  getZoom: (): Promise<number> => invoke('get_zoom'),
  stepZoom: (direction: 'in' | 'out' | 'reset'): Promise<number> =>
    invoke('step_zoom', { direction }),
  onZoomChanged: (callback: (zoom: number) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<number>('zoom-changed', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  setLayoutMode: (mode: LayoutMode): Promise<void> =>
    invoke('set_layout_mode', { mode }),
  onLayoutChanged: (callback: (mode: LayoutMode) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<LayoutMode>('layout-changed', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  getBrowserUrl: (): Promise<string> =>
    invoke('get_browser_url'),
  setBrowserUrl: (url: string): Promise<string> =>
    invoke('set_browser_url', { url }),
  browserHistory: (action: 'back' | 'forward' | 'reload'): Promise<void> =>
    invoke('browser_history', { action }),
  // ブラウザのタブ
  getBrowserTabs: (): Promise<BrowserTabs> =>
    invoke('get_browser_tabs'),
  selectBrowserTab: (index: number): Promise<void> =>
    invoke('select_browser_tab', { index }),
  addBrowserTab: (url?: string): Promise<void> =>
    invoke('add_browser_tab', { url: url ?? null }),
  /** 固定タブは閉じられない（Rust 側で弾く） */
  closeBrowserTab: (index: number): Promise<void> =>
    invoke('close_browser_tab', { index }),
  /** 固定すると固定タブ群の末尾へ、解除すると普通のタブ群の先頭へ動く */
  pinBrowserTab: (index: number, pinned: boolean): Promise<void> =>
    invoke('pin_browser_tab', { index, pinned }),
  /** 空にすればページの <title> に戻る */
  renameBrowserTab: (index: number, title: string): Promise<void> =>
    invoke('rename_browser_tab', { index, title }),
  /** 固定タブ群と普通のタブ群をまたぐ移動は Rust 側で弾く */
  moveBrowserTab: (from: number, to: number): Promise<void> =>
    invoke('move_browser_tab', { from, to }),
  /** タブのコンテキストメニュー（ネイティブ）をバー内の座標に開く */
  popupTabMenu: (index: number, x: number, y: number): Promise<void> =>
    invoke('popup_tab_menu', { index, x, y }),
  // タブグループ
  /** グループを切り替える。null で「グループ化されていないタブ」 */
  selectTabGroup: (group: string | null): Promise<void> =>
    invoke('select_tab_group', { group }),
  /** 新しいグループ。fromVisible なら今見せているタブを丸ごと入れる。tab を渡すとそのタブだけを入れる */
  createTabGroup: (name: string, fromVisible: boolean, tab: number | null = null): Promise<void> =>
    invoke('create_tab_group', { name, fromVisible, tab }),
  renameTabGroup: (group: string, name: string): Promise<void> =>
    invoke('rename_tab_group', { group, name }),
  /** グループ切替メニュー（ネイティブ）をバー内の座標に開く */
  popupGroupMenu: (x: number, y: number): Promise<void> =>
    invoke('popup_group_menu', { x, y }),
  /** メニューからのグループ名の入力依頼。入力欄はバー側が出す */
  onBrowserGroupPrompt: (callback: (prompt: GroupPrompt) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<GroupPrompt>('browser-group-prompt', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  /** メニューの「名前を変更…」。payload はタブの番号で、入力欄はバー側が出す */
  onBrowserTabRename: (callback: (index: number) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<number>('browser-tab-rename', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  /** メニュー「表示 > URL を開く…」（⌘L）。バーが URL 欄を出す */
  onBrowserOpenUrl: (callback: () => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen('browser-open-url', () => {
      callback();
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  getFavicon: (url: string): Promise<string | null> =>
    invoke('get_favicon', { url }),
  onBrowserTabsChanged: (callback: (tabs: BrowserTabs) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<BrowserTabs>('browser-tabs-changed', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  onBrowserUrlChanged: (callback: (url: string) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<string>('browser-url-changed', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  /** ウィンドウのカーソルを差し替える（CSS の cursor が効かない webview のため） */
  setCursor: (icon: 'default' | 'colresize' | 'nwseresize' | 'move'): Promise<void> =>
    invoke('set_cursor', { icon }),
  // ドラッグ（パネルの移動・リサイズ、境目の移動）。mousedown はつかんだ側、以降の追跡は drag-surface 側
  beginDrag: (mode: DragStart['mode'], offsetX: number, offsetY: number): Promise<void> =>
    invoke('begin_drag', { mode, offsetX, offsetY }),
  previewDrag: (panel?: PanelRect, splitRatio?: number): Promise<void> =>
    invoke('preview_drag', { panel: panel ?? null, splitRatio: splitRatio ?? null }),
  endDrag: (panel?: PanelRect, splitRatio?: number): Promise<void> =>
    invoke('end_drag', { panel: panel ?? null, splitRatio: splitRatio ?? null }),
  onDragStart: (callback: (info: DragStart) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<DragStart>('drag-start', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
};
