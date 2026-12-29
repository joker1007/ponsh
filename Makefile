# Builds, checks and measures ponsh. `make help` lists what there is.
#
# The build of `make pgo` runs the loops of the interpreter a quarter to two fifths faster
# (docs/design.md, 10.7). It needs llvm-profdata: rustup component add llvm-tools

PREFIX ?= $(HOME)/.local
# The name the results of a benchmark are kept under, in bench/results/.
LABEL ?= $(shell date +%Y-%m-%d)
# How often the interactive benchmark does each thing.
RUNS ?= 20

spec = target/release/ponsh-spec

.PHONY: help release release-mit pgo install install-pgo \
	install-man install-man-if-possible check fmt lint test spec spec-bash spec-completion doc man lean \
	bench bench-scripts bench-syscalls bench-interactive bench-summary

help: ## this list
	@awk -F ':.*## ' '/^[a-z-]+:.*## / { printf "  make %-18s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)
	@echo
	@echo "  PREFIX=$(PREFIX)  LABEL=$(LABEL)  RUNS=$(RUNS)"

release: ## the release build: target/release/ponsh
	cargo build --release --package ponsh

# Without the crate under the GPL that lays functions and jobs out as bash does, the
# shell is under the MIT license alone. It is built apart, as the spec cases expect the
# layout of bash.
release-mit: ## the build under the MIT license alone: target/mit/release/ponsh
	cargo build --release --package ponsh --no-default-features --target-dir target/mit

pgo: ## the build with profile-guided optimization: target/pgo/release/ponsh
	bench/build-pgo.sh

# install(1) puts a new file in place of the old one, so shells that run it go on.
install: release install-man-if-possible ## installs the release build as PREFIX/bin/ponsh, and the manual
	install -Dm755 target/release/ponsh $(DESTDIR)$(PREFIX)/bin/ponsh

install-pgo: pgo install-man-if-possible ## installs the build with profile-guided optimization there
	install -Dm755 target/pgo/release/ponsh $(DESTDIR)$(PREFIX)/bin/ponsh

install-man: man ## installs the manual pages under PREFIX/share/man
	install -d $(DESTDIR)$(PREFIX)/share/man/man1
	install -m644 target/man/*.1 $(DESTDIR)$(PREFIX)/share/man/man1

# The shell can be installed where there is nothing to make the manual with.
install-man-if-possible:
	@if command -v pandoc > /dev/null; then $(MAKE) --no-print-directory install-man; \
	else echo "pandoc is not installed: the manual pages are left out"; fi

check: fmt lint test doc spec ## all that a change has to pass

fmt: ## whether the code is formatted
	cargo fmt --check

# The second run is of the shell without the crate that is under the GPL.
lint: ## clippy, with warnings as errors
	cargo clippy --workspace --all-targets -- -D warnings
	cargo clippy --package ponsh --no-default-features -- -D warnings

# The tests of the pattern matcher against its model need `make lean` once; without the
# model they are skipped.
test: ## the tests of every crate
	cargo test --workspace

doc: ## the documentation, with warnings as errors
	RUSTDOCFLAGS='-D warnings' cargo doc --no-deps

# That the pages name every builtin and option is one of the tests.
man: $(patsubst docs/man/%.md,target/man/%.1,$(wildcard docs/man/*.md)) ## makes the manual pages of docs/man: target/man (needs pandoc)

target/man/%.1: docs/man/%.md docs/man/man.lua
	@mkdir -p $(@D)
	pandoc --standalone --from markdown-smart --to man --lua-filter docs/man/man.lua --output $@ $<

$(spec): FORCE
	cargo build --quiet --release --package ponsh-testkit --bin ponsh-spec

spec: release $(spec) ## the spec cases, run by the release build
	$(spec) --shell $(CURDIR)/target/release/ponsh spec/*/*.test.sh

spec-bash: $(spec) ## the spec cases, run by bash, which they describe
	$(spec) --shell bash spec/*/*.test.sh

# Not part of `make check`: it fetches the package and the tools of its tests, and what
# it finds depends on the commands the machine has.
spec-completion: release ## the tests of bash-completion, compared with bash
	spec/bash-completion/run.sh

lean: ## checks the proofs in formal/ and builds the model the tests use
	cd formal && lake build

bench: bench-scripts bench-syscalls bench-interactive bench-summary ## every benchmark, kept as LABEL

bench-scripts: release ## times the scripts of bench/scripts in every shell
	bench/run-scripts.sh $(LABEL)

bench-syscalls: release ## counts the system calls of starting each shell
	bench/run-syscalls.sh $(LABEL)

# The shell under test reads and may tidy its history: it gets a copy of the real one.
bench-interactive: release ## times prompts, keys and completion through a pty
	@history=$$(mktemp); trap 'rm -f "$$history"' EXIT; \
	real=$${PONSH_HISTFILE:-$${XDG_DATA_HOME:-$$HOME/.local/share}/ponsh/history}; \
	if [ -f "$$real" ]; then cp "$$real" "$$history"; fi; \
	PONSH_HISTFILE=$$history bench/run-interactive.sh $(LABEL) $(RUNS)

bench-summary: ## prints the results kept as LABEL
	bench/summarize.sh $(LABEL)

.PHONY: FORCE
FORCE:
