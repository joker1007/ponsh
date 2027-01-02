# ponsh の開発

zsh で使っていた機能と補完の水準を保ったまま、zsh より桁違いに速い対話シェルを Rust で作る。言語は bash 互換 (POSIX を含む)。

- 設計とその理由: `docs/design.md`
- 残っている作業と提案: [GitHub の issue](https://github.com/joker1007/ponsh/issues)
- 使い方: `README.md` と `docs/man/`

作者とのやり取り、issue、`docs/design.md` は日本語。コード、コード内のコメント、コミット、PR、README、man ページは平易な英語。

## 進め方

1. **`main` に直接 push しない**。最新の `origin/main` からブランチを切り、PR にする。マージは作者が行う。
2. 失敗するテストを先に書いてから直す。
3. `make check` を通し、下の「変更の種類ごとの確認」をする。
4. `/rust-review` スキルで、実装した本人とは別のエージェントにレビューさせ、指摘を直す。書くときは `rust-best-practices` スキルに従う。スキルは `skills-lock.json` で管理し、リポジトリには置いていない。
5. Conventional Commits でコミットする (`fix: ...`、`feat(complete): ...`。件名は英語の小文字始まり)。
6. PR の CI (`check`、`lean`、`tools`) を確かめる。ruleset の必須は `check` と `lean`。

- 独立した作業は worktree を分けて並列に進める。Herdr の中 (`HERDR_ENV=1`) では `git worktree add` でなく `herdr worktree create --workspace <id> --branch <名前> --base origin/main --no-focus` で作る。マージされたブランチと worktree は、承認を求めずに消してよい。消す前に、未マージのコミットと未コミットの変更がないことを確かめる。
- 作者は rebase でマージすることが多い。PR のブランチは merge commit でなく rebase で更新し、`--force-with-lease` で push する。

### 確認にかける時間

作業時間のほとんどは、実行の待ち時間になる。確認の質を落とさずに減らす。

- **作業の途中**は、関係するテストだけを流す。`make check` はコミットの前に 1 回流す。
- **自作のスクリプトでの bash との比較**は、3,000 件ほどから始める。説明のつかない違いが出たときだけ増やす。
- **範囲を広げない**。頼まれた範囲の外で見つけた違いは、その変更で悪くなったものだけを直し、残りは issue の案として報告する。
- **ブランチでのファジング**は、変更に関係するものだけを 60 秒ほど流す。長いものは、マージのあとに最新の `main` でまとめて 1 回流す。
- **`make bench` の全項目**は、性能に関わる変更のときだけ流す。ほかの変更では、関係する項目だけを前後で比べる。
- **レビュー**では、実装した側が通した `make check` などの全テストを流し直さない。差分を読むことと、怪しい所の再現に絞る。
- **直しが小さいときの再レビュー**は、直した部分とその影響に絞って頼む。
- **まれにしか起きない不具合 (競合、シグナル) の再現試験は減らさない**。直す前と後で同じ回数を流し、起きた回数を比べる。
- 並列に進めるときは、計測中にほかのビルドやテストを流さない (結果が揺れる)。計測は短くまとめる。

### リリース

1. ワークスペースの `Cargo.toml` の `version` を上げる PR を出す (`Cargo.lock` と `crates/ponsh-syntax/fuzz/Cargo.lock` も変わる)。次の版を先取りして `-dev` などを付けることはしない。
2. マージ後の `main` の CI が通ったら、そのコミットに `v` を付けない注釈付きタグを打って push する (`git tag -a 0.1.0 -m "ponsh 0.1.0"`)。軽量タグは `ponsh --version` が見ない。
3. バイナリは配らない。

### issue の使い方

- 残した作業、見つけた不具合、提案は、`docs/design.md` や会話の中に残さず issue にする。書く前に同じものがないか探す。
- bash との違いは、再現するスクリプトと、bash と ponsh それぞれの結果を書く。
- 直す PR の本文に `Closes #番号` と書く。一部だけ直したときは、issue の本文から直した分を消す。
- ラベル: `bash-compat` (bash との違い)、`performance`、`interactive` (行エディタ、補完、プロンプト、履歴)、`testing`、`needs-decision` (やるかどうかが決まっていない)。
- リポジトリは公開されている。個人の設定、パス、履歴、鍵を issue や PR に書かない。

### docs/design.md の書き方

いまの設計と理由だけを書く。経過、「修正済み」の記録、残作業は書かない (git の履歴と issue にある)。設計を変える PR で一緒に直す。計画だけで実装していないものを、あるように書かない。

## コマンド

`make help` で全部出る。

| | |
|---|---|
| `make check` | 変更が通すべきもの (fmt、clippy、テスト、doc、man、spec) |
| `make spec-bash` | 同じ spec を bash で流す。spec を足したら必ず通す |
| `make fail-calls` | 短いコマンドの中で、決めた種類のシステムコールを順に失敗させる。リダイレクト、パイプ、fork、読み書きを変えたら流す。strace がないと何も試さずに通る |
| `make fuzz-diff FUZZ_TIME=秒 JOBS=並列 [SEED=番号]` | 作ったスクリプトを bash と比べる。違いが見つかると失敗で終わる |
| `make fuzz-keys FUZZ_TIME=秒 JOBS=並列 [SEED=番号]` | 作った操作列を端末で打ち、シェルの状態を調べる。不具合が見つかると失敗で終わる |
| `make fuzz FUZZ_TIME=秒` | 構文解析器のファジング |
| `make spec-tools` / `make spec-completion` | 外部ツールの初期化 / bash-completion のテスト (取得にネットワークが要る) |
| `make spec-suites` | bats-core、ble.sh、modernish のテストスイートを、コンテナの中で bash と ponsh に流して比べる (podman とネットワークが要る。2 分ほど)。直したら `spec/suites/run.sh --update` で一覧を縮める |
| `make lean` | 証明の検査。モデルがないと、照合のテストは何も比べずに通る |
| `make bench LABEL=名前` / `make bench-summary LABEL=名前` | 計測 / 表示。測るのは ponsh だけ。`BENCH_SHELLS=all` で zsh、bash、dash も測る |
| `make bench-compare BASE=前の名前 LABEL=今の名前` | 2 つの計測の比較。遅くなったものに `SLOWER` が付く |
| `make man` | `docs/man/*.md` から `man/*.1` を作る |

## 変更の種類ごとの確認

- **言語やビルトイン**: `spec/bash/` に話題ごとのファイルでケースを足し、ponsh と bash の両方で通す。行番号や行の切り方に依存するものは `line-sensitive.test.sh` に置く。`spec/differ/known.txt` の項目を直したら、そこから消す。
- **オプション、ビルトイン、ウィジェットの追加**: `docs/man/*.md` を直して `make man` し、両方コミットする (書き忘れるとテストが落ちる)。
- **速い経路 (fork の省略など)**: `crates/ponsh/tests/processes.rs` にプロセスの数のテストを足す。出力だけでは、経路が使われなくなったことに気づけない。
- **性能に関わる場所**: 変更の前後を同じマシンで `make bench` し、`make bench-compare` で比べる。ほかのシェルは変更の前後で変わらないので測らない (`BENCH_SHELLS=all` は、シェルどうしを比べる表を作り直すときだけ)。実時間で判断し、命令数は、時間の差が揺れなのか仕事が増えたのかを見分けるのに使う。worktree で測るときは、`BENCH_RESULTS` に本体の `bench/results` を指定すると前の結果と比べられる。機能を使わないスクリプトの費用を増やさない。
- **シグナルや待ち合わせ**: 1 回動いただけでは足りない。シグナルの時機をランダムにして数百回以上流す (`make fuzz-keys`)。`fork` した子に状態 (トラップ、保留中のシグナル、fd) が残らないかも見る。
- **pty のテスト**: CI は遅い。決まった時間だけ待つのでなく、画面に現れるはずのものを待ってから次のキーを送る (補完は `Terminal::complete`)。
- **マージの衝突を直したあと**: 自動で解決されたものも `cargo fmt --check` とビルドで確かめる。

## コードの約束

- `unsafe` は `ponsh-sys` だけに置き、`// SAFETY:` を付ける。
- 仕事をするスレッドを増やさない。fork した子でデッドロックするため。tokio も使わない。
- 依存を足す前に、得られるものを測る。
- 公開する関数に `bool` の引数を作らない (enum か、別の関数にする)。
- 値とスクリプトはバイト列。UTF-8 と決めつけない。

## ライセンス

- 全体は MIT、`crates/ponsh-bashfmt` だけ GPL-3.0-or-later。
- MIT の側を書くときに bash のソースを読まない。動作の観察だけを頼りにする。レビューや調査を別のエージェントに頼むときも、そう伝える。
- bash と zsh のマニュアルの文章を写さない。man ページは実装から書き起こす。

## 安全のための注意

- **対話シェルを手で動かすときは、本物のホームを使わない**。`-i`、`-l`、`history`、`fc` は、作者の本物の履歴 (`~/.local/share/ponsh/history`) と設定に触れる。必ず次の形で動かし、別のエージェントに頼むときもこの決まりを伝える。
  ```sh
  env -i PATH=/usr/bin:/bin HOME=<一時ディレクトリ> PONSH_HISTFILE=<一時ファイル> TERM=xterm <ponsh>
  ```
- `~/.config/ponsh/local/` と `~/.zshrc` などの個人の設定には秘密が入っている。値を表示したり、コミットしたりしない。
- 終わらないスクリプトを作りやすいので、外部コマンドと試験には必ず `timeout` を付ける。
- 止めてよいプロセスは、自分が起動したものだけ。作者はこのシェルをログイン中に使っているので、名前でまとめて止めない (`pkill ponsh` など)。`kill 0` や `kill -1` の試験は、別のセッションの中で行う。
- 一時ファイルは終わったら消す。
