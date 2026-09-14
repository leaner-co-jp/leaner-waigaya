# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## プロジェクト概要

Leaner Waigaya - Slackの特定チャンネルの会話をデスクトップに透過表示するデスクトップアクセサリ。Tauri v2（Rust）+ React 19 + TypeScript + Vite + Tailwind CSS構成。

## 開発コマンド

```bash
npm run dev            # フロントエンドのみ起動（Tauriなし、UI確認用）
npm run tauri:dev      # 開発モード起動（フロントエンド + Rustバックエンド）
npm run tauri:build    # 本番ビルド
npm run type:check     # TypeScript型チェック
cd src-tauri && cargo check  # Rustのコンパイルエラーだけ素早く確認（full buildより速い）
```

前提条件: Node.js v20以上、Rust最新stable、Tauri v2の前提条件

## Slack セットアップ

利用者は設定ウィンドウ（表示パネルの歯車、またはメニューの「設定...」）の「Slack でサインイン」でブラウザ許可するだけ。管理者側の Slack アプリ準備（PKCE 有効化、Redirect URLs、User Token Scopes、Client ID の渡し方）は README の「Slack アプリの準備」を参照。Client ID は動かす側の固有情報なのでコードには書かない。渡し方は2つあり、`SlackConfig::client_id`（設定 JSON で入る）が優先、空ならビルド埋め込み（リポジトリ直下の `.env`（git 管理外、雛形は `.env.example`）の `WAIGAYA_SLACK_CLIENT_ID` を `src-tauri/build.rs` がコンパイル時環境変数に流し、`oauth.rs` の `option_env!` で拾う。シェルの環境変数が既にあればそちらが優先。CI はリポジトリ変数で渡す）。解決は `oauth::resolve_client_id` に集約されていて、サインイン・リフレッシュ・`get_oauth_info` は全部ここを通す。

### 設定 JSON（プロファイル）

`commands/profile.rs` の `WaigayaProfile` が配布用の型。Client ID・監視チャンネル ID・ブラウザの固定タブ（`pinnedTabs: [{title, url, group}]`。`group` はタブグループの名前で、id は端末ごとなので入れない。旧名 `bookmarks` / `pages` も alias で読む）・レイアウト・表示設定をまとめて持つ。`import_profile` が検証してから各保存先に振り分ける（Client ID とチャンネルは `slack-config.json`、pinnedTabs と layoutMode は `window-state.json`）。表示設定は文字の大きさの倍率 `display.zoom` だけで、`window-state.json` の `zoom` に入る（`display_window::apply_zoom`）。旧形式の `display.fontSize`（px）は 17px を等倍として倍率に読み替える。インポートとエクスポートの入口はアドレスバー右端のボタンとアプリメニュー（「設定をインポート...」「設定をエクスポート...」）で、どちらも `open_profile_window(dialog)` で専用の小ウィンドウ（`profile.html` → `ProfileApp.tsx`、ラベル `profile`）を開いてダイアログを出す（新規は `profile.html#import` / `#export` のハッシュ、既に開いていれば `profile-open-dialog` イベントで切り替え）。設定ウィンドウの中には置かない。ダイアログの「閉じる」とインポート成功はウィンドウを閉じる。`export_profile` は逆向きで、トークンやパネル位置のような端末ごとの状態は入れない。ローカルの保存ファイルをそのまま配る形にはしないこと。チャンネルは ID だけ受けて、名前は `fill_channel_names` がトークンのあるとき（import 時とサインイン直後）に埋める。`pinnedTabs` のインポートは今の固定タブを丸ごと置き替えて先頭を開くだけで、普通のタブは閉じない（`replace_pinned_tabs`。`group` は同名のグループがあればそれに入れ、無ければ作る）。エクスポートに入るのも固定タブだけ。

Socket Mode（Bot Token + App Token）経路は撤去済み。Slack との接続はユーザートークンでのポーリングだけ。

## アーキテクチャ

### マルチウィンドウ構成

