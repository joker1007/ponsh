# zsh の設定を ponsh へ移す例

`~/dotfiles/zsh` と `zshenv` にある設定を ponsh の書き方に直した例。`~/.config/ponsh/` に置くと読まれる。

| ファイル | 読まれるとき | 元の設定 |
|---|---|---|
| `env.ponsh` | 対話シェル。最初に読まれる (スクリプトの実行では読まない) | `zshenv` |
| `config.ponsh` | 対話シェル | `zsh/conf.d/sync/main.zsh`、`aliases.zsh` |
| `conf.d/*.ponsh` | 対話シェル。名前の順 | `zsh/conf.d/defer/*.zsh` |

## 書き換えるところ

ponsh は bash 互換なので、zsh だけの書き方は直す。`ponsh --lint ファイル` が該当箇所を挙げる。

| zsh | ponsh |
|---|---|
| `typeset -U path; path=(~/bin(N-/) $path)` | `path prepend ~/bin` (あるディレクトリだけ足し、重複を消す) |
| `eval "$(rbenv init - zsh)"` | `eval-cached rbenv init - bash` (出力をキャッシュする) |
| `alias -g G='\| grep'` | `abbr -g G='\| grep'` (入力中に展開される) |
| `alias -g ...='../..'` | `abbr -g ...='../..'` |
| `setopt autocd autopushd pushdminus pushdignoredups` | そのまま書ける |
| `alias 1='cd -1'`、`alias -- -='cd -'` | そのまま書ける |
| `add-zsh-hook chpwd 関数` | そのまま書ける (`hook add chpwd 関数` と同じ) |
| `zshaddhistory() { ... }` | 関数を `hook add addhistory 関数` で登録する |
| `zle -N 関数; bindkey '\eg' 関数` | そのまま書ける |
| `fc -l -n 1` | `history` の出力から番号を取る |
| `コマンド &!` | `{ コマンド & } 2> /dev/null; disown` (波括弧ごと標準エラーを捨てないと「[1] PID」が出る) |
| `zsh-defer source ファイル` | そのまま書ける (`defer` と同じ。プロンプトの後、キー入力の合間に実行する) |
| `$var` (分割されない) | `"$var"` (bash は空白で分割する) |
| `${(z)var}`、`*(N-/)`、`print -r` | `read -ra`、`[[ -d ]]`、`printf` |
