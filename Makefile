# Builds and installs ponsh.
#
#   make              the release build: target/release/ponsh
#   make pgo          the build with profile-guided optimization: target/pgo/release/ponsh
#   make install      installs the release build as $(PREFIX)/bin/ponsh
#   make install-pgo  installs the build with profile-guided optimization there
#   make check        what a change has to pass
#
# The build of `make pgo` runs the loops of the interpreter a quarter to two fifths faster
# (docs/design.md, 10.7). It needs llvm-profdata: rustup component add llvm-tools

PREFIX ?= $(HOME)/.local

.PHONY: release pgo install install-pgo check

release:
	cargo build --release --package ponsh

pgo:
	bench/build-pgo.sh

# install(1) puts a new file in place of the old one, so shells that run it go on.
install: release
	install -Dm755 target/release/ponsh $(DESTDIR)$(PREFIX)/bin/ponsh

install-pgo: pgo
	install -Dm755 target/pgo/release/ponsh $(DESTDIR)$(PREFIX)/bin/ponsh

check:
	cargo fmt --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace
