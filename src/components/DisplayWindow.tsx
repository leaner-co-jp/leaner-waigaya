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

export const DisplayWindow: React.FC = () => {
  const [messages, setMessages] = useState<DisplayMessage[]>([])
  const [channelName, setChannelName] = useState("waigaya")
  const [appVersion, setAppVersion] = useState("")
  // float のときだけ見出しでパネルを動かし、右下の角でリサイズできる
  const [layoutMode, setLayoutMode] = useState<LayoutMode>("float")
  // 表示設定は親で1回だけ持つ。以前は MessageItem ごとに1秒間隔で localStorage を
  // 読み直していたので、20件表示で毎秒20回の JSON.parse と再描画が走っていた。
  const [displaySettings, setDisplaySettings] = useState<DisplaySettings>(getDisplaySettings())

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
      className={`relative m-0 p-0 h-screen text-black overflow-hidden ${
        layoutMode === "split"
          ? "bg-neutral-900 border-l border-gray-600"
          : "bg-transparent border rounded-2xl border-gray-500"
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
        className={`w-full bg-black text-white px-2 py-1 text-xs flex items-center justify-between gap-2 select-none ${
          layoutMode === "float" ? "cursor-move" : ""
        }`}
      >
        <span className="truncate">#{channelName}</span>
        {appVersion && <span className="shrink-0 text-gray-400">v{appVersion}</span>}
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
            <MessageItem key={message.id} message={message} displaySettings={displaySettings} />
          ))}
        </AnimatePresence>
      </div>
    </div>
  )
}

interface MessageItemProps {
  message: DisplayMessage
  displaySettings: DisplaySettings
}

const MessageItem: React.FC<MessageItemProps> = ({ message, displaySettings }) => {
  const bgColorWithAlpha = hexToRgba(
    displaySettings.backgroundColor,
    displaySettings.opacity,
  )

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
        color: displaySettings.textColor,
        overflowWrap: "break-word",
      }}
      className="px-2 py-2 h-max"
    >
      {message.replyToUser && message.replyToText && (
        <div className="mb-1 pl-2 " style={{ opacity: 0.7 }}>
          <div
            className="text-xs truncate"
            style={{ color: displaySettings.textColor, maxWidth: "100%" }}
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
            style={{ color: displaySettings.textColor }}
          >
            {message.user}
          </div>
          {hasText && (
            <div
              style={{
                fontSize: `${displaySettings.fontSize}px`,
                color: displaySettings.textColor,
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
                    backgroundColor: "rgba(255,255,255,0.15)",
                    color: displaySettings.textColor,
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
