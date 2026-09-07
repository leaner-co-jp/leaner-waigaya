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
const tabsEl = document.getElementById('tabs') as HTMLDivElement;
const addTabButton = document.getElementById('add-tab') as HTMLButtonElement;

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

// タブ。webview は1つだけで、切り替えはそのタブの URL への遷移（Rust 側）。
// 見出しは、人が付けた名前 → ページの <title> → URL のホスト名、の順で使う
function tabLabel(title: string, url: string, documentTitle = ''): string {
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
function applyFavicon(img: HTMLImageElement, url: string) {
  const origin = originOf(url);
  const set = (dataUrl: string | null) => {
    if (dataUrl) {
      img.src = dataUrl;
      img.classList.remove('blank');
    } else {
      img.removeAttribute('src');
      img.classList.add('blank');
    }
  };
  if (!origin) return set(null);
  if (favicons.has(origin)) return set(favicons.get(origin) ?? null);
  set(null);
  tauriAPI
    .getFavicon(url)
    .then((dataUrl) => {
      favicons.set(origin, dataUrl);
      // 取れるまでにタブが描き直されていても、同じオリジンの img が生きていれば差し替える
      if (img.isConnected) set(dataUrl);
      else showTabs(currentTabs);
    })
    .catch(() => favicons.set(origin, null));
}

let currentTabs: BrowserTabs = { pages: [], active: 0 };
function showTabs(tabs: BrowserTabs) {
  currentTabs = tabs;
  tabsEl.textContent = '';
  const single = tabs.pages.length === 1;
  tabs.pages.forEach((page, index) => {
    const tab = document.createElement('div');
    tab.className = 'tab' + (index === tabs.active ? ' active' : '') + (single ? ' single' : '');
    tab.title = page.url;

    const icon = document.createElement('img');
    icon.className = 'favicon blank';
    icon.alt = '';
    icon.draggable = false;
    applyFavicon(icon, page.url);
    tab.appendChild(icon);

    const label = document.createElement('span');
    label.className = 'label';
    label.textContent = tabLabel(page.title, page.url, page.documentTitle);
    tab.appendChild(label);

    const close = document.createElement('button');
    close.className = 'close';
    close.textContent = '×';
    close.title = 'タブを閉じる';
    close.addEventListener('click', (e) => {
      e.stopPropagation();
      tauriAPI.closeBrowserTab(index).catch((err) => console.error('タブを閉じられません:', err));
    });
    tab.appendChild(close);

    tab.addEventListener('click', () => {
      if (index !== tabs.active) {
        tauriAPI.selectBrowserTab(index).catch((err) => console.error('タブ切替に失敗:', err));
      }
    });
    // ダブルクリックで見出しをその場で書き換える
    tab.addEventListener('dblclick', () => {
      const field = document.createElement('input');
      field.className = 'rename';
      field.value = page.title;
      field.placeholder = tabLabel('', page.url, page.documentTitle);
      let done = false;
      const finish = (commit: boolean) => {
        if (done) return;
        done = true;
        if (commit) {
          tauriAPI.renameBrowserTab(index, field.value).catch((err) => console.error('タブ名の変更に失敗:', err));
        } else {
          label.hidden = false;
          field.remove();
        }
      };
      field.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') finish(true);
        if (e.key === 'Escape') finish(false);
        e.stopPropagation();
      });
      field.addEventListener('blur', () => finish(true));
      field.addEventListener('click', (e) => e.stopPropagation());
      label.hidden = true;
      tab.insertBefore(field, close);
      field.focus();
      field.select();
    });
    tabsEl.appendChild(tab);
  });
  tabsEl.querySelector('.tab.active')?.scrollIntoView({ inline: 'nearest', block: 'nearest' });
}

addTabButton.addEventListener('click', () => {
  tauriAPI.addBrowserTab().catch((err) => console.error('タブ追加に失敗:', err));
});
tauriAPI.onBrowserTabsChanged((tabs) => {
  showTabs(tabs);
  showUrl(tabs.pages[tabs.active]?.url ?? '');
});
