import { invoke } from '@tauri-apps/api/core';
import { listen, emit } from '@tauri-apps/api/event';
import { getVersion } from '@tauri-apps/api/app';
import {
  SlackConfig, SlackConnectionResult, ConfigSaveResult, ConfigLoadResult,
  SlackMessage, ChannelListResult, ChannelActionResult, SlackChannel,
  EmojiListResult, SlackReactionEvent, DisplayMessageImagesUpdate, DisplayLayout, PanelRect, DragStart, LayoutMode, OAuthInfo, ProfileImportResult, BrowserTabs
} from './types';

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
  exportProfile: (display: Record<string, unknown> | null): Promise<string> =>
    invoke('export_profile', { display }),
  /** 貼り付けられた JSON を検証して反映する。戻り値の display はフロントが localStorage に書く */
  importProfile: (json: string): Promise<ProfileImportResult> =>
    invoke('import_profile', { json }),

  // メッセージング
  displaySlackMessage: (message: SlackMessage): void => {
    emit('display-slack-message', message);
  },
  displayMessageImagesUpdate: (update: DisplayMessageImagesUpdate): void => {
    emit('display-message-images-update', update);
  },
  onDisplaySlackMessage: (callback: (message: SlackMessage) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<SlackMessage>('display-slack-message', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  onDisplayMessageImagesUpdate: (callback: (update: DisplayMessageImagesUpdate) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<DisplayMessageImagesUpdate>('display-message-images-update', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
  onAddToTextQueue: (callback: (message: SlackMessage) => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen<SlackMessage>('add-to-text-queue', (event) => {
      callback(event.payload);
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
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
  closeBrowserTab: (index: number): Promise<void> =>
    invoke('close_browser_tab', { index }),
  renameBrowserTab: (index: number, title: string): Promise<void> =>
    invoke('rename_browser_tab', { index, title }),
  /** タブの URL のオリジンの favicon を data URL で。無ければ null */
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

  // 表示設定
  displaySettingsUpdate: (_settings: any): void => {
    emit('display-settings-update', {});
  },
  onDisplaySettingsUpdate: (callback: () => void): (() => void) => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    listen('display-settings-update', () => {
      callback();
    }).then(fn => { if (cancelled) { fn(); } else { unlisten = fn; } });
    return () => { cancelled = true; if (unlisten) unlisten(); };
  },
};
