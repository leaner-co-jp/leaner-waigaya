// 表示設定（今はフォントサイズだけ）。localStorage に置き、変えるのは設定 JSON のインポートだけ。
// 手で触る UI は無くした（v1.6）。値は display-settings-update で表示側が読み直す
// 文字色・背景色・透明度は設定に持たない。色は OS の外観（ダーク / ライト）から DisplayWindow が決める
export interface DisplaySettings {
  fontSize: number;        // フォントサイズ
}

const DEFAULT_SETTINGS: DisplaySettings = {
  fontSize: 17,
};

// 保存 JSON には昔の textColor / backgroundColor / opacity が残っていることがあるので、知っているキーだけ拾う
function pickKnown(parsed: Partial<Record<keyof DisplaySettings, unknown>>): DisplaySettings {
  const out: DisplaySettings = { ...DEFAULT_SETTINGS };
  if (typeof parsed.fontSize === 'number') out.fontSize = parsed.fontSize;
  return out;
}

// 保存済みの表示設定を読む。無ければ既定値
export const getDisplaySettings = (): DisplaySettings => {
  const savedSettings = localStorage.getItem('waigayaDisplaySettings');
  if (savedSettings) {
    try {
      return pickKnown(JSON.parse(savedSettings));
    } catch (error) {
      console.error('表示設定の読み込みエラー:', error);
    }
  }
  return DEFAULT_SETTINGS;
};