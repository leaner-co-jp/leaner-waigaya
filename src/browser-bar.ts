/**
 * ブラウザペインのアドレスバー。
 * 戻る/進む/再読込と URL 入力を Rust の browser-view に中継する。
 */
import { tauriAPI } from './lib/tauri-api';
import { BrowserTabs, LayoutMode } from './lib/types';

const input = document.getElementById('url') as HTMLInputElement;
const back = document.getElementById('back') as HTMLButtonElement;
const forward = document.getElementById('forward') as HTMLButtonElement;
const reload = document.getElementById('reload') as HTMLButtonElement;
const layoutButton = document.getElementById('layout') as HTMLButtonElement;
const pagesSelect = document.getElementById('pages') as HTMLSelectElement;
const pageFavicon = document.getElementById('page-favicon') as HTMLImageElement;
const addPageButton = document.getElementById('add-page') as HTMLButtonElement;
const closePageButton = document.getElementById('close-page') as HTMLButtonElement;
const importButton = document.getElementById('import') as HTMLButtonElement;
const exportButton = document.getElementById('export') as HTMLButtonElement;
const zoomInButton = document.getElementById('zoom-in') as HTMLButtonElement;
const zoomOutButton = document.getElementById('zoom-out') as HTMLButtonElement;
const zoomLevelButton = document.getElementById('zoom-level') as HTMLButtonElement;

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
    showTabs({ pages: layout.pages, active: layout.activePage });
    showZoom(layout.zoom);
  })
  .catch(() => {});

// 文字の大きさ。Rust が保存し、ブラウザのズームと Slack 表示の文字サイズに同じ倍率を当てる
function showZoom(zoom: number) {
  zoomLevelButton.textContent = `${Math.round(zoom * 100)}%`;
}
const stepZoom = (direction: 'in' | 'out' | 'reset') =>
  tauriAPI.stepZoom(direction).catch((e) => console.error('文字の大きさの変更に失敗:', e));
zoomInButton.addEventListener('click', () => stepZoom('in'));
zoomOutButton.addEventListener('click', () => stepZoom('out'));
zoomLevelButton.addEventListener('click', () => stepZoom('reset'));
tauriAPI.onZoomChanged(showZoom);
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

// ページ切り替え。webview は1つだけで、切り替えはそのページの URL への遷移（Rust 側）。
// 見出しは、人が付けた名前 → ページの <title> → URL のホスト名、の順で使う
function pageLabel(title: string, url: string, documentTitle = ''): string {
  if (title) return title;
  if (documentTitle) return documentTitle;
  try {
    const u = new URL(url);
    const path = u.pathname.split('/').filter(Boolean)[0];
    return path ? `${u.hostname}/${path}` : u.hostname;
  } catch {
    return url;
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
function setFavicon(dataUrl: string | null) {
  if (dataUrl) {
    pageFavicon.src = dataUrl;
    pageFavicon.classList.remove('blank');
  } else {
    pageFavicon.removeAttribute('src');
    pageFavicon.classList.add('blank');
  }
}
function showFavicon(url: string) {
  const origin = originOf(url);
  if (!origin) return setFavicon(null);
  if (favicons.has(origin)) return setFavicon(favicons.get(origin) ?? null);
  setFavicon(null);
  tauriAPI
    .getFavicon(url)
    .then((dataUrl) => {
      favicons.set(origin, dataUrl);
      // 取れるまでに別ページへ移っていたら出さない
      if (originOf(currentTabs.pages[currentTabs.active]?.url ?? '') === origin) setFavicon(dataUrl);
    })
    .catch(() => favicons.set(origin, null));
}

let currentTabs: BrowserTabs = { pages: [], active: 0 };
function showTabs(tabs: BrowserTabs) {
  currentTabs = tabs;
  pagesSelect.textContent = '';
  tabs.pages.forEach((page, index) => {
    const option = document.createElement('option');
    option.value = String(index);
    option.textContent = pageLabel(page.title, page.url, page.documentTitle);
    option.title = page.url;
    pagesSelect.appendChild(option);
  });
  pagesSelect.value = String(tabs.active);
  closePageButton.disabled = tabs.pages.length <= 1;
  showFavicon(tabs.pages[tabs.active]?.url ?? '');
}

pagesSelect.addEventListener('change', () => {
  const index = Number(pagesSelect.value);
  if (index !== currentTabs.active) {
    tauriAPI.selectBrowserTab(index).catch((err) => console.error('ページ切替に失敗:', err));
  }
});
addPageButton.addEventListener('click', () => {
  tauriAPI.addBrowserTab().catch((err) => console.error('ページ追加に失敗:', err));
});
closePageButton.addEventListener('click', () => {
  tauriAPI.closeBrowserTab(currentTabs.active).catch((err) => console.error('ページを外せません:', err));
});

// ダブルクリックで開いているページの名前をその場で書き換える（select と入れ替える）
pagesSelect.addEventListener('dblclick', () => {
  const index = currentTabs.active;
  const page = currentTabs.pages[index];
  if (!page) return;
  const field = document.createElement('input');
  field.className = 'rename';
  field.value = page.title;
  field.placeholder = pageLabel('', page.url, page.documentTitle);
  let done = false;
  const finish = (commit: boolean) => {
    if (done) return;
    done = true;
    field.replaceWith(pagesSelect);
    if (commit && field.value !== page.title) {
      tauriAPI.renameBrowserTab(index, field.value).catch((err) => console.error('ページ名の変更に失敗:', err));
    }
  };
  field.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') finish(true);
    if (e.key === 'Escape') finish(false);
    e.stopPropagation();
  });
  field.addEventListener('blur', () => finish(true));
  pagesSelect.replaceWith(field);
  field.focus();
  field.select();
});

tauriAPI.onBrowserTabsChanged((tabs) => {
  showTabs(tabs);
  showUrl(tabs.pages[tabs.active]?.url ?? '');
});

// 設定のインポート / エクスポート。どちらも専用の小ウィンドウ（profile.html）でダイアログを出す。
// バー自体は 36px しか無いので中には置けず、設定ウィンドウとも別にしてある
importButton.addEventListener('click', () => {
  tauriAPI.openProfileWindow('import').catch((e) => console.error('インポート画面を開けません:', e));
});
exportButton.addEventListener('click', () => {
  tauriAPI.openProfileWindow('export').catch((e) => console.error('エクスポート画面を開けません:', e));
});
