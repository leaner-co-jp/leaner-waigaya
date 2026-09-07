/**
 * ブラウザペインのアドレスバー。
 * 戻る/進む/再読込と URL 入力を Rust の browser-view に中継する。
 */
import { tauriAPI } from './lib/tauri-api';
import { LayoutMode } from './lib/types';

const input = document.getElementById('url') as HTMLInputElement;
const back = document.getElementById('back') as HTMLButtonElement;
const forward = document.getElementById('forward') as HTMLButtonElement;
const reload = document.getElementById('reload') as HTMLButtonElement;
const layoutButton = document.getElementById('layout') as HTMLButtonElement;

// 入力中は外から URL を書き換えない（ユーザーが打っている途中で消えないように）
let editing = false;

function showUrl(url: string) {
  if (editing) return;
  if (input.value !== url) input.value = url;
}

async function navigate() {
  const value = input.value.trim();
  if (!value) return;
  try {
    const resolved = await tauriAPI.setBrowserUrl(value);
    input.classList.remove('error');
    input.value = resolved;
    input.blur();
  } catch (e) {
    console.error('URL の遷移に失敗:', e);
    input.classList.add('error');
  }
}

input.addEventListener('focus', () => {
  editing = true;
  input.select();
});
input.addEventListener('blur', () => {
  editing = false;
  input.classList.remove('error');
});
input.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') navigate();
  if (e.key === 'Escape') input.blur();
});
back.addEventListener('click', () => tauriAPI.browserHistory('back'));
forward.addEventListener('click', () => tauriAPI.browserHistory('forward'));
reload.addEventListener('click', () => tauriAPI.browserHistory('reload'));

// 起動時は保存済み URL、以降はページ読み込み完了イベントで追従する。
// Notion のような SPA は pushState で URL が変わり読み込みイベントが出ないので、
// 1秒ごとに現在の URL も見に行く。
tauriAPI
  .getDisplayLayout()
  .then((layout) => {
    showUrl(layout.browserUrl);
    showLayout(layout.layoutMode);
  })
  .catch(() => {});
tauriAPI.onBrowserUrlChanged(showUrl);
setInterval(() => {
  tauriAPI.getBrowserUrl().then(showUrl).catch(() => {});
}, 1000);

// レイアウト切替。ボタンには「次に切り替わる形」ではなく今の形を出す
let layoutMode: LayoutMode = 'float';
function showLayout(mode: LayoutMode) {
  layoutMode = mode;
  layoutButton.textContent = mode === 'float' ? '▣ 重ねて表示' : '◫ 並べて表示';
}
layoutButton.addEventListener('click', () => {
  const next: LayoutMode = layoutMode === 'float' ? 'split' : 'float';
  tauriAPI.setLayoutMode(next).catch((e) => console.error('レイアウト切替に失敗:', e));
});
tauriAPI.onLayoutChanged(showLayout);
