import React, { useState, useEffect, useMemo } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { SlackMessage, ReactionData, SlackReactionEvent, DisplayMessageImagesUpdate, LayoutMode, SessionStatus } from "../lib/types"
import { tauriAPI } from "../lib/tauri-api"
import { emojiConverter } from "../lib/emoji-converter"
import { textQueue } from "../lib/TextQueue"
import { useAutoUpdate } from "../hooks/useAutoUpdate"

interface DisplayMessage extends SlackMessage {
  id: string
  reactions: ReactionData[]
}

// OS の外観設定（ダーク / ライト）に追従する。Tauri の webview は
// prefers-color-scheme を macOS の設定から引いてくれる
const DARK_QUERY = "(prefers-color-scheme: dark)"
function usePrefersDark(): boolean {
  const [dark, setDark] = useState(() => window.matchMedia(DARK_QUERY).matches)
  useEffect(() => {
    const mq = window.matchMedia(DARK_QUERY)
    const onChange = (e: MediaQueryListEvent) => setDark(e.matches)
    mq.addEventListener("change", onChange)
    return () => mq.removeEventListener("change", onChange)
  }, [])
  return dark
}

// メッセージの文字色・背景色は OS の外観で決める（設定には持たない）
const THEME_DARK = { textColor: "#ffffff", backgroundColor: "#000000" }
const THEME_LIGHT = { textColor: "#111827", backgroundColor: "#ffffff" }
// メッセージ背景の不透明度。以前は設定で変えられたが、既定値に固定した
const MESSAGE_BG_ALPHA = 0.5
// 等倍（zoom 1.0）のときの本文の文字サイズ（px）。メッセージ内の名前・アイコン・リアクションは
// これに対する em で決めているので、倍率1つで全部が一緒に伸び縮みする
const BASE_FONT_SIZE = 17

