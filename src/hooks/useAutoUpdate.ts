import { useCallback, useEffect, useRef, useState } from "react"
import { check } from "@tauri-apps/plugin-updater"
import { relaunch } from "@tauri-apps/plugin-process"

export type UpdateState =
  | { phase: "idle" }
  | { phase: "installing"; version: string; percent: number | null }
  | { phase: "failed"; message: string }

/**
 * 起動時に更新を確認し、あれば同意を求めずそのまま適用して再起動する。
 * 古いバージョンが残ると多重起動の警告など新しい診断が効かないため、常に最新に揃える。
 * 常駐する表示パネル（display-view）で1回だけ呼ぶ
 */
export function useAutoUpdate() {
  const [state, setState] = useState<UpdateState>({ phase: "idle" })
  // 起動時チェックの二重実行ガード（Strict Mode でのマウント2回に備える）
  const startedRef = useRef(false)

  const run = useCallback(async () => {
    try {
      const update = await check()
      if (!update?.available) return

      setState({ phase: "installing", version: update.version, percent: null })

      let contentLength = 0
      let downloaded = 0
      await update.downloadAndInstall((event) => {
        switch (event.event) {
          case "Started":
            contentLength = event.data.contentLength ?? 0
            break
          case "Progress":
            downloaded += event.data.chunkLength
            if (contentLength > 0) {
              setState({
                phase: "installing",
                version: update.version,
                percent: Math.min(100, Math.round((downloaded / contentLength) * 100)),
              })
            }
            break
          case "Finished":
            setState({ phase: "installing", version: update.version, percent: 100 })
            break
        }
      })

      await relaunch()
    } catch (e) {
      // 更新に失敗しても起動は止めない。次回起動時に再試行される
      console.error("アップデートに失敗:", e)
      setState({ phase: "failed", message: String(e) })
    }
  }, [])

  useEffect(() => {
    if (startedRef.current) return
    startedRef.current = true
    run()
  }, [run])

  const retry = useCallback(() => {
    setState({ phase: "idle" })
    run()
  }, [run])

  return { ...state, retry }
}
