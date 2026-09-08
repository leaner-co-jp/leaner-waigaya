import React, { useEffect, useState } from "react"
import { AppLogEntry } from "./lib/types"
import { tauriAPI } from "./lib/tauri-api"
import { LogViewer } from "./components/LogViewer"

const MAX_SHOWN = 300

/**
 * ログウィンドウ。ログ本体は Rust 側（app_log.rs）に溜まっているので、
 * 開いたときに履歴を取り、以降は `log-appended` で追いかける
 */
export const LogApp: React.FC = () => {
  const [logs, setLogs] = useState<AppLogEntry[]>([])

  useEffect(() => {
    // 履歴の取得と追記の購読が前後しても取りこぼさないよう、id で重複を弾く
    const cleanup = tauriAPI.onLogAppended((entry) => {
      setLogs((prev) => {
        if (prev.some((e) => e.id === entry.id)) return prev
        return [entry, ...prev].slice(0, MAX_SHOWN)
      })
    })
    tauriAPI.getLogs().then((history) => {
      setLogs((prev) => {
        const known = new Set(prev.map((e) => e.id))
        const merged = [...history.filter((e) => !known.has(e.id)), ...prev]
        return merged.sort((a, b) => b.id - a.id).slice(0, MAX_SHOWN)
      })
    }).catch((e) => console.error("ログの取得に失敗:", e))
    return cleanup
  }, [])

  const clear = () => {
    tauriAPI.clearLogs().catch(() => {})
    setLogs([])
  }

  return (
    <div className="min-h-screen bg-gray-100 p-4">
      <div className="bg-white p-4 rounded-xl shadow-md">
        <LogViewer logs={logs} onClear={clear} />
      </div>
    </div>
  )
}