常駐するのは display ウィンドウだけ。`tauri.conf.json` の `windows` は空で、コントロールウィンドウは撤去済み（v1.6 で分解）。以前 control が背負っていた仕事は3つに分かれた。**起動時の自動接続**（設定読込 → 接続テスト → 接続 → キャッシュ読込 → ユーザー取得 → 絵文字の鮮度確認）は `startup.rs` が Rust 側で走らせる。**メッセージの中継**（`TextQueue`）は display-view が直接持つ。**ログの保持**は `app_log.rs` のリングバッファ（300件）に移った。display ウィンドウを閉じるとアプリごと終了する（`CloseRequested` → `exit`）。

- **settingsウィンドウ** (`settings.html` → `src/settings-renderer.ts` → `SettingsApp.tsx`): Slack接続管理、チャンネル選択、絵文字管理。表示設定の UI は無い（文字の大きさはメニュー「表示」で変える。下記）。`aux_windows.rs` の `open_settings_window` で開く普通の `WebviewWindow`（1つだけ。既にあれば前に出す）。開き口は表示パネル見出しの歯車とメニュー「設定...」（Cmd+,）。接続の生死は `get_session_status` で取り、`session-changed` / `slack-connected` / `slack-disconnected` / `slack-error` を合図に取り直す
- **logウィンドウ** (`log.html` → `src/log-renderer.ts` → `LogApp.tsx`): メニュー「ウィンドウ > ログを表示」（Cmd+Shift+L）か設定画面の「ログを表示」で開く。開いたときに `get_logs` で履歴を取り、以降は `log-appended` で追いかける
- **アプリメニュー**は `aux_windows::build_menu`。自前メニューにすると既定の「終了」と編集メニューが消えるので `PredefinedMenuItem` で入れ直している（編集メニューが無いと設定画面で Cmd+C / Cmd+V が効かない）。ブラウザの操作は「表示」にも置いてある: 戻る / 進む / 再読み込み（⌘[ / ⌘] / ⌘R。戻る / 進むはアドレスバー左端にもボタンがある）と「URL を開く...」（⌘L。`browser-open-url` をバーに emit してバーが URL 欄を出す）、文字の大きさ（⌘+ / ⌘− / ⌘0）。アプリメニューに「設定をインポート...」「設定をエクスポート...」
- **displayウィンドウ**: `tauri.conf.json` には書かず、`src-tauri/src/display_window.rs` が起動時に `Window` を作って4つの子 webview を載せる（Tauri の `unstable` feature が必要。設定ファイル由来の `WebviewWindow` には子を追加できない）。枠なし。ウィンドウ本体は不透明で、透過は上に重ねる子 webview（display-view / drag-surface）だけ。ブラウザを組み込んでからは普通のウィンドウとして重なるので最前面固定はしていない。レイアウトは2種類あり、アドレスバーのボタンで切り替える（`set_layout_mode` → `layout-changed` イベント）。**float**: ブラウザを全面に敷いて Slack 表示パネルを浮かせる。**split**: 左にブラウザ、右に Slack 表示を並べる
  - `browser-view`: 外部サイト（Notion など）を素のブラウザとして表示。既定のデータディレクトリを共有するのでログイン状態は残る
  - `browser-bar` (`browser-bar.html` → `src/browser-bar.ts`): 上端のアドレスバー。高さ 36px の1段で、左から戻る / 進む・グループボタン（今見せているタブグループの名前。下記）・タブ列（固定タブ → 縦の区切り線 → 普通のタブ）・＋・余白・インポート・エクスポート・レイアウト切替。設定を開く歯車は Slack 表示パネルの見出しにだけ置く（バーにも置いたら二重になった）。URL 欄は常時出さず、⌘L でタブ列の場所に一時的に出す（Enter で遷移、Esc で閉じる。バーの webview は 36px しか無いので「バーの下に浮かせる」ことはできない）。空きは `data-tauri-drag-region` でウィンドウ移動に使う。戻る/進むは Tauri に API が無いので `webview.eval("history.back()")` で叩く（`browser_history`。入口はバー左端のボタンとメニュー「表示」）。SPA の pushState は `on_page_load` に乗らないので、バーが1秒ごとに `get_browser_url` を呼び、Rust がタブの `url` を「最後に開いていた URL」に更新して保存する。遷移直後は `webview.url()` がまだ前のページを返すので、`navigating` フラグが立っている間は書き込まない（`on_page_load` で下ろす）。**固定タブと普通のタブ**。`BrowserTab` は url + document_title + pinned + title で、配列は常に「固定タブ…, 普通のタブ…」の順（`BrowserTabs::pinned_count` が境目。どのコマンドもこれを崩さない。固定すると固定群の末尾へ、解除すると普通群の先頭へ動く。`relocate` が開いているタブの番号を追従させる）。固定タブは再起動しても残り（`WindowState::persistable` が固定タブだけ書き出す。書くときの `url` は固定した時点の URL `pinned_url` で、セッション中にそのタブで別ページへ動いても次回は固定したページから開く。`home_url()` がその使い分けを隠す。開いていたのが普通のタブなら先頭の固定タブに寄せる）、配布用 JSON にも入り、閉じられない（`close_browser_tab` が弾く。普通のタブを全部閉じたら先頭の固定タブを開く）。普通のタブはセッション限り。旧形式の `pages` / `browserUrl` / `activePage`（v2.0 まで）と途中版の `bookmarks` は `WindowState::normalize_pages` が読み込み時に全部固定タブとして取り込む（`LegacyPage`、書き出さない）。**タブグループ**。Notion のタブグループと同じ「切り替え」型で、バーはどれか1つのグループ（または「グループ化されていないタブ」）のタブだけを見せる。`BrowserTab::group`（グループ id、None がグループ無し）と `WindowState::groups: Vec<TabGroup>` / `active_group` で持ち、配列の並びと番号は全グループ通しのまま（バーは `group === activeGroup` で絞って描くだけで、Rust に渡す番号は全体の番号）。だから既存のタブコマンドは番号でそのまま動き、`move_browser_tab` は固定/普通の群に加えてグループもまたげない。グループは固定タブ・普通のタブをどちらも持て、再起動後も残る（`normalize_groups` が無いグループを指すタブを直し、見せているグループにタブが無ければ既定 URL で1枚作る）。`TabGroup::last_url` に「そのグループで最後に開いていたタブ」を覚え、切り替えて戻ると `ensure_active_visible` がそれを開く。グループを消しても中のタブは閉じずグループ無しへ戻る（`delete_tab_group`）。バー左端のグループボタン → `browser_menu::popup_group_menu`（id は `group:<操作>[:<id>]`）で切り替え・作成・名前変更・削除、タブメニューには「グループに移動 ▸」サブメニュー（`tab:group:<番号>:<id>` / `tab:ungroup:<番号>` / `tab:newgroup:<番号>`）。名前の入力欄はバー側にしか出せないので、Rust は `browser-group-prompt`（`GroupPrompt {kind, tab?, group?}`）を emit し、バーがグループボタンを `<input>` に差し替えて `create_tab_group` / `rename_tab_group` を呼ぶ。**ブラウザ webview は1つだけ**で、タブの切り替えはそのタブの URL に遷移するだけ（`select_browser_tab` など）。タブごとに webview を作らないのは、あとから `add_child` した webview が Slack 表示の上に乗ってしまい、重なり順を変える API が無いため。切り替え時に Notion を読み直すのはこの代償。タブの表示名は `title`（人が付けた名前）→ ページの `<title>`（`on_document_title_changed` で `document_title` に追従。ただし遷移を頼んでから `Finished` までは `loading` フラグで受け付けない。読み込み中に「Notion」だけの仮タイトルが来て、覚えている見出しが潰れるため）→ ホスト名。固定タブはピンのアイコン、普通のタブは favicon と ×。タブの右クリックとホバーで出る ⋯ は `browser_menu.rs` の `popup_tab_menu(index, x, y)` が Tauri のネイティブメニューを `popup_at` で出す（バーの webview は細く HTML のドロップダウンははみ出せないため。`popup_at` はコマンドのスレッドから呼ぶと出ないことがあるので `run_on_main_thread` に包む）。項目は普通のタブが「タブを固定」「名前を変更…」「グループに移動 ▸」「URL を開く…」「URL をコピー」「再読み込み」「タブを閉じる」、固定タブは閉じる無しで「固定を解除」。「URL を開く…」はそのタブに切り替えてから ⌘L と同じ `browser-open-url` をバーに emit する。項目 id は `tab:<操作>:<番号>` で、アプリメニューと同じ `on_menu_event` に届くので `aux_windows::on_menu_event` の先頭で `browser_menu::handle` に回す。「名前を変更…」は `browser-tab-rename`（番号）をバーに emit し、バーがそのチップを `<input>` に差し替える（Enter / blur 確定、Esc 取消。空にすると `<title>` に戻る）。「URL をコピー」は `tauri-plugin-clipboard-manager` で Rust から書く。並べ替えは HTML5 drag & drop で `move_browser_tab`（群をまたぐ移動はバーでも Rust でも弾く）。**favicon** は Tauri に取る API が無いので `favicon.rs` が Rust からオリジンのトップページ HTML の `<link rel="icon">` → `/favicon.ico` の順に取り、data URL にしてオリジンごとにメモリキャッシュする（`get_favicon`）。ログインが要るサイトでもトップページの HTML には大抵 icon の link があるので足りている
  - `display-view` (`display.html` → `src/display-renderer.ts` → `DisplayApp.tsx`): Slack 表示。float のときだけ見出しの mousedown で移動、右下の角でリサイズを始める（`begin_drag`）。見出しには接続状態の丸（緑=接続中 / 黄=サインイン済み未接続 / 灰=未サインイン）と歯車があり、歯車は mousedown を `stopPropagation` してドラッグにしない。**未設定の案内**（`SetupGuide`）は、サインインしていないか監視チャンネルが0件で、かつメッセージが1件も無いときにパネル内に出す。自動更新（`useAutoUpdate`）もここで走らせ、進捗と失敗のバナーは見出しの下に出す
  - `drag-surface` (`drag-surface.html` → `src/drag-surface.ts`): float では普段 `hide()`、split では境目の帯として出す。**ドラッグ中はウィンドウ全面に出して mousemove を受ける**。webview をまたぐとマウスイベントが途切れるため、動かしている webview 自身で追うとカーソルが少し外れただけでドラッグが切れる
  - 位置・サイズは `apply_layout` が一括で決める。`window-state.json` に `layoutMode` / `panel` / `splitRatio` / `tabs`（固定タブだけ） / `activeTab` / `groups` / `activeGroup` を保存。パネルの上端はバーより下に clamp する（見出しが隠れると二度とつかめない）

