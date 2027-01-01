# Sugarplum's Rust code

The WindowServer replacement of [Sugarplum](https://github.com/SugarplumProject/sugarplum), which runs the macOS UI on Linux using [Darling](https://www.darlinghq.org/), and the programs that connect Apple's frameworks to it.

| Part | What it is |
| --- | --- |
| [`crates/windowserver`](crates/windowserver/), [`crates/windowserver-base`](crates/windowserver-base/) | `sugarplum-windowserver`, a Wayland compositor on [Smithay](https://github.com/Smithay/smithay) that answers the messages of Apple's SkyLight. The base crate has the state and the decisions, without I/O. |
| [`crates/skylight-protocol`](crates/skylight-protocol/) | Those messages as Rust types. What they mean is described in [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol). |
| [`crates/mach-relay`](crates/mach-relay/) | `sugarplum-mach-relay`, which runs inside Darling and passes Mach messages to the compositor over a socket |
| [`crates/render-server`](crates/render-server/) | `sugarplum-render-server`, which runs Apple's CoreAnimation render server inside Darling and draws the windows of all apps with it, into shared memory |
| [`crates/installer/cli`](crates/installer/cli/), [`crates/installer/setup`](crates/installer/setup/), [`crates/installer/apple-media`](crates/installer/apple-media/) | `sugarplum`, the program that sets Sugarplum up. It has the commands `setup`, `update`, `rollback`, `doctor` and `uninstall`, and `extract` for the test harness. `versions` and `switch` are for developers who have several versions installed, and are not in its help. A service does the work of a setup as root ([its progress](docs/SETUP_PROGRESS.md)). `apple-media` reads the installer and compares the files with pinned hashes. |
| The other crates | What these share: types, paths, the socket protocol, how frames are presented, keyboard layouts, logging, bindings to macOS |

The [API documentation](https://sugarplumproject.github.io/rust/) of all crates, private items included, is built from `main`. [`docs/IPC_CONTRACT.md`](docs/IPC_CONTRACT.md) says how the parts talk to each other, and [`docs/RUST_STYLE.md`](docs/RUST_STYLE.md) how the code is written.

## Building

```sh
nix develop                        # or direnv: Rust and the other tools
just build-windowserver            # the compositor for Linux x86_64, in Docker
just build-mach-o OUT              # the relay and the render server, on macOS with the Command Line Tools
just check                         # formatting, Clippy, tests, rustdoc and the other checks, on macOS
just test-linux                    # the compositor's Clippy, rustdoc and tests, in Docker
just install-git-hooks             # once per clone: the fast checks before a commit, Clippy before a push
just docs                          # the API documentation, into dist/docs, on macOS with Docker
```

[CI](.github/workflows/check.yml) runs `just check` and the compositor's checks, for every pull request and push to `main`. Only the tests of the macOS crates run on macOS; their Clippy and rustdoc run on Linux for the same target. If only Markdown files changed, it checks just the links.

[Renovate](.github/renovate.json5) opens pull requests for new versions of crates and GitHub Actions, on Mondays. Smithay, `skylight-idl`, `flake.lock` and the Docker images are updated by hand.

On Linux, `nix build` makes the compositor without Docker, and `scripts/check-linux.sh clippy` and `test` check it. To run it all with Apple's programs, use the [Sugarplum repository](https://github.com/SugarplumProject/sugarplum), which pins this one and has the test harness. Paths such as `harness/…`, `skylight-protocol/…`, `macos-internals/…` and `docs/ENVIRONMENT_VARIABLES.md` in the comments are in that repository.

## Changing a message

The tests in [`meta/tests/definitions/`](crates/skylight-protocol/meta/tests/definitions/main.rs) compare the types in `crates/skylight-protocol` with the definitions in [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol): where each field is, what it takes, and the bytes of every recorded message. `nix develop` names the folder with the definitions of the commit in `flake.lock` in `SUGARPLUM_HARNESS_MIG_DEFINITIONS`. Inside the Sugarplum repository, [`.envrc`](.envrc) names its checkout of `skylight-protocol` instead, for your shell and your editor. To change a definition and its type together:

1. Change the definitions in a checkout of `skylight-protocol`, and check them there with `just check`.
2. Build and test with its folder, which wins over the pinned one. The build [generates](#generated-code) the type from it. A request that has a type of our own is converted from the generated one, so change that conversion too. What the generator can't know, such as the Rust type for a new type of the definitions, it asks for, and that goes in `generate.toml`:
   ```sh
   export SUGARPLUM_HARNESS_MIG_DEFINITIONS=/path/to/skylight-protocol/definitions
   nix develop -c cargo test -p sugarplum-skylight-protocol --test definitions
   nix develop -c just check-quick
   ```
   What can't agree yet goes in `exceptions.rs` there, with the reason. A field has its name from the definition. Only `type`, which Rust can't have, is `kind`.
3. Push the definitions, lock their commit here, check again without the variable, and commit `flake.lock` with the change:
   ```sh
   unset SUGARPLUM_HARNESS_MIG_DEFINITIONS
   nix flake lock --override-input skylight-protocol github:SugarplumProject/skylight-protocol/COMMIT
   nix develop -c just check-quick
   ```

## Generated code

A build generates these from the definitions:

- the declarations of all messages. A request that [`generate.toml`](crates/skylight-protocol/generate.toml) says is `converted` has a type of our own, which is made from the generated one,
- the documentation of the messages, shared types and formats, which says as much as the book. A type that is written by hand takes its own with `#[doc = doc!(NAME)]`,
- the types of ids, quantities, enums and flags, with their constants, the structures that messages hold, and the constants of `FieldId`,
- the enums that decode the requests,
- the table of the server's routines.

The [build script](crates/skylight-protocol/build.rs) of a crate calls [`sugarplum-skylight-protocol-generator`](crates/skylight-protocol/generator/src/lib.rs), which writes to `OUT_DIR`. The `lib.rs` of the crate includes that once, as the private module `_generated`. It has the same modules as the crate, and each source file imports its own, such as `pub use crate::_generated::window::*;`. The generator reads the definitions with [`skylight-idl`](https://github.com/SugarplumProject/skylight-idl). So a build needs their folder, which the development shell has, with the table beside it.

`skylight-idl` is pinned to a commit in [`Cargo.toml`](Cargo.toml). For definitions that use something new of the language, change that commit too.

Cargo notices a changed file only by a newer mtime, which one that was copied or put back may not have. So the shell, `just` and `build-windowserver.sh` set `SUGARPLUM_BUILD_GENERATOR_HASH` to a hash of everything that the generated code depends on, and a build generates it again if that changes. [`generator-hash.sh`](scripts/generator-hash.sh) has the list of the files. The shell has the hash of when it was started, and Nix sees a new file only after `git add`. So start the shell again after you change one of these files, or plain `cargo` and `just` each build again what the other built.

The files are never committed. To read them, open the "Source" link of an item in the [API documentation](https://sugarplumproject.github.io/rust/), or run `nix develop -c just show-generated`, which writes them to `dist/generated`. `just check-quick` fails if a text of the definitions, how we know it or a value seen is in no Rust documentation, unless only the book describes it, because it has no type in Rust. It also fails if a setting in `generate.toml` is not needed, if no source file uses a generated text, imports a generated module or includes the generated files of its crate, or if one is committed.

## Issues

Issues are kept in one place, the [Sugarplum repository](https://github.com/SugarplumProject/sugarplum/issues). This repository has none of its own. In a commit message, name an issue in full: `SugarplumProject/sugarplum#128`. In older messages, `sugarplum#N` is an issue there.

## License

[Mozilla Public License 2.0](LICENSE).

_Not affiliated with, authorized, sponsored or endorsed by Apple Inc. macOS and SkyLight are Apple's. See [Legal](https://github.com/SugarplumProject/sugarplum/blob/main/docs/LEGAL.md)._
