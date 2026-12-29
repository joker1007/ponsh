# License

ponsh is under two licenses, by directory. They are not a choice between the two.

| What | License | Text |
|---|---|---|
| `crates/ponsh-bashfmt/` | GPL-3.0-or-later | [LICENSE-GPL-3.0](LICENSE-GPL-3.0) |
| everything else | MIT | [LICENSE-MIT](LICENSE-MIT) |

Parts of `ponsh-bashfmt` were written after the source of GNU Bash, which is under the
GPL.

What a binary is under depends on whether that crate is linked into it:

| Build | License of the binary |
|---|---|
| the default (`make release`, `make pgo`) | GPL-3.0-or-later |
| without the feature `bash-format` (`make release-mit`) | MIT |

`ponsh --version` says which of the two a binary is.
