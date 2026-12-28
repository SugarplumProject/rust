# Sugarplum's Rust code

The WindowServer replacement of [Sugarplum](https://github.com/SugarplumProject/sugarplum), which runs macOS Big Sur's desktop and apps on Linux with [Darling](https://www.darlinghq.org/), and the programs that connect Apple's frameworks to it.

| Part | What it is |
| --- | --- |
| [`crates/windowserver`](crates/windowserver/), [`crates/windowserver-base`](crates/windowserver-base/) | `sugarplum-windowserver`, a Wayland compositor on [Smithay](https://github.com/Smithay/smithay) that answers the messages of Apple's SkyLight. The base crate has the state and the decisions, without I/O. |
| [`crates/skylight-protocol`](crates/skylight-protocol/) | Those messages as Rust types. What they mean is described in [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol). |
| [`crates/mach-relay`](crates/mach-relay/) | `sugarplum-mach-relay`, which runs inside Darling and passes Mach messages to the compositor over a socket |
| [`crates/layer-readback`](crates/layer-readback/) | A library that is inserted into each app and copies its windows' pixels into shared memory |
| The other crates | What these share: types, paths, the socket protocol, keyboard layouts, logging, bindings to macOS |

The [API documentation](https://sugarplumproject.github.io/rust/) of all crates, private items included, is built from `main`. [`docs/IPC_CONTRACT.md`](docs/IPC_CONTRACT.md) says how the parts talk to each other, and [`docs/RUST_STYLE.md`](docs/RUST_STYLE.md) how the code is written.

## Building

```sh
nix develop                        # or direnv: Rust and the other tools
just build-windowserver            # the compositor for Linux x86_64, in Docker
just build-mach-o OUT              # the relay and the readback library, on macOS with the Command Line Tools
just check                         # formatting, Clippy, tests, rustdoc and the other checks, on macOS
just test-linux                    # the compositor's Clippy, rustdoc and tests, in Docker
just install-git-hooks             # once per clone: the fast checks before a commit, Clippy before a push
just docs                          # the API documentation, into dist/docs, on macOS with Docker
```

[CI](.github/workflows/check.yml) runs `just check` and the compositor's checks, for every pull request and push to `main`. Only the tests of the macOS crates run on macOS; their Clippy and rustdoc run on Linux for the same target. If only Markdown files changed, it checks just the links.

[Renovate](.github/renovate.json5) opens pull requests for new versions of crates and GitHub Actions, on Mondays. Smithay, `flake.lock` and the Docker images are updated by hand.

On Linux, `nix build` makes the compositor without Docker, and `scripts/check-linux.sh clippy` and `test` check it. To run it all with Apple's programs, use the [Sugarplum repository](https://github.com/SugarplumProject/sugarplum), which pins this one and has the test harness. Paths such as `harness/…`, `skylight-protocol/…`, `macos-internals/…` and `docs/ENVIRONMENT_VARIABLES.md` in the comments are in that repository.

## Changing a message

The tests in [`meta/tests/definitions/`](crates/skylight-protocol/meta/tests/definitions/main.rs) compare the types in `crates/skylight-protocol` with the definitions in [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol): where each field is, what it takes, and the bytes of every recorded message. The declarations are generated from the definitions, into the files called `generated.rs`, except for those that [`generate.toml`](crates/skylight-protocol/generate.toml) says are written by hand, and `just check-quick` fails if one is not up to date. `nix develop` exports the definitions of the commit in `flake.lock` and names the file in `SUGARPLUM_HARNESS_MIG_DEFINITIONS`. To change a definition and its type together:

1. Export the changed definitions, in `skylight-protocol`: `just export > /tmp/definitions.json`.
2. Change the type, and test it with that file, which wins over the pinned one. `just generate` changes it, unless it is written by hand. What it can't know, such as the Rust type of a new field, it asks for, and that goes in `generate.toml`:
   ```sh
   SUGARPLUM_HARNESS_MIG_DEFINITIONS=/tmp/definitions.json nix develop -c just generate
   SUGARPLUM_HARNESS_MIG_DEFINITIONS=/tmp/definitions.json nix develop -c cargo test -p sugarplum-skylight-protocol --test definitions
   ```
   What can't agree yet goes in `exceptions.rs` there, with the reason, and a new name of a field in `generate.toml`.
3. Push the definitions, lock their commit here, and commit `flake.lock` with the type and the generated files:
   ```sh
   nix flake lock --override-input skylight-protocol github:SugarplumProject/skylight-protocol/COMMIT
   ```

## Issues

Issues are kept in one place, the [Sugarplum repository](https://github.com/SugarplumProject/sugarplum/issues). This repository has none of its own. In a commit message, name an issue in full: `SugarplumProject/sugarplum#128`. In older messages, `sugarplum#N` is an issue there.

## License

[Mozilla Public License 2.0](LICENSE).

_Not affiliated with, authorized, sponsored or endorsed by Apple Inc. macOS and SkyLight are Apple's. See [Legal](https://github.com/SugarplumProject/sugarplum/blob/main/docs/LEGAL.md)._