### フロントエンド → バックエンド通信

- **Tauriコマンド（invoke）**: フロントエンドからRustの関数を呼び出す（`slack_connect`, `save_settings`等）
- **Tauriイベント（emit/listen）**: ウィンドウ間通信とRust→フロントエンドの通知（`add-to-text-queue`, `zoom-changed`等）
- フロントエンドのIPC呼び出しは `src/lib/tauri-api.ts` に集約（`tauriAPI` を直接 import して使う）

### バックエンド（Rust: src-tauri/src/）

- `lib.rs`: Tauriアプリセットアップとコマンド登録
- `startup.rs`: 起動時の自動接続。サインイン後の取得（`refresh_users` / `refresh_emojis_if_stale`）もここの関数を `slack_oauth_sign_in` が呼ぶ
- `aux_windows.rs`: 設定・ログウィンドウの生成とアプリメニュー
- `browser_menu.rs`: アドレスバーのタブのコンテキストメニュー（ネイティブポップアップ）の生成と項目の処理
- `app_log.rs`: アプリ内ログのリングバッファ。`emit_slack_debug` / `emit_slack_warning` / `emit_slack_error` は既存イベント名で emit しつつログにも積む。Slack 系イベントを出すときは `app_handle.emit` を直接叩かずこれを通す
- `oauth.rs`: Slack OAuth（PKCE）。127.0.0.1 の一時 HTTP サーバーでリダイレクトを受け、`oauth.v2.access` でユーザートークンを取る。リフレッシュもここ
- `slack_client.rs`: Slack Web API 呼び出し（チャンネル・ユーザー・絵文字・画像取得）と、メッセージ1件を表示側に流す `process_event`
- `slack_client/poller.rs`: ユーザートークンでの `conversations.history` ポーリング。`connect()` がこれを起動し、`disconnect()` が止める
- `storage.rs`: ローカル設定の永続化
- `commands/slack.rs`, `commands/config.rs`: Tauriコマンド実装

