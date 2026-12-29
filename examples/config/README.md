# An example configuration

To start from it, copy the files to `~/.config/ponsh/`:

```sh
mkdir -p ~/.config/ponsh
cp -rn examples/config/{env.ponsh,config.ponsh,conf.d} ~/.config/ponsh/
```

| File | What is in it |
|---|---|
| `env.ponsh` | Environment variables and `PATH`. Read first, by interactive shells and login shells. |
| `config.ponsh` | Options, history, keys, aliases, abbreviations, and programs that hook into the shell. |
| `conf.d/*.ponsh` | Read after `config.ponsh`, in order of name. `fzf.ponsh` has widgets around [fzf](https://github.com/junegunn/fzf). |

Programs that are not installed are passed over.

## Coming from zsh

ponsh is compatible with bash, so what only zsh understands has to be rewritten.
`ponsh --lint file...` finds it.

| zsh | ponsh |
|---|---|
| `typeset -U path; path=(~/bin(N-/) $path)` | `path prepend ~/bin`, which adds only directories that exist, and each once |
| `eval "$(zoxide init zsh)"` | `eval-cached zoxide init bash`, which keeps the output |
| `alias -g G='\| grep'` | `abbr -g G='\| grep'`, which expands while you type |
| `setopt autocd autopushd pushdminus pushdignoredups` | the same |
| `add-zsh-hook chpwd function` | the same, or `hook add chpwd function` |
| `zshaddhistory() { ... }` | a function given to `hook add addhistory` |
| `zle -N function; bindkey '^g' function` | the same |
| `fc -l -n 1` | `history`, without the numbers |
| `command &!` | `{ command & } 2> /dev/null; disown` |
| `zsh-defer source file` | the same, or `defer source file` |
| `$var`, which is not split | `"$var"`, as bash splits it at blanks |
| `${(z)var}`, `*(N-/)`, `print -r` | `read -ra`, `[[ -d ]]`, `printf` |
