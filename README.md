# minimum-viewer

Rust 製の CUI ファイルビューワー。SuperFile 風の 1 カラム UI と Helix 風の `:` コマンドモードに対応。

UI改善時の用語統一は [UI名称ガイド](docs/ui-naming.md) を参照してください。

## 開発環境 (Nix + direnv)

```bash
direnv allow   # 初回のみ
cargo build
cargo run
```

## テスト / ビルド実行ルール

このリポジトリでは、環境差分を避けるため Nix 経由で実行します。

```bash
make test   # nix develop -c cargo test
make build  # nix develop -c cargo build
make run    # nix develop -c cargo run
```

## 操作

- **j / k** (または ↑↓): 選択移動
- **Enter**: ディレクトリに入る / ファイルを `$EDITOR` で開く
- **Delete / Backspace**: 親ディレクトリに移動（親がない場合はステータス表示）
- **/**: ファイル一覧フィルタモードに入る
- **:** : コマンドモードに入る
- **!** : シェル1行実行モードに入る
- **e**: 選択中のファイル/ディレクトリを `$EDITOR` で開く
- **n**: ファイル/ディレクトリを新規作成（名前入力。先頭に `/` でディレクトリ）
- **m**: Browse の `Status Bar` を展開/折りたたみ（詳細メタデータの表示切替）
- **M** (Shift+m): 選択中のファイルを Markdown viewer で開く（デフォルト: `treemd`、`config.toml` で変更可能）
- **q**: 終了
- シンボリックリンクを `Enter` した場合は参照先に対して処理される
  - ディレクトリリンク: 参照先ディレクトリ（実体パス）に移動
  - ファイルリンク: 通常ファイルと同じく `$EDITOR` で開く
  - 壊れたリンク: エラーメッセージを表示して処理を中断

### フィルタモード

- `/` のあとに文字を入力すると、ファイル/ディレクトリ名で部分一致フィルタ
- 大文字小文字は無視される
- `..` は常に表示される
- **Enter**: フィルタを保持したまま Browse に戻る
- **Esc**: フィルタをクリアして Browse に戻る
- ディレクトリ移動（`Enter` / `Delete` / `Backspace` / `cd`）時はフィルタが自動解除される

### コマンドモード

- `:` のあとにキーワードを入力すると候補が絞り込まれる
- **Tab / Shift+Tab**: 候補選択（前後循環）
- **Enter**: 選択したコマンドを実行
- **Esc**: コマンドモードを抜ける
- 利用可能コマンド: `quit` (`q`), `cd`, `mkdir`, `delete`, `rename`, `yank` (`y`), `help` (`?`), `markdown` (`md`)
- `cd` は `cd`（選択ディレクトリへ移動）または `cd <path>`（絶対/相対/`~`対応）
- `mkdir` は `mkdir <directory_name>` のみ対応（単一トークン）
- `delete` は `delete [path]`。引数なし時は選択中エントリを対象にする
  - ファイル削除は即時実行、ディレクトリ削除は確認ポップアップで `y/N`
- `rename` は `rename <new_name>`。選択中エントリ名を同一ディレクトリ内で変更
- `yank` は `yank [path]`。選択中エントリ（または指定パス）をクリップボードへコピー
  - 手元: macOS は `pbcopy`、Linux は `wl-copy` / `xclip` / `xsel` / `pbcopy` を順に試み、どれも使えなければ OSC 52 でターミナルへ送る
  - SSH 中: リモート側のクリップボードではなく手元に届くよう、最初から OSC 52 でターミナルへ送る（ターミナルが使えないときだけ上のコマンドを試す）
  - tmux 中で OSC 52 を使うときは、`tmux load-buffer -w` と、パススルーで包んだ OSC 52 の両方を送る
  - OSC 52 は外側のターミナルが対応している必要がある（Ghostty、kitty、WezTerm など。iTerm2 は設定でクリップボードへの書き込みを許可する。macOS の Terminal.app は非対応）
  - tmux で届かないときは、`~/.tmux.conf` に次のどちらかを足して tmux を起動し直す
    - `set -as terminal-features ',<外側のTERM>:clipboard'`（`TERM` が `xterm*` 以外のとき）
    - `set -g allow-passthrough on`（tmux 3.3 以降）

### 作成モード（`n`）

- `n` で Browse モードから作成フローを開始
- 選択中エントリの直下に名前入力欄が表示される
- 名前の先頭に `/` をつけるとディレクトリ、それ以外はファイルとして作成
- **Enter**: 作成して Browse に戻る
- **Esc**: キャンセルして Browse に戻る
- コマンドモードの `mkdir` はディレクトリ専用。`n` は Browse からワンキーでファイル/ディレクトリ両方を作成可能

### シェルモード

- `!` のあとに1行コマンドを入力
- **Enter**: `$SHELL -lc` で実行（`SHELL` 未設定時は `/bin/sh -lc`）
- 実行後、結果はポップアップ表示（**Enter/Esc** で閉じる）

## 環境変数

- `MINIMUM_VIEWER_CWD`: アプリ内の現在ディレクトリ
- 起動時とディレクトリ移動時（`Enter` / `cd`）に更新される
- 親シェルには伝播せず、アプリプロセス内でのみ有効
- `MINIMUM_VIEWER_CONFIG`: 設定ファイルのパスを明示する（未指定時は XDG パスを利用）
- `MINIMUM_VIEWER_LAST_DIR`: `cd_on_quit` で使うコマンドファイルのパスを明示する
  - 未指定時は `${XDG_STATE_HOME:-$HOME/.local/state}/mmv/lastdir` を利用
- `EDITOR`: `e` キーバインドで利用するエディタ。未設定時はエラー表示

`XDG_CONFIG_HOME` は `config.toml` の配置にのみ使い、`lastdir` には使いません。

## `cd_on_quit` 用の shell wrapper

`cd_on_quit` はデフォルトで `true` です（無効化するには `cd_on_quit = false`）。
`cd_on_quit = true` のとき、`mmv` は終了時に `cd -- '...'` コマンドを `lastdir` ファイルへ書き込みます。
wrapper は終了コードが 0 のときだけ `lastdir` ファイルを `. (source)` してから削除します（非0終了時は親シェルのディレクトリを変更しません）。

`~/.zshrc` か `~/.bashrc` に次を追加してください。

```bash
mmv() {
  local lastdir="${MINIMUM_VIEWER_LAST_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/mmv/lastdir}"

  command mmv "$@"
  local exit_code=$?

  if [ "$exit_code" -eq 0 ] && [ -f "$lastdir" ]; then
    . "$lastdir"
    rm -f "$lastdir"
  fi

  return "$exit_code"
}
```

設定ファイル例（`$XDG_CONFIG_HOME/mmv/config.toml` または `~/.config/mmv/config.toml`）:

```toml
cd_on_quit = true
markdown_viewer = "treemd"
```
