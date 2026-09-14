/**
 * ブラウザペインのアドレスバー（1段 36px）。
 * 左からタブ列（固定タブ → 区切り線 → 普通のタブ）・＋・余白・歯車・レイアウト切替。
 * 戻る/進む/再読込・文字の大きさ・インポート/エクスポートはメニューバーにあり、ここには置かない。
 * URL 欄は常時は出さず、⌘L（メニュー「表示 > URL を開く…」）でタブ列の場所に一時的に出す。
 * バーの webview は細く、外にはみ出す UI（ドロップダウン）は Rust のネイティブメニューに任せる。
 */
import { tauriAPI } from './lib/tauri-api';
import { BrowserTab, BrowserTabs, LayoutMode } from './lib/types';

const tabsEl = document.getElementById('tabs') as HTMLDivElement;
const tabTemplate = document.getElementById('tab-template') as HTMLTemplateElement;
const newTabButton = document.getElementById('new-tab') as HTMLButtonElement;
const urlbox = document.getElementById('urlbox') as HTMLDivElement;
const urlInput = document.getElementById('url') as HTMLInputElement;
const settingsButton = document.getElementById('settings') as HTMLButtonElement;
const layoutButton = document.getElementById('layout') as HTMLButtonElement;

const logError = (what: string) => (e: unknown) => console.error(`${what}:`, e);

// 起動時は保存済みの状態。以降はイベントで追従する
tauriAPI
  .getDisplayLayout()
  .then((layout) => {
    showLayout(layout.layoutMode);
    showTabs({ tabs: layout.tabs, active: layout.activeTab });
  })
  .catch(() => {});

// タブの url は Rust が1秒ごとの get_browser_url で追従して保存する。
// バーには URL を常時出さないが、ポーリングの起点はここに残す（Rust 側にタイマーが無い）
setInterval(() => {
  tauriAPI.getBrowserUrl().catch(() => {});
}, 1000);

// レイアウト切替。ボタンには「次に切り替わる形」ではなく今の形を出す
let layoutMode: LayoutMode = 'float';
function showLayout(mode: LayoutMode) {
  layoutMode = mode;
  layoutButton.textContent = mode === 'float' ? '▣ 重ねて表示' : '◫ 並べて表示';
}
layoutButton.addEventListener('click', () => {
  const next: LayoutMode = layoutMode === 'float' ? 'split' : 'float';
  tauriAPI.setLayoutMode(next).catch(logError('レイアウト切替に失敗'));
});
tauriAPI.onLayoutChanged(showLayout);
settingsButton.addEventListener('click', () => {
  tauriAPI.openSettingsWindow().catch(logError('設定画面を開けません'));
});

// ---------------------------------------------------------------------------
// タブ列
// ---------------------------------------------------------------------------

// 表示名は 人が付けた名前 → ページの <title> → ホスト名
function tabLabel(tab: BrowserTab): string {
  if (tab.title) return tab.title;
  if (tab.documentTitle) return tab.documentTitle;
  try {
    const u = new URL(tab.url);
    const path = u.pathname.split('/').filter(Boolean)[0];
    return path ? `${u.hostname}/${path}` : u.hostname;
  } catch {
    return tab.url;
  }
}

// favicon はオリジンごとに1回だけ Rust に取りに行く。null は「無かった」
const favicons = new Map<string, string | null>();
function originOf(url: string): string | null {
  try {
    return new URL(url).origin;
  } catch {
    return null;
  }
}
function setFavicon(img: HTMLImageElement, dataUrl: string | null) {
  if (dataUrl) {
    img.src = dataUrl;
    img.classList.remove('blank');
  } else {
    img.removeAttribute('src');
    img.classList.add('blank');
  }
}
function showFavicon(img: HTMLImageElement, url: string) {
  const origin = originOf(url);
  if (!origin) return setFavicon(img, null);
  if (favicons.has(origin)) return setFavicon(img, favicons.get(origin) ?? null);
  setFavicon(img, null);
  tauriAPI
    .getFavicon(url)
    .then((dataUrl) => {
      favicons.set(origin, dataUrl);
      // 取れるまでにタブ列が描き直されていたら、その img はもう外れているので何もしない
      if (img.isConnected) setFavicon(img, dataUrl);
    })
    .catch(() => favicons.set(origin, null));
}

