import React, { useState, useEffect, useMemo } from "react"
import { motion, AnimatePresence } from "framer-motion"
import { SlackMessage, ReactionData, SlackReactionEvent, DisplayMessageImagesUpdate, LayoutMode } from "../lib/types"
import { tauriAPI } from "../lib/tauri-api"
import { getDisplaySettings, DisplaySettings } from "./DisplaySettings"
import { emojiConverter } from "../lib/emoji-converter"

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

export const DisplayWindow: React.FC = () => {
  const [messages, setMessages] = useState<DisplayMessage[]>([])
  const [channelName, setChannelName] = useState("waigaya")
  const [appVersion, setAppVersion] = useState("")
  // float のときだけ見出しでパネルを動かし、右下の角でリサイズできる
  const [layoutMode, setLayoutMode] = useState<LayoutMode>("float")
  // 表示設定は親で1回だけ持つ。以前は MessageItem ごとに1秒間隔で localStorage を
  // 読み直していたので、20件表示で毎秒20回の JSON.parse と再描画が走っていた。
  const [displaySettings, setDisplaySettings] = useState<DisplaySettings>(getDisplaySettings())
  const dark = usePrefersDark()

  useEffect(() => {
    // 初期チャンネル名を取得
    tauriAPI.getCurrentChannelName().then(setChannelName)
    // ヘッダーに出すアプリのバージョン
    tauriAPI.getAppVersion().then(setAppVersion).catch(() => {})
    tauriAPI.getDisplayLayout().then((l) => setLayoutMode(l.layoutMode)).catch(() => {})
    const cleanupLayoutListener = tauriAPI.onLayoutChanged(setLayoutMode)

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

    const cleanupMessageListener =
      tauriAPI.onDisplaySlackMessage(handleMessage)

    const cleanupImagesUpdateListener =
      tauriAPI.onDisplayMessageImagesUpdate(handleImagesUpdate)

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

    const cleanupSettingsListener = tauriAPI.onDisplaySettingsUpdate(
      () => {
        setDisplaySettings(getDisplaySettings())
      },
    )

    const cleanupChannelListener = tauriAPI.onChannelUpdated(
      (name) => {
        setChannelName(name)
      },
    )

    return () => {
      cleanupMessageListener()
      cleanupImagesUpdateListener()
      cleanupReactionListener()
      cleanupEmojiListener()
      cleanupSettingsListener()
      cleanupChannelListener()
      cleanupLayoutListener()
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
        <span className="truncate">#{channelName}</span>
        {appVersion && (
          <span className={`shrink-0 ${dark ? "text-gray-400" : "text-gray-500"}`}>v{appVersion}</span>
        )}
      </div>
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
      <div className="flex flex-col overflow-hidden">
        <AnimatePresence>
          {messages.map((message) => (
            <MessageItem key={message.id} message={message} displaySettings={displaySettings} dark={dark} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  )
}

interface MessageItemProps {
  message: DisplayMessage
  displaySettings: DisplaySettings
  dark: boolean
}

const MessageItem: React.FC<MessageItemProps> = ({ message, displaySettings, dark }) => {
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
      className="px-2 py-2 h-max"
    >
      {message.replyToUser && message.replyToText && (
        <div className="mb-1 pl-2 " style={{ opacity: 0.7 }}>
          <div
            className="text-xs truncate"
            style={{ color: textColor, maxWidth: "100%" }}
          >
            <span className="text-xs">↩</span>「<span dangerouslySetInnerHTML={{ __html: replyHtml }} />」
          </div>
        </div>
      )}
      <div className="flex gap-2">
        <img
          src={message.userIcon}
          className="w-9 h-9 rounded-lg shrink-0"
          alt={message.user}
        />
        <div className="flex flex-col">
          <div
            className="text-[15px] font-bold leading-snug"
            style={{ color: textColor }}
          >
            {message.user}
          </div>
          {hasText && (
            <div
              style={{
                fontSize: `${displaySettings.fontSize}px`,
                color: textColor,
              }}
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
                  className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full text-xs"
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
                    <span className="ml-0.5 text-[11px]">{r.count}</span>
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
