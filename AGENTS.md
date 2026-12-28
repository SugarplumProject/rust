# AGENTS.md

Sugarplum's Rust code. Read [`docs/RUST_STYLE.md`](docs/RUST_STYLE.md) before writing Rust or editing a `Cargo.toml`.

This repository is usually checked out as the `rust/` submodule of the [Sugarplum repository](https://github.com/SugarplumProject/sugarplum). Its [AGENTS.md](https://github.com/SugarplumProject/sugarplum/blob/main/AGENTS.md) applies here too: roles, agent lock, consent before commits and pushes, VM tests, issues.

- Run everything through this repository's dev shell: `nix develop -c just …`. The hooks (`just install-git-hooks`) run `check-commit` before a commit and `clippy` before a push from macOS, and [CI](.github/workflows/check.yml) runs all of `just check` and the compositor's Clippy and tests on Linux. Look at CI after pushing. For an answer about the compositor sooner, run `just test-linux`.
- This repository must build and pass its checks alone. Nothing here may need a file of the Sugarplum repository.
- A build generates the declarations of the messages, much of their documentation and the table of routines ([how](README.md#generated-code)). They are never committed. Look at them with `just show-generated`, and change them in the definitions or in `crates/skylight-protocol/generate.toml`.
- Issues are only in the Sugarplum repository. Name them in full, in code and in commit messages: `SugarplumProject/sugarplum#128`.