export const DisplayWindow: React.FC = () => {
  const [messages, setMessages] = useState<DisplayMessage[]>([])
  const [channelName, setChannelName] = useState("waigaya")
  const [appVersion, setAppVersion] = useState("")
  // float のときだけ見出しでパネルを動かし、右下の角でリサイズできる
  const [layoutMode, setLayoutMode] = useState<LayoutMode>("float")
  // 文字の大きさの倍率。Rust が持ち、ブラウザのズームと同じ値が zoom-changed で届く。
  // 見出しやリサイズの角は倍率に追従させず、メッセージ一覧だけを大きくする
  const [zoom, setZoom] = useState(1)
  // 接続状態。見出しの丸の色と、未設定のときの案内に使う
  const [session, setSession] = useState<SessionStatus | null>(null)
  const dark = usePrefersDark()
  const update = useAutoUpdate()

  useEffect(() => {
    // 初期チャンネル名を取得
    tauriAPI.getCurrentChannelName().then(setChannelName)
    // ヘッダーに出すアプリのバージョン
    tauriAPI.getAppVersion().then(setAppVersion).catch(() => {})
    tauriAPI
      .getDisplayLayout()
      .then((l) => {
        setLayoutMode(l.layoutMode)
        setZoom(l.zoom)
      })
      .catch(() => {})
    const cleanupLayoutListener = tauriAPI.onLayoutChanged(setLayoutMode)
    const cleanupZoomListener = tauriAPI.onZoomChanged(setZoom)

    const handleMessage = (message: SlackMessage) => {
      const displayMessage: DisplayMessage = {
        ...message,
        id: `msg-${Date.now()}-${Math.random()}`,
        reactions: [],
      }
      setMessages((prev) => [displayMessage, ...prev.slice(0, 19)])
    }

    const handleReaction = (event: SlackReactionEvent) => {
      setMessages((prev) => {
        const idx = prev.findIndex(
          (m) => m.channel === event.channel && m.timestamp === event.message_ts,
        )
        if (idx === -1) return prev

        const updated = [...prev]
        const msg = { ...updated[idx], reactions: [...updated[idx].reactions] }

        if (event.action === "added") {
          const existing = msg.reactions.findIndex((r) => r.name === event.reaction)
          if (existing >= 0) {
            msg.reactions[existing] = {
              ...msg.reactions[existing],
              count: msg.reactions[existing].count + 1,
              users: [...msg.reactions[existing].users, event.user],
            }
          } else {
            msg.reactions.push({ name: event.reaction, count: 1, users: [event.user] })
          }
        } else if (event.action === "removed") {
          const existing = msg.reactions.findIndex((r) => r.name === event.reaction)
          if (existing >= 0) {
            const newCount = msg.reactions[existing].count - 1
            if (newCount <= 0) {
              msg.reactions.splice(existing, 1)
            } else {
              msg.reactions[existing] = {
                ...msg.reactions[existing],
                count: newCount,
                users: msg.reactions[existing].users.filter((u) => u !== event.user),
              }
            }
          }
        }

        updated[idx] = msg
        return updated
      })
    }

    const handleImagesUpdate = (update: DisplayMessageImagesUpdate) => {
      setMessages((prev) => {
        const idx = prev.findIndex(
          (m) => m.channel === update.channel && m.timestamp === update.timestamp,
        )
        if (idx === -1) return prev
        const updated = [...prev]
        updated[idx] = { ...updated[idx], images: update.images }
        return updated
      })
    }

    // Rust からの新着は TextQueue に溜め、キューが吐いた順に描画する。
    // 以前はコントロールウィンドウが中継していたが、表示側で直接受ける
    textQueue.setMessageCallback(handleMessage)
    textQueue.setImagesUpdatedCallback(handleImagesUpdate)
    const cleanupQueueListener = tauriAPI.onAddToTextQueue((message) => {
      const clean = { ...message }
      delete clean._queueAction
      textQueue.addSlackMessage(clean)
    })
    const cleanupImagesReadyListener = tauriAPI.onMessageImagesReady(({ channel, timestamp, images }) => {
      textQueue.attachImages(channel, timestamp, images)
    })

    const refreshSession = () => tauriAPI.getSessionStatus().then(setSession).catch(() => {})
    refreshSession()
    const cleanupSessionListeners = [
      tauriAPI.onSessionChanged(refreshSession),
      tauriAPI.onSlackConnected(refreshSession),
      tauriAPI.onSlackDisconnected(refreshSession),
      tauriAPI.onSlackError(refreshSession),
    ]

    const cleanupReactionListener =
      tauriAPI.onSlackReaction(handleReaction)

    const cleanupEmojiListener = tauriAPI.onCustomEmojisData(
      (data: any) => {
        emojiConverter.updateCustomEmojis(data)
      },
    )

    // ローカル保存済みのカスタム絵文字データを直接取得（イベント取りこぼし対策）
    tauriAPI.setLocalEmojisData().then(result => {
      if (result.success && result.data) {
        emojiConverter.updateCustomEmojis(result.data)
      }
    }).catch(() => {})

    const cleanupChannelListener = tauriAPI.onChannelUpdated(
      (name) => {
        setChannelName(name)
      },
    )

    return () => {
      cleanupQueueListener()
      cleanupImagesReadyListener()
      cleanupSessionListeners.forEach((fn) => fn())
      textQueue.clear()
      cleanupReactionListener()
      cleanupEmojiListener()
      cleanupChannelListener()
      cleanupLayoutListener()
      cleanupZoomListener()
    }
  }, [])

  return (
    // 並べて表示（split）では後ろにデスクトップが透けると読みにくいので、不透明な背景を敷く
    <div
      className={`relative m-0 p-0 h-screen overflow-hidden ${
        layoutMode === "split"
          ? dark
            ? "bg-neutral-900 border-l border-gray-600"
            : "bg-gray-50 border-l border-gray-300"
          : dark
            ? "bg-transparent border rounded-2xl border-gray-500"
            : "bg-transparent border rounded-2xl border-gray-400"
      }`}
    >
      {/* float では見出しをつかむとパネルが動く。ウィンドウ自体はアドレスバーの空きでつかむ */}
      <div
        onMouseDown={(e) => {
          if (e.button !== 0 || layoutMode !== "float") return
          e.preventDefault()
          tauriAPI.beginDrag("move", e.clientX, e.clientY).catch(() => {})
        }}
        onMouseEnter={() => layoutMode === "float" && tauriAPI.setCursor("move").catch(() => {})}
        onMouseLeave={() => tauriAPI.setCursor("default").catch(() => {})}
        className={`w-full px-2 py-1 text-xs flex items-center justify-between gap-2 select-none ${
          dark ? "bg-black text-white" : "bg-gray-200 text-gray-900"
        } ${layoutMode === "float" ? "cursor-move" : ""}`}
      >
        <span className="flex items-center gap-1.5 min-w-0">
          <span
            className={`shrink-0 inline-block w-2 h-2 rounded-full ${
              session?.connected
                ? "bg-green-500"
                : session?.signedIn
                  ? session.lastError ? "bg-red-500" : "bg-yellow-400"
                  : "bg-gray-400"
            }`}
            title={
              session?.connected
                ? "Slack に接続中"
                : session?.signedIn
                  ? session.lastError ? `切断: ${session.lastError}` : "未接続"
                  : "サインインしていません"
            }
          />
          <span className="truncate">#{channelName}</span>
        </span>
        <span className="shrink-0 flex items-center gap-2">
          {appVersion && (
            <span className={dark ? "text-gray-400" : "text-gray-500"}>v{appVersion}</span>
          )}
          {/* 歯車で設定ウィンドウを開く。見出しはパネルのドラッグ開始でもあるので mousedown を止める */}
          <button
            onMouseDown={(e) => e.stopPropagation()}
            onClick={() => tauriAPI.openSettingsWindow().catch(() => {})}
            onMouseEnter={() => tauriAPI.setCursor("default").catch(() => {})}
            onMouseLeave={() => layoutMode === "float" && tauriAPI.setCursor("move").catch(() => {})}
            className={`leading-none text-sm rounded px-1 ${
              dark ? "hover:bg-white/20" : "hover:bg-black/10"
            }`}
            title="設定"
            aria-label="設定を開く"
          >
            ⚙
          </button>
        </span>
      </div>
      {update.phase === "installing" && (
        <div className={`px-2 py-1 text-xs ${dark ? "bg-blue-900/80 text-blue-100" : "bg-blue-100 text-blue-900"}`}>
          v{update.version} に更新しています{update.percent === null ? "..." : `（${update.percent}%）`}。完了すると自動で再起動します
        </div>
      )}
      {update.phase === "failed" && (
        <div className={`px-2 py-1 text-xs flex items-center justify-between gap-2 ${dark ? "bg-amber-900/80 text-amber-100" : "bg-amber-100 text-amber-900"}`}>
          <span className="truncate">自動更新に失敗しました（{update.message}）</span>
          <button onClick={update.retry} className="shrink-0 underline">再試行</button>
        </div>
      )}
      {/* サインイン済みなのに切れている（トークン失効など）。丸の色だけでは気付けないので文で出す */}
      {session?.signedIn && !session.connected && session.lastError && (
        <div className={`px-2 py-1 text-xs flex items-center justify-between gap-2 ${dark ? "bg-red-900/80 text-red-100" : "bg-red-100 text-red-900"}`}>
          <span className="truncate" title={session.lastError}>
            Slack との接続が切れています。設定から「Slack でサインイン」をやり直してください
          </span>
          <button
            onClick={() => tauriAPI.openSettingsWindow().catch(() => {})}
            className="shrink-0 underline"
          >
            設定を開く
          </button>
        </div>
      )}
      {session && messages.length === 0 && (!session.signedIn || session.channelCount === 0) && (
        <SetupGuide session={session} dark={dark} />
      )}
      {/* float では右下の角でリサイズ */}
      {layoutMode === "float" && (
        <div
          onMouseDown={(e) => {
            if (e.button !== 0) return
            e.preventDefault()
            tauriAPI.beginDrag("resize", e.clientX, e.clientY).catch(() => {})
          }}
          onMouseEnter={() => tauriAPI.setCursor("nwseresize").catch(() => {})}
          onMouseLeave={() => tauriAPI.setCursor("default").catch(() => {})}
          className="absolute bottom-0 right-0 w-5 h-5 cursor-nwse-resize z-10"
          style={{
            background:
              "linear-gradient(135deg, transparent 50%, rgba(156,163,175,0.6) 50%, rgba(156,163,175,0.6) 60%, transparent 60%, transparent 75%, rgba(156,163,175,0.6) 75%, rgba(156,163,175,0.6) 85%, transparent 85%)",
          }}
        />
      )}
      <div className="flex flex-col overflow-hidden" style={{ fontSize: `${BASE_FONT_SIZE * zoom}px` }}>
        <AnimatePresence>
          {messages.map((message) => (
            <MessageItem key={message.id} message={message} dark={dark} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  )
}

/**
 * 未設定のときの案内。サインインしていない、監視チャンネルが無い、のどちらかで出す。
 * コントロールウィンドウが無くなったので、起動して何も出ないときに次の一手をここで示す
 */
const SetupGuide: React.FC<{ session: SessionStatus; dark: boolean }> = ({ session, dark }) => {
  const heading = !session.signedIn
    ? "Slack にサインインすると、ここに会話が流れます"
    : "監視するチャンネルを選んでください"
  const detail = !session.signedIn
    ? session.clientIdConfigured
      ? "設定を開いて「接続設定」から「Slack でサインイン」を押してください。ブラウザで許可するだけで、トークンの手入力は要りません。"
      : "Slack アプリの Client ID が未設定です。配布された設定 JSON を、設定の「インポート」から貼り付けてください。"
    : "設定の「チャンネル管理」から表示したいチャンネルを追加してください。"
  return (
    <div
      className={`m-2 p-3 rounded-lg text-sm leading-relaxed ${
        dark ? "bg-black/60 text-gray-100" : "bg-white/80 text-gray-800"
      }`}
    >
      <div className="font-semibold mb-1">{heading}</div>
      <p className="text-xs opacity-80 mb-2">{detail}</p>
      <button
        onClick={() => tauriAPI.openSettingsWindow().catch(() => {})}
        className="text-xs font-semibold rounded px-3 py-1 bg-[#4A154B] text-white hover:bg-[#611f69]"
      >
        設定を開く
      </button>
    </div>
  )
}

interface MessageItemProps {
  message: DisplayMessage
  dark: boolean
}

// 1件のメッセージ。文字・アイコン・余白は親の font-size に対する em で決める（倍率で一緒に動くように）
const MessageItem: React.FC<MessageItemProps> = ({ message, dark }) => {
  const { textColor, backgroundColor } = dark ? THEME_DARK : THEME_LIGHT
  const bgColorWithAlpha = hexToRgba(backgroundColor, MESSAGE_BG_ALPHA)

  // 絵文字と mrkdwn の変換は正規表現を6本通すので、テキストが変わらない限り再計算しない
  const textHtml = useMemo(
    () => (message.text ? emojiConverter.convertEmojisToReact(message.text) : ""),
    [message.text],
  )
  const replyHtml = useMemo(
    () => (message.replyToText ? emojiConverter.convertEmojisToReact(message.replyToText) : ""),
    [message.replyToText],
  )

  const hasText = !!message.text
  const hasImages = message.images && message.images.length > 0
  if (!hasText && !hasImages) {
    return null
  }

  return (
    <motion.div
      initial={{ opacity: 0, y: -20 }}
      animate={{ opacity: 1, y: 0 }}
      exit={{ opacity: 0, transition: { duration: 0.2 } }}
      transition={{ duration: 0.4, ease: "easeOut" }}
      style={{
        backgroundColor: bgColorWithAlpha,
        color: textColor,
        overflowWrap: "break-word",
      }}
      className="px-[0.5em] py-[0.5em] h-max"
    >
      {message.replyToUser && message.replyToText && (
        <div className="mb-[0.25em] pl-[0.5em]" style={{ opacity: 0.7 }}>
          <div
            className="text-[0.7em] truncate"
            style={{ color: textColor, maxWidth: "100%" }}
          >
            <span>↩</span>「<span dangerouslySetInnerHTML={{ __html: replyHtml }} />」
          </div>
        </div>
      )}
      <div className="flex gap-[0.5em]">
        <img
          src={message.userIcon}
          className="w-[2.1em] h-[2.1em] rounded-lg shrink-0"
          alt={message.user}
        />
        <div className="flex flex-col">
          <div
            className="text-[0.88em] font-bold leading-snug"
            style={{ color: textColor }}
          >
            {message.user}
          </div>
          {hasText && (
            <div
              style={{ color: textColor }}
              className="font-normal leading-snug tracking-tight"
              dangerouslySetInnerHTML={{ __html: textHtml }}
            />
          )}
          {hasImages && (
            <div className="flex flex-wrap gap-1 mt-1">
              {message.images!.map((img, idx) => (
                <img
                  key={idx}
                  src={img.dataUrl}
                  alt={img.name || "image"}
                  className="rounded-sm max-h-48 max-w-full object-contain"
                  style={{ maxWidth: "360px" }}
                />
              ))}
            </div>
          )}
          {message.reactions && message.reactions.length > 0 && (
            <div className="flex flex-wrap gap-1 mt-1">
              {message.reactions.map((r) => (
                <span
                  key={r.name}
                  className="inline-flex items-center gap-0.5 px-[0.4em] py-[0.15em] rounded-full text-[0.7em]"
                  style={{
                    backgroundColor: dark ? "rgba(255,255,255,0.15)" : "rgba(0,0,0,0.08)",
                    color: textColor,
                  }}
                >
                  <span
                    dangerouslySetInnerHTML={{
                      __html: emojiConverter.convertEmojisToReact(`:${r.name}:`),
                    }}
                  />
                  {r.count >= 2 && (
                    <span className="ml-0.5 text-[0.9em]">{r.count}</span>
                  )}
                </span>
              ))}
            </div>
          )}
        </div>
      </div>
    </motion.div>
  )
}

function hexToRgba(hex: string, alpha: number): string {
  let c = hex.replace("#", "")
  if (c.length === 3) {
    c = c[0] + c[0] + c[1] + c[1] + c[2] + c[2]
  }
  const r = parseInt(c.substring(0, 2), 16)
  const g = parseInt(c.substring(2, 4), 16)
  const b = parseInt(c.substring(4, 6), 16)
  return `rgba(${r},${g},${b},${alpha})`
}
