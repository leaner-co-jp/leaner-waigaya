# Leaner Waigaya

Slack の特定のチャンネルの会話をデスクトップに透過表示させて、チームの「わいわいがやがや」した雰囲気を感じられるようにするデスクトップアクセサリです。

## 主な機能

- 指定した Slack チャンネルのメッセージをリアルタイムで表示
- ブラウザ（Notion など）と Slack 表示を1つのウィンドウで組み合わせて表示
- 複数チャンネルの監視に対応
- カスタム絵文字の表示
- スレッド返信の親メッセージ表示
- アプリ起動時の自動アップデートチェック

## 技術スタック

- **バックエンド**: Rust + Tauri v2
- **フロントエンド**: React + TypeScript + Vite
- **Slack連携**: OAuth（PKCE）で取得したユーザートークンによる Web API ポーリング

## Slack アプリの準備（管理者向け）

利用者は「Slack でサインイン」ボタンを押してブラウザで許可するだけで使えます。そのために Leaner のワークスペースに Slack アプリを1つ用意します。

1. [api.slack.com/apps](https://api.slack.com/apps) でアプリを作成する（配布はしない。ワークスペース内部のアプリとして使うと `conversations.history` の Tier 3 レート制限がそのまま使える）
2. **OAuth & Permissions** で **PKCE を有効化**する（この操作は元に戻せない）
3. 同じ画面の Redirect URLs に次の2つを登録する
   - `http://localhost:41955/oauth/callback`
   - `http://localhost:41956/oauth/callback`
4. User Token Scopes に次を追加する: `channels:read` `groups:read` `channels:history` `groups:history` `reactions:read` `users:read` `emoji:read` `files:read`
5. **Basic Information** の Client ID を利用者に渡す。渡し方は次の「設定のインポート」が基本で、ビルドに埋め込むこともできる（ローカルは `.env.example` を `.env` にコピーして `WAIGAYA_SLACK_CLIENT_ID` を書く。`.env` は git 管理外。GitHub Actions ではリポジトリ変数 `WAIGAYA_SLACK_CLIENT_ID`）。設定 JSON の値が優先で、無ければビルド埋め込みの値を使う。動かす側の固有情報なのでコードベースには含めない

トークンローテーションが有効な場合、アプリが自動でリフレッシュします。30日以上起動しなかった場合は再サインインが必要です。

## 設定のインポート / エクスポート（管理者向け）

利用者ごとに Client ID・監視チャンネル・固定タブを手で入れなくて済むように、設定を1つの JSON にして配れます。利用者はアプリメニュー（画面左上の「Leaner Waigaya」）の「設定をインポート...」を選び、開いたダイアログに貼るだけです。配る側は同じメニューの「設定をエクスポート...」で JSON の内容を確認してコピーできます。サインイン前でも適用でき、あとから「Slack でサインイン」すればチャンネル名が埋まって受信が始まります。

```json
{
  "version": 1,
  "slackClientId": "1234567890.1234567890",
  "channels": ["C0123ABCDEF", "C0456GHIJKL"],
  "pinnedTabs": [
    { "title": "Notion", "url": "https://www.notion.so/leaner/xxxx" }
  ],
  "layoutMode": "split",
  "display": { "zoom": 1.2 }
}
```

- `channels` はチャンネル ID（Slack でチャンネル名 → 「チャンネル詳細」の最下部）。名前ではなく ID を書く
- `pinnedTabs` はアドレスバー左側に並ぶ固定タブになる（再起動しても残るタブ。普通のタブは再起動で消える）。インポートすると今の固定タブを丸ごと置き換え、先頭を開く（普通のタブはそのまま）。`title` は省略でき、空ならページのタイトルかホスト名で表示する。旧形式の `bookmarks` / `pages` も同じものとして読める。手で固定するにはタブを右クリック（またはホバーで出る ⋯）→「タブを固定」
- `layoutMode`（`float` / `split`）と `display` は省略可。省略した項目は変えない
- `display.zoom` は文字の大きさの倍率（0.7〜2.0、1.0 が等倍）。ブラウザのページと Slack 表示の両方に効く。メニュー「表示」（⌘+ / ⌘− / ⌘0）で変えたものと同じ値。旧形式の `"fontSize": 17`（px）も読め、17px を等倍として倍率に直す
- 自分の設定を元に作るなら、「設定をエクスポート...」で今の値を JSON として取り出せる。トークンや窓の位置、普通のタブは含まれない
- JSON に含めた Client ID の Slack アプリには、上の Redirect URLs が登録されている必要がある

## 開発方法

### 前提条件

- [Node.js](https://nodejs.org/) v20 以上
- [Rust](https://www.rust-lang.org/tools/install) (最新の stable)
- [Tauri v2 の前提条件](https://v2.tauri.app/start/prerequisites/)

### セットアップ

```sh
npm install
```

### 開発サーバーの起動

```sh
cp .env.example .env   # 初回のみ。WAIGAYA_SLACK_CLIENT_ID を書く
npm run tauri:dev
```

`.env` に Client ID が無い場合は、設定 JSON で Client ID を入れれば「Slack でサインイン」が使えます。`.env` を変えたら Rust が再ビルドされます。

### ビルド

```sh
npm run tauri:build
```

## 自動アップデート

アプリ起動時に GitHub Releases から最新バージョンを自動チェックします。新しいバージョンがある場合はそのままダウンロードして適用し、自動で再起動します。進捗は表示パネルの見出し下に出ます。

### リリース方法（開発者向け）

1. `src-tauri/tauri.conf.json` の `version` を更新
2. タグをプッシュしてリリースを作成
   ```sh
   git tag v1.1.0
   git push --tags
   ```
3. GitHub Actions が自動でビルド・署名・GitHub Release 作成・`latest.json` 生成を行います

### 署名キーのセットアップ（初回のみ）

```sh
npx tauri signer generate -w ~/.tauri/leaner-waigaya.key
```

生成された公開鍵は `src-tauri/tauri.conf.json` の `plugins.updater.pubkey` に設定済みです。秘密鍵とパスワードは GitHub Secrets に以下の名前で登録してください：

- `TAURI_SIGNING_PRIVATE_KEY` — 秘密鍵の内容
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — パスワード

## ダウンロードと実行方法

### 1. アプリケーションのダウンロード

1.  リポジトリの [Releases](https://github.com/leaner-co-jp/leaner-waigaya/releases) ページに移動します。
2.  最新のリリースから、お使いの OS に合ったインストーラーをダウンロードします。
    - macOS: `.dmg` ファイル
    - Windows: `.msi` または `.exe` ファイル

### 2. macOS での実行方法

macOS のセキュリティ機能（Gatekeeper）により、ダウンロードしたアプリケーションをそのままでは開けない場合があります。その場合は、以下の手順で実行してください。

1.  ダウンロードした zip ファイルを解凍します。
2.  ターミナルを開き、`cd`コマンドでアプリケーションが保存されているディレクトリに移動します。
    ```sh
    # 例：ダウンロードフォルダに保存した場合
    cd ~/Downloads/
    ```
3.  以下のコマンドを実行して、macOS の検疫属性を解除します。
    ```sh
    xattr -d com.apple.quarantine "Leaner Waigaya.app"
    ```
4.  これで、アプリケーションをダブルクリックで起動できるようになります。

### 3. Windows での実行方法

Windows のセキュリティ機能（SmartScreen）により、インストーラーの実行時に警告が表示されることがあります。

1.  ダウンロードした `.msi` または `.exe` インストーラーを実行します。
2.  「Windows によって PC が保護されました」という画面が表示された場合は、「詳細情報」をクリックします。
3.  次に表示される「実行」ボタンをクリックすると、インストールが開始されます。