let currentTabs: BrowserTabs = { tabs: [], active: 0 };
// 名前を変更中のタブ。描き直しても入力欄が消えないように覚えておく
let renaming: number | null = null;

function openTabMenu(index: number, x: number, y: number) {
  tauriAPI.popupTabMenu(index, x, y).catch(logError('タブメニューを開けません'));
}

function showTabs(tabs: BrowserTabs) {
  currentTabs = tabs;
  tabsEl.textContent = '';
  const pinnedCount = tabs.tabs.filter((t) => t.pinned).length;
  tabs.tabs.forEach((tab, index) => {
    // 固定タブ群と普通のタブ群の境目に区切り線
    if (index === pinnedCount && pinnedCount > 0 && index < tabs.tabs.length) {
      const divider = document.createElement('div');
      divider.className = 'divider';
      tabsEl.appendChild(divider);
    }
    tabsEl.appendChild(buildTab(tab, index, tabs));
  });
}

function buildTab(tab: BrowserTab, index: number, tabs: BrowserTabs): HTMLElement {
  const el = (tabTemplate.content.firstElementChild as HTMLElement).cloneNode(true) as HTMLElement;
  el.classList.toggle('active', index === tabs.active);
  el.classList.toggle('pinned', tab.pinned);
  el.title = tab.url;
  el.dataset.index = String(index);

  // 固定タブはピン、普通のタブは favicon
  const pin = el.querySelector('.pin') as SVGElement;
  const favicon = el.querySelector('.favicon') as HTMLImageElement;
  if (tab.pinned) {
    favicon.remove();
  } else {
    pin.remove();
    showFavicon(favicon, tab.url);
  }

  const label = el.querySelector('.label') as HTMLSpanElement;
  label.textContent = tabLabel(tab);

  // 固定タブには × を出さない（閉じられない）
  const close = el.querySelector('.close') as HTMLButtonElement;
  if (tab.pinned) {
    close.remove();
  } else {
    close.addEventListener('mousedown', (e) => e.stopPropagation());
    close.addEventListener('click', (e) => {
      e.stopPropagation();
      tauriAPI.closeBrowserTab(index).catch(logError('タブを閉じられません'));
    });
  }

  // ⋯ と右クリックで同じネイティブメニュー。バーは左上にあるのでボタンの左下座標をそのまま渡せる
  const more = el.querySelector('.more') as HTMLButtonElement;
  more.addEventListener('mousedown', (e) => e.stopPropagation());
  more.addEventListener('click', (e) => {
    e.stopPropagation();
    const rect = more.getBoundingClientRect();
    openTabMenu(index, rect.left, rect.bottom);
  });
  el.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    openTabMenu(index, e.clientX, e.clientY);
  });

  el.addEventListener('click', () => {
    if (renaming === index) return;
    if (index !== currentTabs.active) {
      tauriAPI.selectBrowserTab(index).catch(logError('タブ切替に失敗'));
    }
  });
  // 中クリックで閉じる（ブラウザの慣習）。固定タブは Rust が弾く
  el.addEventListener('auxclick', (e) => {
    if (e.button === 1 && !tab.pinned) {
      tauriAPI.closeBrowserTab(index).catch(logError('タブを閉じられません'));
    }
  });

  attachDragHandlers(el, index, tab.pinned);
  if (renaming === index) startRename(el, index, tab);
  return el;
}

// ---------------------------------------------------------------------------
// ドラッグで並べ替え（HTML5 drag & drop）。固定タブ群と普通のタブ群をまたぐドロップは弾く
// ---------------------------------------------------------------------------

let dragFrom: number | null = null;
function attachDragHandlers(el: HTMLElement, index: number, pinned: boolean) {
  el.addEventListener('dragstart', (e) => {
    if (renaming !== null) return e.preventDefault();
    dragFrom = index;
    el.classList.add('dragging');
    e.dataTransfer?.setData('text/plain', String(index));
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
  });
  el.addEventListener('dragend', () => {
    dragFrom = null;
    el.classList.remove('dragging');
    tabsEl.querySelectorAll('.drop-target').forEach((t) => t.classList.remove('drop-target'));
  });
  el.addEventListener('dragover', (e) => {
    if (dragFrom === null || dragFrom === index) return;
    const fromPinned = currentTabs.tabs[dragFrom]?.pinned ?? false;
    if (fromPinned !== pinned) return; // 群をまたぐ移動は受け付けない
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
    el.classList.add('drop-target');
  });
  el.addEventListener('dragleave', () => el.classList.remove('drop-target'));
  el.addEventListener('drop', (e) => {
    e.preventDefault();
    el.classList.remove('drop-target');
    if (dragFrom === null || dragFrom === index) return;
    const from = dragFrom;
    dragFrom = null;
    tauriAPI.moveBrowserTab(from, index).catch(logError('タブの並べ替えに失敗'));
  });
}

