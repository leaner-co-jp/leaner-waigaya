import React, { useState } from "react"
import { AppLogEntry } from "../lib/types"

interface LogViewerProps {
  /** 新しいものが先頭 */
  logs: AppLogEntry[]
  onClear: () => void
}

const levelStyle: Record<AppLogEntry["level"], string> = {
  info: "bg-gray-100 text-gray-600",
  warn: "bg-yellow-100 text-yellow-700",
  error: "bg-red-100 text-red-700",
}

const categoryStyle: Record<string, string> = {
  メッセージ: "bg-blue-100 text-blue-700",
  接続: "bg-green-100 text-green-700",
  設定: "bg-purple-100 text-purple-700",
  ユーザー: "bg-indigo-100 text-indigo-700",
  チャンネル: "bg-teal-100 text-teal-700",
  絵文字: "bg-orange-100 text-orange-700",
  リアクション: "bg-pink-100 text-pink-700",
}

const formatTime = (at: number) =>
  new Date(at).toTimeString().slice(0, 8)

export const LogViewer: React.FC<LogViewerProps> = ({ logs, onClear }) => {
  const [copied, setCopied] = useState(false)

  const handleCopy = () => {
    const text = [...logs]
      .reverse()
      .map((e) => `${formatTime(e.at)} [${e.category}] ${e.message}`)
      .join("\n")
    navigator.clipboard.writeText(text).then(() => {
      setCopied(true)
      setTimeout(() => setCopied(false), 2000)
    })
  }

  return (
    <div>
      <div className="flex items-center justify-between mb-2">
        <h3 className="font-semibold text-lg">📋 ログ</h3>
        <div className="flex gap-1">
          <button
            onClick={handleCopy}
            disabled={logs.length === 0}
            className="text-xs text-gray-500 hover:text-gray-700 px-2 py-1 rounded border border-gray-300 hover:bg-gray-50 disabled:opacity-40"
          >
            {copied ? "コピーしました" : "コピー"}
          </button>
          <button
            onClick={onClear}
            className="text-xs text-gray-500 hover:text-gray-700 px-2 py-1 rounded border border-gray-300 hover:bg-gray-50"
          >
            クリア
          </button>
        </div>
      </div>

      {logs.length === 0 ? (
        <p className="text-sm text-gray-400 text-center py-4">
          ログはまだありません
        </p>
      ) : (
        <div className="max-h-[calc(100vh-7rem)] overflow-y-auto space-y-1 font-mono text-xs">
          {logs.map((entry) => (
            <div
              key={entry.id}
              className={`flex items-start gap-1.5 px-2 py-1 rounded ${levelStyle[entry.level]}`}
            >
              <span className="shrink-0 text-gray-400">
                {formatTime(entry.at)}
              </span>
              <span
                className={`shrink-0 px-1 rounded text-[10px] font-semibold ${
                  categoryStyle[entry.category] ?? "bg-gray-100 text-gray-600"
                }`}
              >
                {entry.category}
              </span>
              <span className="break-all">{entry.message}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