### キーファイル（フロントエンド）

- `src/lib/types.ts`: フロントエンド全体の型定義
- `src/lib/tauri-api.ts`: Tauri IPC ラッパー（全 invoke/listen はここ経由）
- `src/lib/TextQueue.ts`: display-view のメッセージキュー管理（`add-to-text-queue` を直接受けて描画に流す）
- `src/lib/emoji-converter.ts`: Slack絵文字（`:name:`）→ Unicode/HTMLイメージ変換
- `src/components/`: UI コンポーネント群（ChannelManager, DisplayWindow, SlackConnection, EmojiManager（カスタム絵文字管理）, UserManager（ユーザー情報キャッシュ）等。ブックマーク管理は無い。タブの名前や並びはアドレスバーで直接いじる）
- `src/hooks/useAutoUpdate.ts`: 自動更新の実行と進捗状態
- `src/components/LogViewer.tsx`: ログウィンドウの一覧表示（`AppLogEntry` を受ける）

### メッセージ表示フロー

Slack（ポーリング `poller.rs`）→ Rust `process_event` → `add-to-text-queue` emit → display-view の `TextQueue` に蓄積 → コールバックで `DisplayWindow.tsx` がFramer Motionアニメーション付き表示。画像付きメッセージはテキストを先に `add-to-text-queue`、画像は非同期取得後 `message-images-ready` で追送し `TextQueue.attachImages` が描画側に渡す（5秒タイムアウト）。ウィンドウをまたぐ中継イベント（`display-slack-message` / `display-message-images-update`）は無くなった

