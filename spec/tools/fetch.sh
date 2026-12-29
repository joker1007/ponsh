#!/usr/bin/env bash
# Fetches the tools that crates/ponsh/tests/tools.rs sets up in a shell.
#
# usage: spec/tools/fetch.sh
#
# They go to target/tools and are not part of this repository. Each is one version, known
# by its checksum or commit, so that the tests see the same scripts on every machine. The
# programs are for Linux on x86_64. A tool that is there already is not fetched again.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
tools=$root/target/tools
if [ "$(uname -sm)" != 'Linux x86_64' ]; then
  echo "the tools are fetched as programs for Linux on x86_64, and this is $(uname -sm)" >&2
  exit 1
fi
mkdir -p "$tools/bin"
# The tests look for this file, so that they do not start with half of the tools.
rm -f "$tools/complete"
work=$(mktemp -d "$tools/fetching.XXXXXX")
trap 'rm -rf "$work"' EXIT

# have NAME VERSION: whether this version of a tool was fetched before.
have() {
  [ -e "$tools/bin/$1" ] || [ -d "$tools/$1" ] || return
  [ "$(cat "$tools/$1.version" 2> /dev/null)" = "$2" ]
}

# done_with NAME VERSION: the tool is complete.
done_with() {
  echo "$2" > "$tools/$1.version"
  echo "fetched $1 $2"
}

# download URL SHA256: leaves the file in $work/download.
download() {
  curl --fail --silent --show-error --location --retry 3 --output "$work/download" "$1"
  echo "$2  $work/download" | sha256sum --check --quiet -
}

# program NAME VERSION URL SHA256: a program alone in an archive, or as the file itself.
program() {
  local name=$1 version=$2 url=$3 sha256=$4
  if have "$name" "$version"; then return; fi
  download "$url" "$sha256"
  rm -rf "$work/unpacked"
  mkdir "$work/unpacked"
  case $url in
    *.tar.gz) tar -xzf "$work/download" -C "$work/unpacked" ;;
    *) mv "$work/download" "$work/unpacked/$name" ;;
  esac
  install -m 755 "$work/unpacked/$name" "$tools/bin/$name"
  done_with "$name" "$version"
}

# repository NAME VERSION URL COMMIT: the files of one commit.
repository() {
  local name=$1 version=$2 url=$3 commit=$4
  if have "$name" "$version"; then return; fi
  git init --quiet "$work/$name"
  git -C "$work/$name" fetch --quiet --depth 1 "$url" "$commit"
  git -C "$work/$name" -c advice.detachedHead=false checkout --quiet FETCH_HEAD
  rm -rf "${tools:?}/$name"
  mv "$work/$name" "$tools/$name"
  done_with "$name" "$version"
}

github=https://github.com
program zoxide 0.11.0 \
  $github/ajeetdsouza/zoxide/releases/download/v0.11.0/zoxide-0.11.0-x86_64-unknown-linux-musl.tar.gz \
  566b8401ac2bf1bb8e3c7f823fc7061624b86ad330862ba99bcebd478dce19b0
program navi 2.24.0 \
  $github/denisidoro/navi/releases/download/v2.24.0/navi-v2.24.0-x86_64-unknown-linux-musl.tar.gz \
  f334047479241f7c8b48d091f4e814dcc798a51a74dfd04ee63cbf67e8c921ba
program direnv 2.38.2 \
  $github/direnv/direnv/releases/download/v2.38.2/direnv.linux-amd64 \
  148820a187930d36ca6a204504e5cdb30d8396cd1a97e64c3b3f10d793c11247
program fzf 0.77.0 \
  $github/junegunn/fzf/releases/download/v0.77.0/fzf-0.77.0-linux_amd64.tar.gz \
  20d43040c0e5f188a0c7b24590dd77b7a8ad511dadd37407312ecbdeb7a28831
program starship 1.28.1 \
  $github/starship/starship/releases/download/v1.28.1/starship-x86_64-unknown-linux-musl.tar.gz \
  e37c84a07c3ed34da273934c2474380ddac1f1c67a6593051e8a938b04e3e168
repository rbenv 1.3.2 $github/rbenv/rbenv 10e96bfc473c7459a447fbbda12164745a72fd37
repository nvm 0.42.0 $github/nvm-sh/nvm 2c3c81460220c3164d991cfcd68f130dc85e25e2

if ! have sdkman 5.24.1; then
  download $github/sdkman/sdkman-cli/releases/download/5.24.1/sdkman-cli-5.24.1.zip \
    4f81e288a7fa11708546253a8f551a4612b4444816360e7494831b7d370ac18c
  unzip -q "$work/download" -d "$work"
  rm -rf "$tools/sdkman"
  mv "$work/sdkman-5.24.1" "$tools/sdkman"
  done_with sdkman 5.24.1
fi
touch "$tools/complete"
