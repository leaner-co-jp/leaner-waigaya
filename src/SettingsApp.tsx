import React, { useState, useEffect, useCallback } from "react"
import { SlackConfig, SlackMessage, OAuthInfo, SessionStatus } from "./lib/types"
import { tauriAPI } from "./lib/tauri-api"
import { ChannelManager } from "./components/ChannelManager"
import { DisplaySettingsComponent } from "./components/DisplaySettings"
import { EmojiManager } from "./components/EmojiManager"
import { UserManager } from "./components/UserManager"
import { SettingsSection } from "./components/SettingsSection"

const EMPTY_STATUS: SessionStatus = {
  signedIn: false,
  connected: false,
  clientIdConfigured: false,
  channelCount: 0,
  teamName: "",
}

/**
 * 設定ウィンドウ。表示パネルの歯車かメニューの「設定...」で開く。
 * 接続そのもの（起動時の自動接続、ユーザー・絵文字の取得）は Rust 側が持っていて、
 * ここは状態を映して操作を頼むだけ。ログは別のログウィンドウに出す。
 */
export const SettingsApp: React.FC = () => {
  const [config, setConfig] = useState<SlackConfig>({})
  const [session, setSession] = useState<SessionStatus>(EMPTY_STATUS)
  const [statusText, setStatusText] = useState("")
  const [isSigningIn, setIsSigningIn] = useState(false)
  const [isReconnecting, setIsReconnecting] = useState(false)
  const [oauthInfo, setOauthInfo] = useState<OAuthInfo | null>(null)
  const [showConnectionDialog, setShowConnectionDialog] = useState(false)
  const [showDisplaySettings, setShowDisplaySettings] = useState(false)
  const [showEmojiManager, setShowEmojiManager] = useState(false)
  const [lastEventAt, setLastEventAt] = useState<Date | null>(null)

  const refresh = useCallback(async () => {
    try {
      const [status, loaded, oauth] = await Promise.all([
        tauriAPI.getSessionStatus(),
        tauriAPI.loadConfig(),
        tauriAPI.getOAuthInfo().catch(() => null),
      ])
      setSession(status)
      if (loaded.success && loaded.config) setConfig(loaded.config)
      setOauthInfo(oauth)
    } catch (e) {
      console.error("状態の取得に失敗:", e)
    }
  }, [])

  useEffect(() => {
    refresh()
    const cleanups = [
      tauriAPI.onSessionChanged(refresh),
      tauriAPI.onSlackConnected(() => {
        setStatusText("")
        refresh()
      }),
      tauriAPI.onSlackDisconnected(refresh),
      tauriAPI.onSlackError((message) => {
        setStatusText(message)
        refresh()
      }),
      tauriAPI.onSlackLastEvent((secs) => setLastEventAt(new Date(secs * 1000))),
    ]
    return () => cleanups.forEach((fn) => fn())
  }, [refresh])

  // 「Slack でサインイン」。Rust 側がローカルにコールバック用サーバーを立ててブラウザを開き、
  // 許可されるまで invoke が返ってこない（最長5分）。接続後のユーザー・絵文字取得も Rust がやる
  const signInWithSlack = async () => {
    setIsSigningIn(true)
    setStatusText("ブラウザで Slack の許可を待っています...")
    try {
      const result = await tauriAPI.slackOAuthSignIn()
      if (!result.success) {
        setStatusText(`サインイン失敗: ${result.error ?? "不明なエラー"}`)
        return
      }
      setStatusText("")
      setShowConnectionDialog(false)
    } catch (error) {
      setStatusText(`サインインエラー: ${error}`)
    } finally {
      setIsSigningIn(false)
      refresh()
    }
  }

  const signOut = async () => {
    try {
      const result = await tauriAPI.slackSignOut()
      if (!result.success) setStatusText(`サインアウト失敗: ${result.error}`)
    } catch (error) {
      setStatusText(`サインアウトエラー: ${error}`)
    } finally {
      refresh()
    }
  }

  // サインイン済みなのに切れているとき用。保存済みの設定でポーリングを張り直す
  const reconnect = async () => {
    setIsReconnecting(true)
    setStatusText("再接続中...")
    try {
      const result = await tauriAPI.slackConnect(config)
      setStatusText(result.success ? "" : `再接続失敗: ${result.error ?? "不明なエラー"}`)
    } catch (error) {
      setStatusText(`再接続エラー: ${error}`)
    } finally {
      setIsReconnecting(false)
      refresh()
    }
  }

  const addSampleMessage = () => {
    const users = [
      { name: "Taro", icon: "https://randomuser.me/api/portraits/men/1.jpg" },
      { name: "Hanako", icon: "https://randomuser.me/api/portraits/women/2.jpg" },
      { name: "Bot", icon: "https://randomuser.me/api/portraits/lego/1.jpg" },
      { name: "Yusuke", icon: "https://randomuser.me/api/portraits/men/3.jpg" },
      { name: "Miku", icon: "https://randomuser.me/api/portraits/women/4.jpg" },
    ]
    const texts = [
      "こんにちは！Slack連携テストです。",
      "サンプルメッセージを表示します。",
      "本番環境でも動作しますか？",
      "これはダミーメッセージです。",
      "お疲れ様です！",
      "新しいお知らせがあります。",
      "Slack連携が成功しました！",
      "メッセージの表示テスト中です。",
    ]
    const user = users[Math.floor(Math.random() * users.length)]
    const message: SlackMessage = {
      text: texts[Math.floor(Math.random() * texts.length)],
      user: user.name,
      userIcon: user.icon,
    }
    // 表示側の TextQueue が Rust からの本物と同じイベントで受ける
    tauriAPI.addToTextQueue(message)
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

  const connectionLabel = (() => {
    if (statusText) return statusText
    if (!session.signedIn) return "Slack にサインインしてください"
    if (session.connected) return `接続中（${session.teamName || "Slack"}）`
    return "サインイン済み・未接続"
  })()

  return (
    <div className="min-h-screen bg-gray-100 py-6">
      <div className="container max-w-xl mx-auto bg-white p-5 rounded-lg shadow-lg">
        <div className="flex items-center justify-between mb-5">
          <h1 className="text-gray-800 text-xl font-bold">Waigaya - 設定</h1>
          <button
            onClick={() => tauriAPI.openLogWindow().catch(() => {})}
            className="text-xs text-gray-500 hover:text-gray-700 px-2 py-1 rounded border border-gray-300 hover:bg-gray-50"
          >
            ログを表示
          </button>
        </div>

        {/* Slack接続状況 */}
        <div className="slack-card bg-white p-5 rounded-xl shadow-md mb-5">
          <div className="flex items-center justify-between mb-4">
            <h3 className="font-semibold text-lg">💬 Slack連携</h3>
          </div>

          <div
            className={`status-section mb-4 border-l-4 pl-3 ${
              session.connected ? "border-green-500" : "border-gray-300"
            }`}
          >
            <div className="flex items-center justify-between mb-2">
              <div className="flex items-center">
                <div className="status-icon w-4 h-4 flex items-center justify-center rounded-full bg-gray-100 text-xs">
                  {session.connected ? "🟢" : "🔴"}
                </div>
                <div className="ml-2">
                  <div className="font-medium">接続状況</div>
                  <div className="text-sm text-gray-600">{connectionLabel}</div>
                </div>
              </div>
              <div className="flex gap-1">
                {session.signedIn && !session.connected && (
                  <button
                    className="small-btn bg-gray-200 text-gray-800 px-3 py-1 rounded-sm text-sm hover:bg-gray-300 disabled:opacity-50"
                    onClick={reconnect}
                    disabled={isReconnecting}
                  >
                    再接続
                  </button>
                )}
                <button
                  className="small-btn bg-blue-600 text-white px-3 py-1 rounded-sm text-sm hover:bg-blue-700 disabled:opacity-50"
                  onClick={() => setShowConnectionDialog(true)}
                  disabled={isSigningIn}
                >
                  🔌 接続設定
                </button>
              </div>
            </div>
            {session.connected && (
              <div className="text-xs mt-1 flex items-center gap-1 text-gray-400">
                📨 最後の受信: {formatLastEvent(lastEventAt)}
              </div>
            )}
          </div>

          <UserManager isConnected={session.connected} />
          <ChannelManager isConnected={session.connected} />
        </div>

        {/* 設定のインポート / エクスポート */}
        <SettingsSection
          onImported={() => refresh()}
          onError={(message) => setStatusText(message)}
        />

        {/* テスト機能 */}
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
              disabled={!session.connected}
            >
              📙 絵文字管理
            </button>
            <p className="text-sm text-gray-600 mt-2">
              ランダムなサンプルメッセージを表示パネルに流します。表示設定でフォントサイズを調整できます。
            </p>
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

              <div className="mb-4 p-3 border border-gray-200 rounded-lg">
                {config.userToken ? (
                  <div className="flex items-center justify-between">
                    <div className="text-sm">
                      <div className="font-semibold">✅ サインイン済み</div>
                      <div className="text-gray-600">
                        {config.teamName || "Slack"}
                        {config.authedUserId ? `（${config.authedUserId}）` : ""}
                      </div>
                    </div>
                    <button
                      onClick={signOut}
                      disabled={isSigningIn}
                      className="bg-gray-200 text-gray-800 rounded-sm px-3 py-1 text-sm hover:bg-gray-300 disabled:opacity-50"
                    >
                      サインアウト
                    </button>
                  </div>
                ) : (
                  <>
                    <button
                      onClick={signInWithSlack}
                      disabled={isSigningIn || oauthInfo?.clientIdConfigured === false}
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
        )}

        <DisplaySettingsComponent
          isOpen={showDisplaySettings}
          onClose={() => setShowDisplaySettings(false)}
          onSettingsChange={() => {}}
        />

        <EmojiManager
          isOpen={showEmojiManager}
          onClose={() => setShowEmojiManager(false)}
          isConnected={session.connected}
        />
      </div>
    </div>
  )
}
