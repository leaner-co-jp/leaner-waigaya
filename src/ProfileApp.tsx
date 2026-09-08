import React, { useEffect, useState } from "react"
import { getCurrentWindow } from "@tauri-apps/api/window"
import { tauriAPI } from "./lib/tauri-api"
import { ImportDialog, ExportDialog } from "./components/ProfileDialogs"

type Dialog = "import" | "export"

function dialogFromHash(): Dialog {
  return window.location.hash === "#export" ? "export" : "import"
}

/**
 * 設定のインポート / エクスポート専用の小さいウィンドウ。
 * アドレスバーのボタンから開き、どちらを出すかは URL のハッシュ（新規）か
 * `profile-open-dialog` イベント（既に開いているとき）で決まる。
 * ダイアログの「閉じる」はウィンドウを閉じる
 */
export const ProfileApp: React.FC = () => {
  const [dialog, setDialog] = useState<Dialog>(dialogFromHash)

  useEffect(() => {
    return tauriAPI.onProfileOpenDialog((d) => {
      if (d === "import" || d === "export") setDialog(d)
    })
  }, [])

  const close = () => getCurrentWindow().close().catch(() => {})

  return (
    <div className="min-h-screen bg-gray-100">
      {dialog === "import" ? (
        <ImportDialog onClose={close} onImported={close} onError={(m) => console.error(m)} />
      ) : (
        <ExportDialog onClose={close} onError={(m) => console.error(m)} />
      )}
    </div>
  )
}
