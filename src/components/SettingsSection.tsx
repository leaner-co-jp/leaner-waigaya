import React, { useState } from "react"
import { tauriAPI } from "../lib/tauri-api"
import { getDisplaySettings } from "./DisplaySettings"

interface SettingsSectionProps {
  /** インポート後に呼ぶ（設定の再読込、ログ出力など） */
  onImported: (applied: string[]) => void
  onError: (message: string) => void
}

const DISPLAY_SETTINGS_KEY = "waigayaDisplaySettings"

type Dialog = "none" | "import" | "export"

/**
 * 設定のインポート / エクスポート。
 * Slack の Client ID・監視チャンネル・ブラウザのページ・レイアウト・表示設定を1つの JSON で扱う。
 * セクション本体はボタン2つだけで、貼り付けやコピーはダイアログの中で行う。
 */
export const SettingsSection: React.FC<SettingsSectionProps> = ({ onImported, onError }) => {
  const [dialog, setDialog] = useState<Dialog>("none")

  return (
    <div className="mb-5">
      <div className="bg-white p-4 rounded-xl shadow-md">
        <h3 className="font-semibold text-lg mb-3">⚙️ 設定</h3>
        <button
          onClick={() => setDialog("import")}
          className="bg-blue-600 text-white px-4 py-2 rounded-sm hover:bg-blue-800 mr-2 mb-2"
        >
          📥 インポート
        </button>
        <button
          onClick={() => setDialog("export")}
          className="bg-gray-600 text-white px-4 py-2 rounded-sm hover:bg-gray-800 mr-2 mb-2"
        >
          📤 エクスポート
        </button>
        <p className="text-sm text-gray-600 mt-2">
          Slack アプリの Client ID・監視チャンネル・ブラウザで開くページ・レイアウト・表示設定を JSON でまとめて受け渡しします。
        </p>
      </div>

      {dialog === "import" && (
        <ImportDialog
          onClose={() => setDialog("none")}
          onImported={onImported}
          onError={onError}
        />
      )}
      {dialog === "export" && (
        <ExportDialog onClose={() => setDialog("none")} onError={onError} />
      )}
    </div>
  )
}

const DialogFrame: React.FC<{ title: string; onClose: () => void; children: React.ReactNode }> = ({
  title,
  onClose,
  children,
}) => (
  <div className="fixed inset-0 bg-black bg-opacity-50 flex items-center justify-center z-50">
    <div className="bg-white p-6 rounded-lg shadow-xl max-w-md w-full mx-4">
      <div className="flex items-center justify-between mb-4">
        <h2 className="text-lg font-bold">{title}</h2>
        <button
          className="bg-gray-300 text-gray-800 rounded-sm px-3 py-1 hover:bg-gray-400"
          onClick={onClose}
        >
          閉じる
        </button>
      </div>
      {children}
    </div>
  </div>
)

const ImportDialog: React.FC<{
  onClose: () => void
  onImported: (applied: string[]) => void
  onError: (message: string) => void
}> = ({ onClose, onImported, onError }) => {
  const [json, setJson] = useState("")
  const [isImporting, setIsImporting] = useState(false)
  const [notice, setNotice] = useState<string | null>(null)

  const importSettings = async () => {
    if (!json.trim()) return
    setIsImporting(true)
    setNotice(null)
    try {
      const result = await tauriAPI.importProfile(json)
      if (!result.success) {
        setNotice(`❌ ${result.error ?? "不明なエラー"}`)
        onError(`インポート失敗: ${result.error ?? "不明なエラー"}`)
        return
      }
      // 表示設定は Rust を素通りしてくるので、ここで localStorage に書いて表示側に流す
      if (result.display) {
        const merged = { ...getDisplaySettings(), ...result.display }
        localStorage.setItem(DISPLAY_SETTINGS_KEY, JSON.stringify(merged))
        tauriAPI.displaySettingsUpdate(merged)
      }
      onImported(result.applied)
      onClose()
    } catch (error) {
      setNotice(`❌ ${error}`)
      onError(`インポート失敗: ${error}`)
    } finally {
      setIsImporting(false)
    }
  }

  return (
    <DialogFrame title="📥 設定のインポート" onClose={onClose}>
      <p className="text-xs text-gray-500 mb-2">
        管理者から受け取った設定 JSON を貼り付けてください。サインイン前でもインポートでき、
        あとから「Slack でサインイン」すれば受信が始まります。
      </p>
      <textarea
        value={json}
        onChange={(e) => setJson(e.target.value)}
        placeholder={'{ "version": 1, "slackClientId": "...", "channels": ["C0123ABC"], "pages": [{ "title": "Notion", "url": "https://www.notion.so/..." }] }'}
        rows={10}
        spellCheck={false}
        autoFocus
        className="w-full border border-gray-300 rounded-sm p-2 text-xs font-mono focus:outline-hidden focus:ring-2 focus:ring-blue-500"
      />
      <div className="flex items-center justify-between mt-3 gap-3">
        <span className="text-xs text-red-600 break-all">{notice}</span>
        <button
          onClick={importSettings}
          disabled={isImporting || !json.trim()}
          className="shrink-0 bg-blue-600 text-white rounded-sm px-4 py-2 text-sm hover:bg-blue-700 disabled:opacity-50"
        >
          {isImporting ? "インポート中..." : "インポート"}
        </button>
      </div>
    </DialogFrame>
  )
}

const ExportDialog: React.FC<{ onClose: () => void; onError: (message: string) => void }> = ({
  onClose,
  onError,
}) => {
  const [json, setJson] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  // 開いたときに今の設定を取り出す
  React.useEffect(() => {
    tauriAPI
      .exportProfile(getDisplaySettings() as unknown as Record<string, unknown>)
      .then(setJson)
      .catch((error) => {
        setNotice(`❌ エクスポートに失敗: ${error}`)
        onError(`エクスポート失敗: ${error}`)
      })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const copy = async () => {
    if (json === null) return
    try {
      await navigator.clipboard.writeText(json)
      setNotice("📋 クリップボードにコピーしました")
    } catch (error) {
      setNotice(`❌ コピーに失敗: ${error}`)
    }
  }

  return (
    <DialogFrame title="📤 設定のエクスポート" onClose={onClose}>
      <p className="text-xs text-gray-500 mb-2">
        今の設定を JSON にしたものです。この内容を配れば、受け取った人はインポートするだけで同じ設定になります。
        サインイン用のトークンやウィンドウの位置は含みません。
      </p>
      <textarea
        value={json ?? "読み込み中..."}
        readOnly
        rows={12}
        spellCheck={false}
        onFocus={(e) => e.currentTarget.select()}
        className="w-full border border-gray-300 rounded-sm p-2 text-xs font-mono bg-gray-50 focus:outline-hidden focus:ring-2 focus:ring-blue-500"
      />
      <div className="flex items-center justify-between mt-3 gap-3">
        <span className="text-xs text-gray-600 break-all">{notice}</span>
        <button
          onClick={copy}
          disabled={json === null}
          className="shrink-0 bg-blue-600 text-white rounded-sm px-4 py-2 text-sm hover:bg-blue-700 disabled:opacity-50"
        >
          クリップボードにコピー
        </button>
      </div>
    </DialogFrame>
  )
}
