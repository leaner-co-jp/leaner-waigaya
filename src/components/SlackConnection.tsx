import React, { useState, useEffect } from "react"
import { listen } from "@tauri-apps/api/event"
import { SlackConfig, SlackMessage, SlackReactionEvent, MessageImagesReady, OAuthInfo } from "../lib/types"
import { tauriAPI } from "../lib/tauri-api"
import { ChannelManager } from "./ChannelManager"
import { DisplaySettingsComponent, DisplaySettings } from "./DisplaySettings"
import { EmojiManager } from "./EmojiManager"
import { UserManager } from "./UserManager"
import { LogViewer } from "./LogViewer"
import { SettingsSection } from "./SettingsSection"
import { useLogger } from "../hooks/useLogger"
import { textQueue } from "../lib/TextQueue"

export const SlackConnection: React.FC = () => {
  const [config, setConfig] = useState<SlackConfig>({})
  const [isConnected, setIsConnected] = useState(false)
  const [status, setStatus] = useState("未接続")
  const [isLoading, setIsLoading] = useState(false)
  const [isSigningIn, setIsSigningIn] = useState(false)
  const [oauthInfo, setOauthInfo] = useState<OAuthInfo | null>(null)
  const [showConnectionDialog, setShowConnectionDialog] = useState(false)
  const [showDisplaySettings, setShowDisplaySettings] = useState(false)
  const [showEmojiManager, setShowEmojiManager] = useState(false)
  const [showChannelManager, setShowChannelManager] = useState(false)
  const [lastEventAt, setLastEventAt] = useState<Date | null>(null)
  const { logs, addLog, clearLogs } = useLogger()

  // 初期化時に保存された設定を読み込み
  useEffect(() => {
    let unlistenAddToQueue: (() => void) | null = null
    let cancelled = false

    loadSavedConfig()
    tauriAPI.getOAuthInfo().then(setOauthInfo).catch(() => setOauthInfo(null))

    // TextQueueのコールバックを設定
    textQueue.setMessageCallback((message: SlackMessage) => {
      console.log("📤 TextQueueからメッセージ送信:", message)
      console.log("📤 TextQueue -> DisplayWindow経由でメッセージ送信:", {
        text: message.text?.substring(0, 50),
        user: message.user,
        hasIcon: !!message.userIcon,
      })
      addLog("info", "メッセージ", `表示: ${message.text?.substring(0, 40) ?? "(テキストなし)"}`)
      tauriAPI.displaySlackMessage(message)
    })

    textQueue.setImagesUpdatedCallback((update) => {
      tauriAPI.displayMessageImagesUpdate(update)
    })

    let unlistenImagesReady: (() => void) | null = null

    // SlackメッセージをTextQueueに追加する要求を受信（直接listenでReact Strict Mode対応）
    listen<SlackMessage>('add-to-text-queue', (event) => {
      const message = event.payload
      console.log(
        "📨 SlackメッセージをTextQueueに追加:",
        message.text?.substring(0, 50) || "テキストなし"
      )
      console.log("📨 受信メッセージ詳細:", {
        text: message.text,
        user: message.user,
        userIcon: message.userIcon,
        _queueAction: message._queueAction,
      })
      // _queueActionフラグを削除してTextQueueに追加
      const cleanMessage = { ...message }
      delete cleanMessage._queueAction
      console.log("📨 TextQueue追加前のメッセージ:", cleanMessage)
      addLog("info", "メッセージ", `受信: ${message.text?.substring(0, 40) ?? "(テキストなし)"}`)
      textQueue.addSlackMessage(cleanMessage)
    }).then((fn) => {
      if (cancelled) { fn(); return }
      unlistenAddToQueue = fn
      addLog("info", "メッセージ", "✅ add-to-text-queue リスナー登録完了")
    }).catch((err) => {
      addLog("error", "メッセージ", `❌ add-to-text-queue listen失敗: ${err}`)
    })

    listen<MessageImagesReady>('message-images-ready', (event) => {
      const { channel, timestamp, images } = event.payload
      textQueue.attachImages(channel, timestamp, images)
      addLog("info", "メッセージ", `画像追送: ch=${channel} ts=${timestamp}`)
    }).then((fn) => {
      if (cancelled) { fn(); return }
      unlistenImagesReady = fn
    }).catch((err) => {
      addLog("error", "メッセージ", `❌ message-images-ready listen失敗: ${err}`)
    })

    return () => {
      cancelled = true
      if (unlistenAddToQueue) unlistenAddToQueue()
      if (unlistenImagesReady) unlistenImagesReady()
      textQueue.clear()
    }
    // addLog は useCallback([]) で不変。依存に入れると identity が変わった時に
    // 再生中のキューが clear されるので、マウント時に1回だけ登録する。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // ログ専用のTauriイベントリスナー（直接listenでReact Strict Mode対応）
  useEffect(() => {
    let unlistenFns: (() => void)[] = []
    let cancelled = false

    Promise.all([
      listen<number>('user-data-updated', (e) =>
        addLog("info", "ユーザー", `ユーザーデータ更新: ${e.payload}件`)),
      listen<string>('channel-updated', (e) =>
        addLog("info", "チャンネル", `チャンネル変更: ${e.payload}`)),
      listen('display-settings-update', () =>
        addLog("info", "設定", "表示設定が変更されました")),
      listen('custom-emojis-data', () =>
        addLog("info", "絵文字", "カスタム絵文字データ更新")),
      listen<SlackReactionEvent>('slack-reaction', (e) =>
        addLog("info", "リアクション", `:${e.payload.reaction}: by ${e.payload.user}`)),
      listen('slack-connected', () => {
        setIsConnected(true)
        addLog("info", "接続", "✅ Slack に接続（ポーリング開始）")
      }),
      listen('slack-disconnected', () => {
        setIsConnected(false)
        addLog("warn", "接続", "⚠️ Slack から切断")
      }),
      listen<string>('slack-error', (e) => {
        setIsConnected(false)
        addLog("error", "接続", `❌ 接続エラー: ${e.payload}`)
      }),
      // 接続そのものは生きているが伝えたいこと（一時的な取得失敗、レート制限、トークン更新）。
      // slack-error と違って接続状態は落とさない。
      listen<string>('slack-warning', (e) =>
        addLog("warn", "接続", e.payload)),
      listen<string>('slack-debug', (e) =>
        addLog("info", "接続", e.payload)),
      listen<number>('slack-last-event', (e) =>
        setLastEventAt(new Date(e.payload * 1000))),
    ]).then((fns) => {
      if (cancelled) { fns.forEach((fn) => fn()); return }
      unlistenFns = fns
      addLog("info", "接続", "✅ Tauriイベントリスナー登録完了")
    }).catch((err) => {
      addLog("error", "接続", `❌ Tauriイベントリスナー登録失敗: ${err}`)
    })

    return () => {
      cancelled = true
      unlistenFns.forEach((fn) => fn())
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const loadSavedConfig = async () => {
    try {
      const result = await tauriAPI.loadConfig()
      if (result.success && result.config) {
        setConfig(result.config)
        // 設定が読み込まれた場合は接続テストを実行
        if (hasCredentials(result.config)) {
          testConnection(result.config)
        }
      }
    } catch (error) {
      console.error("設定読み込みエラー:", error)
    }
  }

  const hasCredentials = (c: SlackConfig) => !!c.userToken

  const testConnection = async (testConfig: SlackConfig = config) => {
    if (!hasCredentials(testConfig)) {
      setStatus("Slack でサインインしてください")
      setIsConnected(false)
      return
    }

    setIsLoading(true)
    setStatus("接続テスト中... (最大30秒)")

    try {
      console.log("🔍 フロントエンド: 接続テスト開始")
      const result = await tauriAPI.slackTestConnection(testConfig)
      console.log("🔍 フロントエンド: 接続テスト結果:", result)

      if (result.success) {
        setStatus("✅ 接続テスト成功")
        addLog("info", "接続", "接続テスト成功")

        // 🚀 現行システムと同じ動作: 接続テスト成功後、自動的に実際の接続を実行
        console.log("🚀 保存されたトークンで自動接続を開始します")
        setStatus("保存された設定で自動接続中...")

        try {
          // 設定を保存
          const saveResult = await tauriAPI.saveConfig(testConfig)
          if (!saveResult.success) {
            setStatus(`❌ 設定保存失敗: ${saveResult.error}`)
            addLog("error", "接続", `設定保存失敗: ${saveResult.error}`)
            return
          }

          // 実際のSlack接続を自動実行
          const connectResult = await tauriAPI.slackConnect(
            testConfig
          )
          if (connectResult.success) {
            setStatus("✅ Slack接続成功（ポーリング開始待ち）")
            setShowConnectionDialog(false)
            addLog("info", "接続", "Slack接続成功")
            console.log("🎯 Slack接続完了")

            // 🚀 現行システムと同じ動作: 接続成功後にローカルデータを自動読み込み
            await loadLocalData()

            // 🚀 現行システムと同じ動作: 接続成功後にユーザー一覧を自動取得
            console.log("📥 ユーザー一覧を自動取得開始...")
            try {
              const usersResult = await tauriAPI.slackReloadUsers()
              if (usersResult.success) {
                console.log(
                  `✅ ユーザー一覧自動取得完了: ${usersResult.count}件`
                )
                addLog("info", "ユーザー", `ユーザー一覧取得完了: ${usersResult.count}件`)
              } else {
                console.warn("⚠️ ユーザー一覧自動取得失敗:", usersResult.error)
                addLog("warn", "ユーザー", `ユーザー一覧取得失敗: ${usersResult.error}`)
              }
            } catch (error) {
              console.error("❌ ユーザー一覧自動取得エラー:", error)
              addLog("error", "ユーザー", `ユーザー一覧取得エラー: ${error}`)
            }
          } else {
            setStatus(
              `❌ Slack自動接続失敗: ${connectResult.error || "不明なエラー"}`
            )
            setIsConnected(false)
            addLog("error", "接続", `Slack自動接続失敗: ${connectResult.error ?? "不明なエラー"}`)
          }
        } catch (connectError) {
          setStatus(`❌ 自動接続エラー: ${connectError}`)
          setIsConnected(false)
          addLog("error", "接続", `自動接続エラー: ${connectError}`)
        }
      } else {
        setStatus(`❌ 接続失敗: ${result.error || "不明なエラー"}`)
        setIsConnected(false)
        addLog("error", "接続", `接続失敗: ${result.error ?? "不明なエラー"}`)

      }
    } catch (error) {
      console.error("🔍 フロントエンド: 接続テストエラー:", error)
      setStatus(`❌ 接続エラー: ${error}`)
      setIsConnected(false)
    } finally {
      setIsLoading(false)
    }
  }


  // 「Slack でサインイン」。Rust 側がローカルにコールバック用サーバーを立ててブラウザを開き、
  // 許可されるまで invoke が返ってこない（最長5分）。
  const signInWithSlack = async () => {
    setIsSigningIn(true)
    setStatus("ブラウザで Slack の許可を待っています...")
    addLog("info", "接続", "Slack でサインインを開始（ブラウザを開きます）")
    try {
      const result = await tauriAPI.slackOAuthSignIn()
      if (!result.success) {
        setStatus(`❌ サインイン失敗: ${result.error ?? "不明なエラー"}`)
        addLog("error", "接続", `サインイン失敗: ${result.error ?? "不明なエラー"}`)
        return
      }
      const loaded = await tauriAPI.loadConfig()
      if (loaded.success && loaded.config) setConfig(loaded.config)
      setStatus("✅ サインイン成功（ポーリング開始待ち）")
      setShowConnectionDialog(false)
      addLog("info", "接続", `サインイン成功: ${loaded.config?.teamName ?? ""}`)
      await loadLocalData()
      try {
        const usersResult = await tauriAPI.slackReloadUsers()
        if (usersResult.success) {
          addLog("info", "ユーザー", `ユーザー一覧取得完了: ${usersResult.count}件`)
        } else {
          addLog("warn", "ユーザー", `ユーザー一覧取得失敗: ${usersResult.error}`)
        }
      } catch (error) {
        addLog("error", "ユーザー", `ユーザー一覧取得エラー: ${error}`)
      }
    } catch (error) {
      setStatus(`❌ サインインエラー: ${error}`)
      addLog("error", "接続", `サインインエラー: ${error}`)
    } finally {
      setIsSigningIn(false)
    }
  }

  const signOut = async () => {
    try {
      const result = await tauriAPI.slackSignOut()
      if (result.success) {
        setConfig({ ...config, userToken: "", refreshToken: "", tokenExpiresAt: null, authedUserId: "", teamName: "" })
        setIsConnected(false)
        setStatus("サインアウトしました")
        addLog("info", "接続", "Slack からサインアウト")
      } else {
        addLog("error", "接続", `サインアウト失敗: ${result.error}`)
      }
    } catch (error) {
      addLog("error", "接続", `サインアウトエラー: ${error}`)
    }
  }

  // ローカルデータ自動読み込み（現行 control.js:loadLocalData()と同等）
  const loadLocalData = async () => {
    try {
      console.log("📁 ローカルデータ自動読み込み開始...")

      // 1. ユーザーデータをローカルから読み込み
      const usersResult = await tauriAPI.setLocalUsersData()
      if (usersResult.success) {
        console.log("📁 ローカルユーザーデータをSlackWatcherに設定しました")
        addLog("info", "ユーザー", "ローカルユーザーデータを読み込みました")
      } else {
        console.log("📁 有効なローカルユーザーデータが見つかりません")
        addLog("warn", "ユーザー", "ローカルユーザーデータが見つかりません")
      }

      // 2. カスタム絵文字データをローカルから読み込み
      const emojisResult = await tauriAPI.setLocalEmojisData()
      if (emojisResult.success) {
        console.log(
          "📁 ローカルカスタム絵文字データをSlackWatcherに設定しました"
        )
        addLog("info", "絵文字", "ローカル絵文字データを読み込みました")
      } else {
        console.log("📁 有効なローカルカスタム絵文字データが見つかりません")
        addLog("warn", "絵文字", "ローカル絵文字データが見つかりません")
      }

      console.log("✅ ローカルデータ自動読み込み完了")

      // 3. カスタム絵文字の更新チェック（1週間以上経過していたら自動取得）
      await refreshEmojisIfStale()
    } catch (error) {
      console.error("❌ ローカルデータ読み込みエラー:", error)
    }
  }

  // カスタム絵文字が古い場合（1週間以上）に自動取得
  const refreshEmojisIfStale = async () => {
    const ONE_WEEK_SECONDS = 7 * 24 * 60 * 60

    try {
      const lastUpdated = await tauriAPI.getEmojisLastUpdated()
      const nowSeconds = Math.floor(Date.now() / 1000)

      if (lastUpdated === null || nowSeconds - lastUpdated >= ONE_WEEK_SECONDS) {
        const reason = lastUpdated === null ? "データなし" : "1週間以上経過"
        console.log(`📙 カスタム絵文字自動取得開始（${reason}）`)
        addLog("info", "絵文字", `カスタム絵文字自動取得開始（${reason}）`)
        const result = await tauriAPI.getCustomEmojis()
        if (result.success && result.emojis) {
          console.log(`📙 カスタム絵文字自動取得完了: ${result.emojis.length}個`)
          addLog("info", "絵文字", `カスタム絵文字取得完了: ${result.emojis.length}個`)
        } else {
          console.warn("⚠️ カスタム絵文字自動取得失敗:", result.error)
          addLog("warn", "絵文字", `カスタム絵文字取得失敗: ${result.error}`)
        }
      } else {
        const daysAgo = Math.floor((nowSeconds - lastUpdated) / 86400)
        console.log(`📙 カスタム絵文字は最新です（${daysAgo}日前に取得済み）`)
        addLog("info", "絵文字", `カスタム絵文字は最新（${daysAgo}日前に取得済み）`)
      }
    } catch (error) {
      console.error("❌ カスタム絵文字更新チェックエラー:", error)
    }
  }

  const addSampleMessage = () => {
    // ランダムなユーザー名とメッセージ（元のcontrol.jsから移植）
    const users = [
      { name: "Taro", icon: "https://randomuser.me/api/portraits/men/1.jpg" },
      {
        name: "Hanako",
        icon: "https://randomuser.me/api/portraits/women/2.jpg",
      },
      { name: "Bot", icon: "https://randomuser.me/api/portraits/lego/1.jpg" },
      { name: "Yusuke", icon: "https://randomuser.me/api/portraits/men/3.jpg" },
      { name: "Miku", icon: "https://randomuser.me/api/portraits/women/4.jpg" },
    ]

    const messages = [
      "こんにちは！Slack連携テストです。",
      "サンプルメッセージを表示します。",
      "AIからの自動投稿です。",
      "本番環境でも動作しますか？",
      "これはダミーメッセージです。",
      "お疲れ様です！",
      "新しいお知らせがあります。",
      "テスト投稿です。",
      "Slack連携が成功しました！",
      "メッセージの表示テスト中です。",
    ]

    const user = users[Math.floor(Math.random() * users.length)]
    const text = messages[Math.floor(Math.random() * messages.length)]

    const sampleMessage: SlackMessage = {
      text,
      user: user.name,
      userIcon: user.icon,
    }

    console.log("🎯 サンプルメッセージをTextQueueに追加:", sampleMessage)
    // 現行システムと同じ動作：TextQueueに追加して3秒間隔で表示
    textQueue.addSlackMessage(sampleMessage)
  }

  const handleDisplaySettingsChange = (settings: DisplaySettings) => {
    console.log("🎨 表示設定が変更されました:", settings)
    // 透過表示ウィンドウに設定変更を通知
    // この機能は後で実装
  }

  const formatLastEvent = (date: Date | null): string => {
    if (!date) return "受信なし"
    const mins = Math.floor((Date.now() - date.getTime()) / 60000)
    if (mins < 1) return "たった今"
    if (mins < 60) return `${mins}分前`
    const hours = Math.floor(mins / 60)
    if (hours < 24) return `${hours}時間前`
    return `${Math.floor(hours / 24)}日前`
  }


  return (
    <div className="container max-w-xl mx-auto bg-white p-5 rounded-lg shadow-lg">
      <h1 className="text-gray-800 mb-5 text-xl font-bold">
        Waigaya - Slack接続設定
      </h1>

      {/* Slack接続状況 */}
      <div className="slack-card bg-white p-5 rounded-xl shadow-md mb-5">
        <div className="flex items-center justify-between mb-4">
          <h3 className="font-semibold text-lg">💬 Slack連携</h3>
        </div>

        <div
          className={`status-section mb-4 border-l-4 pl-3 ${
            isConnected ? "border-green-500" : "border-gray-300"
          }`}
        >
          <div className="flex items-center justify-between mb-2">
            <div className="flex items-center">
              <div className="status-icon w-4 h-4 flex items-center justify-center rounded-full bg-gray-100 text-xs">
                {isConnected ? "🟢" : "🔴"}
              </div>
              <div className="ml-2">
                <div className="font-medium">接続状況</div>
                <div className="text-sm text-gray-600">{status}</div>
              </div>
            </div>
            <button
              className="small-btn bg-blue-600 text-white px-3 py-1 rounded-sm text-sm hover:bg-blue-700 disabled:opacity-50"
              onClick={() => setShowConnectionDialog(true)}
              disabled={isLoading}
            >
              🔌 接続設定
            </button>
          </div>
          {isConnected && (
            <div className="text-xs mt-1 flex items-center gap-1 text-gray-400">
              📨 最後の受信: {formatLastEvent(lastEventAt)}
            </div>
          )}
        </div>

        {/* ユーザー一覧管理機能（現行システムと同等） */}
        <UserManager isConnected={isConnected} />

        {/* チャンネル管理機能 */}
        <ChannelManager isConnected={isConnected} />
      </div>

      {/* 設定のインポート / エクスポート */}
      <SettingsSection
        onImported={async (applied) => {
          addLog("info", "設定", `設定をインポート: ${applied.join(" / ") || "変更なし"}`)
          // Client ID やチャンネルが変わったので設定と OAuth 情報を読み直す
          const loaded = await tauriAPI.loadConfig()
          if (loaded.success && loaded.config) setConfig(loaded.config)
          tauriAPI.getOAuthInfo().then(setOauthInfo).catch(() => setOauthInfo(null))
        }}
        onError={(message) => addLog("error", "設定", message)}
      />

      {/* サンプルメッセージ機能 */}
      <div className="mb-5">
        <div className="bg-white p-4 rounded-xl shadow-md">
          <h3 className="font-semibold text-lg mb-3">🧪 テスト機能</h3>
          <button
            onClick={addSampleMessage}
            className="bg-blue-600 text-white px-4 py-2 rounded-sm hover:bg-blue-800 mr-2 mb-2"
          >
            サンプルメッセージを追加
          </button>
          <button
            onClick={() => setShowDisplaySettings(true)}
            className="bg-purple-600 text-white px-4 py-2 rounded-sm hover:bg-purple-800 mr-2 mb-2"
          >
            🎨 表示設定
          </button>
          <button
            onClick={() => setShowEmojiManager(true)}
            className="bg-yellow-600 text-white px-4 py-2 rounded-sm hover:bg-yellow-800 mr-2 mb-2"
            disabled={!isConnected}
          >
            📙 絵文字管理
          </button>
          <p className="text-sm text-gray-600 mt-2">
            ランダムなサンプルメッセージを生成してテスト表示します。表示設定でフォント・色・透明度を調整できます。
          </p>
        </div>
      </div>

      {/* ログ表示エリア */}
      <div className="mb-5">
        <div className="bg-white p-4 rounded-xl shadow-md">
          <LogViewer logs={logs} onClear={clearLogs} />
        </div>
      </div>

      {/* 接続設定ダイアログ */}
      {showConnectionDialog && (
        <div className="fixed inset-0 bg-black bg-opacity-50 flex items-center justify-center z-50">
          <div className="bg-white p-6 rounded-lg shadow-xl max-w-md w-full mx-4">
            <div className="flex items-center justify-between mb-4">
              <h2 className="text-lg font-bold">🔌 Slack接続設定</h2>
              <button
                className="bg-gray-300 text-gray-800 rounded-sm px-3 py-1 hover:bg-gray-400"
                onClick={() => setShowConnectionDialog(false)}
              >
                閉じる
              </button>
            </div>

            <div className="slack-config">
              {/* Slack でサインイン（OAuth） */}
              <div className="mb-4 p-3 border border-gray-200 rounded-lg">
                {config.userToken ? (
                  <div className="flex items-center justify-between">
                    <div className="text-sm">
                      <div className="font-semibold">✅ サインイン済み</div>
                      <div className="text-gray-600">{config.teamName || "Slack"}{config.authedUserId ? `（${config.authedUserId}）` : ""}</div>
                    </div>
                    <button
                      onClick={signOut}
                      disabled={isLoading || isSigningIn}
                      className="bg-gray-200 text-gray-800 rounded-sm px-3 py-1 text-sm hover:bg-gray-300 disabled:opacity-50"
                    >
                      サインアウト
                    </button>
                  </div>
                ) : (
                  <>
                    <button
                      onClick={signInWithSlack}
                      disabled={isLoading || isSigningIn || oauthInfo?.clientIdConfigured === false}
                      className="bg-[#4A154B] text-white rounded-sm px-4 py-2 w-full hover:bg-[#611f69] disabled:opacity-50 font-semibold"
                    >
                      {isSigningIn ? "ブラウザで許可を待っています..." : "Slack でサインイン"}
                    </button>
                    <p className="text-xs text-gray-500 mt-2">
                      ブラウザが開くので、Leaner の Slack で許可してください。トークンの手入力は不要です。
                    </p>
                    {oauthInfo?.clientIdConfigured === false && (
                      <p className="text-xs text-red-600 mt-2">
                        Slack アプリの Client ID が未設定のためサインインできません。「設定」セクションで設定をインポートしてください。
                      </p>
                    )}
                  </>
                )}
              </div>

            </div>
          </div>
        </div>
      )}

      {/* 表示設定ダイアログ */}
      <DisplaySettingsComponent
        isOpen={showDisplaySettings}
        onClose={() => setShowDisplaySettings(false)}
        onSettingsChange={handleDisplaySettingsChange}
      />

      {/* 絵文字管理ダイアログ */}
      <EmojiManager
        isOpen={showEmojiManager}
        onClose={() => setShowEmojiManager(false)}
        isConnected={isConnected}
      />
    </div>
  )
}