// ---------------------------------------------------------------------------
// 名前の変更。メニュー（Rust）から browser-tab-rename が来たら、そのチップをその場で入力欄にする
// ---------------------------------------------------------------------------

function startRename(el: HTMLElement, index: number, tab: BrowserTab) {
  const label = el.querySelector('.label') as HTMLSpanElement;
  if (!label) return;
  const input = document.createElement('input');
  input.className = 'rename';
  input.type = 'text';
  input.spellcheck = false;
  input.value = tab.title ?? '';
  input.placeholder = tab.documentTitle || 'タブの名前';
  input.title = '空にするとページのタイトルに戻る';
  label.replaceWith(input);
  el.draggable = false;

  let done = false;
  const finish = (commit: boolean) => {
    if (done) return;
    done = true;
    renaming = null;
    if (commit) {
      tauriAPI.renameBrowserTab(index, input.value).catch(logError('名前の変更に失敗'));
    } else {
      showTabs(currentTabs);
    }
  };
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') finish(true);
    if (e.key === 'Escape') finish(false);
  });
  input.addEventListener('blur', () => finish(true));
  input.addEventListener('mousedown', (e) => e.stopPropagation());
  input.addEventListener('click', (e) => e.stopPropagation());
  // 描き直しの直後だとまだ DOM に無いことがあるので、次のフレームでフォーカスする
  requestAnimationFrame(() => {
    input.focus();
    input.select();
  });
}

tauriAPI.onBrowserTabRename((index) => {
  if (!currentTabs.tabs[index]) return;
  renaming = index;
  showTabs(currentTabs);
});

newTabButton.addEventListener('click', () => {
  tauriAPI.addBrowserTab().catch(logError('タブ追加に失敗'));
});
tauriAPI.onBrowserTabsChanged((tabs) => {
  // 名前を変更している最中に <title> の追従などで描き直すと入力が飛ぶので、確定後にまとめて描く
  if (renaming !== null) {
    currentTabs = tabs;
    return;
  }
  showTabs(tabs);
});

// ---------------------------------------------------------------------------
// URL 欄（⌘L）。タブ列と ＋ を隠して同じ場所に出し、Enter で遷移、Esc で閉じる
// ---------------------------------------------------------------------------

function openUrlBox() {
  const active = currentTabs.tabs[currentTabs.active];
  urlInput.value = active?.url ?? '';
  urlInput.classList.remove('error');
  tabsEl.hidden = true;
  newTabButton.hidden = true;
  urlbox.hidden = false;
  urlInput.focus();
  urlInput.select();
}
function closeUrlBox() {
  urlbox.hidden = true;
  tabsEl.hidden = false;
  newTabButton.hidden = false;
  urlInput.blur();
}
async function navigate() {
  const value = urlInput.value.trim();
  if (!value) return;
  try {
    await tauriAPI.setBrowserUrl(value);
    closeUrlBox();
  } catch (e) {
    console.error('URL の遷移に失敗:', e);
    urlInput.classList.add('error');
  }
}
urlInput.addEventListener('keydown', (e) => {
  if (e.key === 'Enter') navigate();
  if (e.key === 'Escape') closeUrlBox();
});
urlInput.addEventListener('blur', () => {
  // 外をクリックしたら閉じる。Enter 直後の blur は closeUrlBox 済みなので二重にはならない
  if (!urlbox.hidden) closeUrlBox();
});
tauriAPI.onBrowserOpenUrl(openUrlBox);
// バー自身にフォーカスがあるときは menu を経由しなくても開けるようにしておく
document.addEventListener('keydown', (e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'l') {
    e.preventDefault();
    openUrlBox();
  }
});