## Gotchas

- **OAuth は PKCE 前提**: Slack アプリで PKCE を有効にすると `oauth.v2.access` に client_secret が要らず、`http://localhost:<port>` へのリダイレクトが「デスクトップ向け」として通る（PKCE 無しだと https 必須で localhost は登録できない）。PKCE 有効化は不可逆なので、以前 Socket Mode に使っていたアプリとは別に OAuth 用アプリを作った。デスクトップリダイレクトでは Bot スコープを要求できない（ユーザースコープのみ）
- **リダイレクトのポートは固定**: Slack はワイルドカードポートを受け付けないので `oauth.rs` の `REDIRECT_PORTS`（41955, 41956）を Slack 側の Redirect URLs に全部登録しておく。片方が使用中なら次を試す。ポートを増やしたら Slack 側にも足すこと。ホスト名は Slack のドキュメントどおり `localhost` を使い、bind は 127.0.0.1
- **カスタム URL スキームを使わない理由**: Tauri の deep-link は macOS では bundled して /Applications に置いたアプリでしか動かず dev モードで試せない。localhost サーバーなら dev でもそのまま動く
- **ポーリングは「直近30件を毎回読む」方式**: `oldest` で新着だけ取ると既存メッセージへのリアクション変化を拾えないため、チャンネルごとに毎回 `conversations.history limit=30` を1回叩き、ts が前回より新しいものを新着、`reactions` の差分をリアクションイベント、`latest_reply` が進んだ親だけ `conversations.replies` でスレッド返信を取る。5秒間隔なので1チャンネル12回/分。内部アプリなので Tier 3（50+/分）が適用され、2025年5月の「非 Marketplace アプリは1回/分・15件」制限は当たらない。429 は Retry-After 秒だけ待つ
- **history のメッセージは Events API のイベントと同じ形**: `poller.rs` は history の message オブジェクトを `SlackEvent` にデシリアライズして `channel` を足し、`process_event` に流す。subtype の扱い、メンション解決、画像追送、スレッド親の取得はここに集約されている。起動・終了通知や受信経路チェックは Socket Mode 撤去と一緒に無くした（ユーザートークンだと本人名義の投稿になるため `chat:write` も要求しない）
- **接続イベント**: `slack-connected` / `slack-disconnected` / `slack-error`（String）/ `slack-warning`（String）/ `slack-debug`（String）。UI の接続状態は `connected` で true、`disconnected` / `error` で false。**接続は生きているが伝えたいこと**（一時的な取得失敗、レート制限、トークン更新）は `slack-warning` を使う。接続の生死と関係ない事象に `slack-error` を使うと、繋がっているのに UI が切断表示になる
- **リフレッシュ応答は authed_user に入っていない**: `oauth.v2.access` を `grant_type=refresh_token` で叩くと、ユーザートークン一式はトップレベル（`token_type: "user"`, `access_token`, `refresh_token`, `expires_in`）で返る。初回サインインの `authed_user` 入れ子とは形が違うので `request_access` は両方を受ける。ここを片方しか見ないと「応答に authed_user がありません」でリフレッシュが常に失敗し、12時間ごとにサインインし直しになる
- **期限切れトークンは auth.test の前に更新する**: 起動時（`startup.rs`）と「再接続」（`slack_connect`）は `refresh_token_if_needed` を先に通す。ポーリングの中だけで更新していると、前回起動から12時間以上空いた起動が `invalid_auth` で止まる。切断の理由は `SlackClientInner::last_error` に残し、`get_session_status` の `lastError` で表示パネル（赤いバナー）と設定画面に出す。繋がったら消す
- **トークン更新の保存**: リフレッシュ後は `poller.rs` が `StorageState::save_config` で `slack-config.json` を書き直す。`update_config` は `user_token` が空なら OAuth 系フィールドを保持するので、フロントが古い config を投げても消えない。サインアウトは `clear_user_token` で明示的に消す
- **macOS専用**: 子 webview の `transparent` + `macOSPrivateApi: true` はmacOSのみ有効。他OSでは透過表示が動作しない。**ウィンドウ本体は透過にしない**——透過ウィンドウは macOS が毎フレーム背後と合成するので、組み込みブラウザで Notion をスクロールしたときのカクつきが目立つ。ブラウザがウィンドウを敷き詰めているので本体の透過は要らない
- **組み込みブラウザで Notion が Chrome よりカクつくのは WebKit の限界**: Safari で同じページを開いても同程度にカクつくことを確認済み（2026-09）。ウィンドウの透過を外しても、float / split を切り替えても差は出なかったので、透過・重なり・レイアウト側を疑って調べ直さないこと。Chromium 同梱に作り替える以外に縮める手は無い
- **Auto-updater**: GitHub Releases の `latest.json` をエンドポイントとして自動更新。ビルド時は minisign 秘密鍵が必要（`tauri signer generate` で生成）。display-view の `useAutoUpdate` が起動時にチェックし、更新があれば**同意を求めずダウンロード・適用して自動で再起動する**（古いバージョンが残ると多重起動の検知など新しい診断が効かないため）。失敗時は起動を止めず、バナーと再試行ボタンを出す
- **ポート固定**: Vite は `1420` をstrict使用。`tauri:dev` 前に他プロセスが占有していると起動失敗する
- **HMRポート**: Vite HMR はポート `1421` も使用する（`vite.config.ts` で設定）
- **データ保存先**: 設定・ユーザー・絵文字データは `~/Library/Application Support/jp.co.leaner.waigaya/` に保存（`slack-config.json`, `users.json`, `emojis.json`, `window-state.json`）。displayウィンドウの幅・高さは `display_window.rs` の `watch_resize` が `Resized` イベントを500msデバウンスして保存し、起動時に復元する。保存時は既存の `window-state.json` を読んでから幅・高さだけ差し替える（URL と比率を消さないため）
- **ユーザーキャッシュは4フィールドだけ**: `users.json` と Rust 側の `user_cache` は `CachedUser`（name / real_name / display_name / image）に絞って持つ。users.list の生データは1人2KB近くあり、983人で1.9MB → 絞ると約220KBになる。`CachedUser::from_json` は Slack の user オブジェクトも旧形式の users.json も読めるので、古いファイルが残っていてもそのまま起動できる。`set_local_users_data` は件数だけ返す（以前は JSON 丸ごと IPC に載せていた）
- **画像はサムネイルを先頭に置かない**: Slack のサムネイル（`thumb_480` 等）はファイル共有イベントの後に非同期で生成されるため、イベント到着時点では取得できないことがある。取得順は `url_private_download → url_private → thumb_480 → thumb_360` で、失敗したら次の候補に落ちる。`TextQueue.attachImages` は画像本体をキューに残さず Display へ転送するだけ
- **文字の大きさは倍率1つで Notion と Slack 表示を一緒に動かす**: `window-state.json` の `zoom`（0.7〜2.0、`storage::clamp_zoom`）を Rust の `DisplayLayout` が持ち、`apply_zoom` がブラウザ webview の `set_zoom` に当てて保存し `zoom-changed`（f64）を emit する。入口はメニュー「表示」（Cmd+= / Cmd+- / Cmd+0。`step_zoom` の in / out / reset）と設定 JSON の `display.zoom`。アドレスバーには置かない。Slack 表示側は `DisplayWindow` がメッセージ一覧の root に `17px × zoom` の font-size を置き、`MessageItem` の名前・アイコン・リアクション・余白は em で決めているので一緒に伸び縮みする。見出しとリサイズの角は倍率に追従させない。display-view 自体を `set_zoom` しないのは、透過パネルの枠まで太ってレイアウトが崩れるため。localStorage の表示設定（`waigayaDisplaySettings` / `display-settings-update`）は撤去済みで、`MessageItem` ごとに設定を読み直す構成にも戻さない
- **設定ファイルの書き込みはアトミック**: `storage.rs` の `write_atomic` が一時ファイル → rename で差し替える。`fs::write` 直書きだと書き込み途中の強制終了でトークン入りの `slack-config.json` が壊れる
- **Viteマルチエントリ**: `display.html` / `settings.html` / `log.html` / `browser-bar.html` / `drag-surface.html` が別エントリ。`vite.config.ts` の `rollupOptions.input` で管理
- **`_queueAction` フラグ**: `SlackMessage._queueAction` はフロントエンド内部用（TextQueueへの追加指示）。Slack API由来ではない
- **絵文字変換**: `emoji-converter.ts` の出力は HTML文字列。インナーHTMLとして描画するため、Slack API以外の入力を渡さないこと
- **絵文字の別名（alias）**: `emoji.list` はワークスペースで付けた別名を URL ではなく `alias:tada` の形で返す。`http` で始まる値だけ拾うと別名がまるごと落ちて `:congratulation:` のように生のまま表示される（v2.0.0 まで実際に起きていた）。Rust の `resolve_emoji_alias` が別名をたどり、カスタム絵文字に着地すればその URL、標準絵文字なら `alias:最終名` のまま `emojis.json` に残す。フロントの `EmojiConverter` と `EmojiManager` は `alias:` 始まりの値を gemoji のマップで Unicode に引く
- **外部URLを開く**: `openUrl` from `@tauri-apps/plugin-opener`（Rust側 `tauri-plugin-opener = "2"` と対応）
- **Slack message subtype**: `message` タイプイベントには `bot_message`/`message_changed`/`message_deleted` 等のsubtypeがある。`SlackEvent` 構造体に `subtype: Option<String>` フィールドが必要。subtype 付きは原則スキップするが、**画像付き投稿には必ず `file_share` が付く**ので、これと `thread_broadcast` は通常投稿として通す。ここを一律スキップにすると画像が一切出なくなる（v1.4.0〜v1.5.1 で実際に起きていた）
- **デバッグログ経路**: Rust → フロントエンドのデバッグ情報は `slack-debug`（String payload）イベント経由でLogViewerに届く
- **slack-last-event イベント**: メッセージ/リアクション受信時にemitされ、フロントエンドで「最後の受信: X分前」を表示する。ポーリングでは静かなチャンネルで受信が無いのは正常なので警告は出さない
- **Slackエラー変換**: `translate_slack_error()` (slack_client.rs) が `invalid_auth`/`token_expired`/`missing_scope` 等のエラーコードを日本語メッセージに変換
- **画像追送イベント**: `message-images-ready`（Rust→display-view）。相関キーは `(channel, timestamp)` の組
- **新しいウィンドウを足したら capabilities にも**: `src-tauri/capabilities/default.json` の `windows` にラベルが無いと、その webview から invoke / listen が全部弾かれる

## コーディング規約

- TypeScript: strict mode有効
- React: 関数コンポーネント + Hooks
- スタイリング: Tailwind CSS utility-first
- Rust: edition 2021
