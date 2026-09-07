/**
 * ドラッグ中だけウィンドウ全面に出る透明な受け皿。2ペインでは境目の帯としても出る。
 *
 * つかんだ側（パネルの見出し・角、または自分自身の帯）の mousedown で Rust が begin_drag を
 * 処理すると、この webview が最前面に全面表示され、`drag-start` で開始情報が届く。以降の
 * mousemove はすべてここに来るので、clientX/Y をウィンドウ座標として扱う。
 * mouseup で end_drag を呼ぶと Rust が受け皿を戻して値を保存する。
 */
import { tauriAPI } from './lib/tauri-api';
import { DragStart, LayoutMode, PanelRect } from './lib/types';

const MIN_WIDTH = 200;
const MIN_HEIGHT = 120;
const MIN_RATIO = 0.1;
const MAX_RATIO = 0.9;

const line = document.getElementById('line') as HTMLDivElement;

let layoutMode: LayoutMode = 'float';
let drag: DragStart | null = null;
let panel: PanelRect | null = null;
let ratio: number | null = null;
let pending: number | null = null;

function applyIdleClass() {
  document.body.className = layoutMode === 'split' ? 'split-idle' : '';
}

function computePanel(clientX: number, clientY: number, d: DragStart): PanelRect {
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

function drawLine() {
  if (!drag || ratio === null) return;
  line.style.left = `${Math.round(drag.windowWidth * ratio) - 8}px`;
}

// 連続する mousemove を 1 フレームに 1 回の再配置にまとめる
function schedulePreview() {
  if (pending !== null) return;
  pending = requestAnimationFrame(() => {
    pending = null;
    tauriAPI.previewDrag(panel ?? undefined, ratio ?? undefined).catch(() => {});
  });
}

// CSS の cursor は複数 webview 構成だと反映されないことがあるので、Rust 経由で切り替える
function setCursor(icon: 'default' | 'colresize' | 'nwseresize' | 'move') {
  tauriAPI.setCursor(icon).catch(() => {});
}

async function finish() {
  if (!drag) return;
  const finalPanel = panel;
  const finalRatio = ratio;
  drag = null;
  panel = null;
  ratio = null;
  if (pending !== null) {
    cancelAnimationFrame(pending);
    pending = null;
  }
  applyIdleClass();
  setCursor('default');
  try {
    await tauriAPI.endDrag(finalPanel ?? undefined, finalRatio ?? undefined);
  } catch (e) {
    console.error('ドラッグ結果の保存に失敗:', e);
  }
}

tauriAPI.onDragStart((info) => {
  drag = info;
  if (info.mode === 'split') {
    ratio = info.splitRatio;
    drawLine();
  } else {
    panel = info.panel;
  }
  document.body.className = `dragging ${info.mode}`;
  setCursor(info.mode === 'split' ? 'colresize' : info.mode === 'resize' ? 'nwseresize' : 'move');
});

// 境目の帯に乗っている間だけカーソルを左右矢印にする
document.addEventListener('mouseenter', () => {
  if (!drag && layoutMode === 'split') setCursor('colresize');
});
document.addEventListener('mouseleave', () => {
  if (!drag) setCursor('default');
});

tauriAPI.onLayoutChanged((mode) => {
  layoutMode = mode;
  applyIdleClass();
});
tauriAPI
  .getDisplayLayout()
  .then((layout) => {
    layoutMode = layout.layoutMode;
    applyIdleClass();
  })
  .catch(() => {});

// 2ペインの境目は自分自身なので、帯の上での mousedown からドラッグを始める
document.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || drag || layoutMode !== 'split') return;
  e.preventDefault();
  tauriAPI.beginDrag('split', 0, 0).catch((err) => console.error('境目ドラッグの開始に失敗:', err));
});

document.addEventListener('mousemove', (e) => {
  if (!drag) return;
  if (drag.mode === 'split') {
    ratio = Math.min(MAX_RATIO, Math.max(MIN_RATIO, e.clientX / drag.windowWidth));
    drawLine();
  } else {
    panel = computePanel(e.clientX, e.clientY, drag);
  }
  schedulePreview();
});
document.addEventListener('mouseup', finish);
// ウィンドウ外でボタンを離した場合などの取りこぼしに備える
window.addEventListener('blur', finish);
document.addEventListener('mouseleave', finish);
