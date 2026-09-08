import React, { useState, useEffect } from 'react';
import { tauriAPI } from '../lib/tauri-api';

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

interface DisplaySettingsProps {
  isOpen: boolean;
  onClose: () => void;
  onSettingsChange: (settings: DisplaySettings) => void;
}

export const DisplaySettingsComponent: React.FC<DisplaySettingsProps> = ({
  isOpen,
  onClose,
  onSettingsChange,
}) => {
  const [settings, setSettings] = useState<DisplaySettings>(DEFAULT_SETTINGS);

  // localStorage から設定を読み込み
  useEffect(() => {
    const savedSettings = localStorage.getItem('waigayaDisplaySettings');
    if (savedSettings) {
      try {
        const parsed = JSON.parse(savedSettings);
        setSettings(pickKnown(parsed));
      } catch (error) {
        console.error('表示設定の読み込みエラー:', error);
      }
    }
  }, []);

  // 設定が変更されたときの処理（現行システムのリアルタイム反映と同等）
  const handleSettingChange = (key: keyof DisplaySettings, value: number) => {
    const newSettings = { ...settings, [key]: value };
    setSettings(newSettings);
    
    // localStorage に保存（現行システムと同じキー）
    localStorage.setItem('waigayaDisplaySettings', JSON.stringify(newSettings));
    
    // 親コンポーネントに通知
    onSettingsChange(newSettings);
    
    // DisplayWindowにリアルタイム反映
    tauriAPI.displaySettingsUpdate(newSettings);
  };

  // デフォルト設定にリセット
  const resetToDefaults = () => {
    setSettings(DEFAULT_SETTINGS);
    localStorage.setItem('waigayaDisplaySettings', JSON.stringify(DEFAULT_SETTINGS));
    onSettingsChange(DEFAULT_SETTINGS);
  };

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 bg-black bg-opacity-50 flex items-center justify-center z-50">
      <div className="bg-white p-6 rounded-lg shadow-xl max-w-md w-full mx-4 max-h-[80vh] overflow-y-auto">
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold">🎨 表示設定</h2>
          <button
            className="bg-gray-300 text-gray-800 rounded-sm px-3 py-1 hover:bg-gray-400"
            onClick={onClose}
          >
            閉じる
          </button>
        </div>

        <div className="space-y-4">
          {/* フォントサイズ */}
          <div>
            <label className="block mb-1 font-semibold">
              フォントサイズ: {settings.fontSize}px
            </label>
            <input
              type="range"
              min={12}
              max={48}
              value={settings.fontSize}
              onChange={(e) => handleSettingChange('fontSize', parseInt(e.target.value))}
              className="w-full"
            />
            <div className="flex justify-between text-xs text-gray-500">
              <span>12px</span>
              <span>48px</span>
            </div>
          </div>

        </div>

        {/* プレビュー。色は表示側が OS の外観で決めるので、ここでは黒地に白文字で見せる */}
        <div className="mt-4 p-3 border rounded-sm">
          <div className="text-sm font-semibold mb-2">プレビュー:</div>
          <div
            style={{
              fontSize: `${settings.fontSize}px`,
              color: '#ffffff',
              backgroundColor: '#000000',
              borderRadius: '8px',
              padding: '8px 12px',
              display: 'inline-block',
            }}
          >
            サンプルメッセージ
          </div>
        </div>

        {/* ボタン */}
        <div className="flex gap-2 mt-4">
          <button
            onClick={resetToDefaults}
            className="bg-gray-600 text-white rounded-sm px-4 py-2 hover:bg-gray-700 flex-1"
          >
            デフォルトに戻す
          </button>
          <button
            onClick={onClose}
            className="bg-blue-600 text-white rounded-sm px-4 py-2 hover:bg-blue-700 flex-1"
          >
            適用
          </button>
        </div>
      </div>
    </div>
  );
};

// デフォルト設定を取得するヘルパー関数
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