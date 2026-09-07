/**
 * パネルの移動・リサイズ中だけウィンドウ全面に出る透明な受け皿。
 *
 * パネル側の mousedown で Rust が begin_panel_drag を処理すると、この webview が最前面に
 * 全面表示され、`panel-drag-start` で開始情報が届く。以降の mousemove はすべてここに
 * 来るので、clientX/Y をウィンドウ座標として扱ってパネルの矩形を組み立てる。
 * mouseup で end_panel_drag を呼ぶと Rust がこの webview を隠して矩形を保存する。
 */
import { tauriAPI } from './lib/tauri-api';
import { PanelDragStart, PanelRect } from './lib/types';

const MIN_WIDTH = 200;
const MIN_HEIGHT = 120;

let drag: PanelDragStart | null = null;
let rect: PanelRect | null = null;
let pending: number | null = null;

function computeRect(clientX: number, clientY: number, d: PanelDragStart): PanelRect {
  if (d.mode === 'resize') {
    // つかんだ角とカーソルのずれを差し引き、右下の角がカーソルに追従するようにする
    const dx = d.panel.width - d.offsetX;
    const dy = d.panel.height - d.offsetY;
    return {
      x: d.panel.x,
      y: d.panel.y,
      width: Math.max(MIN_WIDTH, clientX + dx - d.panel.x),
      height: Math.max(MIN_HEIGHT, clientY + dy - d.panel.y),
    };
  }
  return {
    x: clientX - d.offsetX,
    y: clientY - d.offsetY,
    width: d.panel.width,
    height: d.panel.height,
  };
}

// 連続する mousemove を 1 フレームに 1 回の再配置にまとめる
function schedulePreview() {
  if (pending !== null || !rect) return;
  pending = requestAnimationFrame(() => {
    pending = null;
    if (rect) tauriAPI.previewPanelRect(rect).catch(() => {});
  });
}

async function finish() {
  if (!drag) return;
  const finalRect = rect ?? drag.panel;
  drag = null;
  rect = null;
  if (pending !== null) {
    cancelAnimationFrame(pending);
    pending = null;
  }
  document.body.className = '';
  try {
    await tauriAPI.endPanelDrag(finalRect);
  } catch (e) {
    console.error('パネル位置の保存に失敗:', e);
  }
}

tauriAPI.onPanelDragStart((info) => {
  drag = info;
  rect = info.panel;
  document.body.className = info.mode;
});

document.addEventListener('mousemove', (e) => {
  if (!drag) return;
  rect = computeRect(e.clientX, e.clientY, drag);
  schedulePreview();
});
document.addEventListener('mouseup', finish);
// ウィンドウ外でボタンを離した場合などの取りこぼしに備える
window.addEventListener('blur', finish);
document.addEventListener('mouseleave', finish);
