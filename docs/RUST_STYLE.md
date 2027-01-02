# Rust Style & Architecture Guide

Rules and conventions for all Rust crates under `crates/`.

## Lints

Lints are set in `[workspace.lints]` in [`Cargo.toml`](../Cargo.toml) and inherited by every crate. `just check` runs Clippy and `cargo doc` (private items included) with `-D warnings`; `just build-windowserver --check` does the same for the compositor on Linux. On Linux, [`scripts/check-linux.sh`](../scripts/check-linux.sh) runs Clippy and the tests for the compositor with its crates and for `sugarplum-installer-apple-media`, `sugarplum-installer-setup` and `sugarplum-installer-cli`. CI runs both, and the push hook runs Clippy on macOS. Inherit the lints with `[lints]` and `workspace = true` in every member manifest.

## Cargo Manifests

[`scripts/check-cargo-manifests.py`](../scripts/check-cargo-manifests.py) enforces everything in this section and runs in `just check` and the commit hook. It also checks the inherited lints, the `sugarplum-` prefix and that no crate directory is called `core`. It only reports, so fix the manifest by hand.

- **Package fields:** every member uses `version.workspace = true`, `edition.workspace = true` and `license.workspace = true`.
- **Root:** name every crate in `members`, sorted and without a glob: the crates of `crates/skylight-protocol/` and `crates/installer/` are one level deeper than the others, and Cargo takes a folder without a manifest that a glob matches as an error. Declare all dependencies in the root [`Cargo.toml`](../Cargo.toml) under `[workspace.dependencies]`, with their versions, paths and features. This includes every workspace crate (`sugarplum-*`) and any build, dev and target-specific dependencies.
- **Members:** inherit each dependency with `name.workspace = true` in the appropriate dependency table. Only two settings may be added:
  - `optional = true`, which Cargo doesn't allow in the root: `objc2 = { workspace = true, optional = true }`.
  - `features` on a workspace crate, to select features only that member needs: `sugarplum-sys = { workspace = true, features = ["frameworks"] }`. Members can't remove a feature set in the root, and `sugarplum-mach-relay` must not get `frameworks`.
- **Order:** in the root and in each member dependency table, put the workspace crates first, then one blank line, then the external crates. Sort each group alphabetically, with no blank lines inside it.

## Naming

- **New or restructured crates use `sugarplum-`:** `sugarplum-models`, `sugarplum-env`, `sugarplum-paths`, `sugarplum-keyboard`, `sugarplum-ipc`, `sugarplum-skylight-protocol` with the crates of its parts (`sugarplum-skylight-protocol-<folder>`), `sugarplum-presenter`, `sugarplum-render-server`, `sugarplum-windowserver-base`, `sugarplum-installer-apple-media`, `sugarplum-installer-setup` and `sugarplum-installer-cli`. New runtime paths, log file names, and thread names use `sugarplum`.
- **Existing crates keep `sugarplum-`** until the project-wide rename: `sugarplum-sys`, `sugarplum-logging`, and `sugarplum-windowserver`.
- **Environment variables keep their names:** existing `SUGARPLUM_*` and `DARLING_*` variables are unchanged (see [ENVIRONMENT_VARIABLES.md](https://github.com/SugarplumProject/sugarplum/blob/main/docs/ENVIRONMENT_VARIABLES.md)).
- **Preserved C ABI names:** the exported `aqua_appkit_*` C symbols stay as they are.
- **No `core` names:** never name a crate, module, or directory `core` (it shadows Rust's built-in `core` crate); use `base` instead.

## Architecture Notes

- **No `tokio` in any process:**
  - `sugarplum-windowserver` runs on `calloop` (Smithay is built on `calloop` and its GLES renderer is `!Send`). Use `calloop`'s own executor if `async fn` is ever needed.
  - `sugarplum-presenter` keeps one writer and one reader thread rather than running a multi-threaded async runtime.
- **No actor model in WindowServer:** its state is tightly coupled (for example, hit-testing needs windows, stacking order, and Dock pixels), so WindowServer is one sans-IO `WindowServer` state machine that owns its state [in parts](#rules) (rule 14).

## Rules

1. **Module layout:** use `src/foo.rs` with children in `src/foo/`; never use `mod.rs` (`clippy::mod_module_files`).
   - **`raw` submodules:** a module whose code mirrors a wire or file layout keeps its `#[repr(C)]` structs in a private `raw` submodule, with everything between a typed value and its raw bytes: the constants of the layout, the size assertions, the conversions, and the encode or decode `impl`s whose body goes through one of the structs. A larger function or `match` that uses them only in part stays in the parent and calls a conversion or a small method: code outside `raw` makes no `zerocopy` call on a raw struct. Code that uses no raw struct stays out of it.
   - **The crates of the message groups** in `crates/skylight-protocol/` (`window`, `session`, `connection`, `displays`, `spaces`, `menu-bar`, `status-bar`, `surface`, `handshake`, `shmem`, `transaction` and `backing`) are split by subject first, and keep declarations apart from the code that implements them. A group with several subjects (`connection`, `window` and `session`) has a module for each, such as `hot_keys` in `connection` and `placement` in `window`. In it, as in a group with one subject, place an item by what it is part of: a field, a request or a reply. Never mix requests, replies and their helpers in one file. Except for a data format, the children are private and their parents re-export what is public, so the public names stay flat (`connection::SetHotKey`). A crate or a subject has only the files it needs:

     | One subject | Several subjects | Holds |
     | --- | --- | --- |
     | `src/lib.rs` | `src/lib.rs` | The crate's documentation. With several subjects also only those types of fields that more than one of them uses |
     | `src/lib.rs` | `src/<subject>.rs` | The types of fields, with their methods, codecs and constants |
     | `_generated` in `src/lib.rs` | `_generated` in `src/lib.rs` | What a build generates, in the same modules as the crate: the enums that decode the requests (`SpaceCall` and `SpaceReply`, from `[subjects]` and `[calls]` in `generate.toml`) in its root, the `request!` and `reply!` blocks in `requests` and `replies` or `<subject>::requests` and `<subject>::replies`, and a type of a field that is a number, a set of flags or a structure in the module of its subject. It is not in the repository |
     | `src/requests.rs` | `src/<subject>/requests.rs` | What is written by hand for the requests: the structs of those that have a type of our own, their conversions, and methods |
     | `src/replies.rs` | `src/<subject>/replies.rs` | What is written by hand for the replies: types of our own that are part of one, conversions and methods, functions that make their property lists, and the recorded data, whose files are in `src/recorded/` |
     | `src/requests/impls.rs` | `src/<subject>/requests/impls.rs` | The conversions of a `requests.rs` that is long with them |
     | `src/display_state.rs` in `displays`, `src/operation_list.rs` in `transaction` | `src/event_stream.rs` in `connection` | A data format that only this group uses, as a public module, with a private `raw` or `helpers` submodule if it needs one. `event_stream` also has the public submodule `shapes`, behind `test-support`: the fields of each event and the decoder for the tests |
     | `src/tests.rs` | `src/<subject>/tests.rs` | Unit tests of more than about 150 lines, which would bury the code, and those that span subjects (`src/tests.rs`). All others are inline, as in rule 13, and so are those of a data format (`event_stream.rs`, `display_state.rs`), whatever their length |

     Don't write a `request!` or `reply!` in these crates: add the routine to its subject in [`generate.toml`](../crates/skylight-protocol/generate.toml), and the next build [generates](../README.md#generated-code) it. `lib.rs` includes the generated code of the crate, and no other file does:

     ```rust
     /// What the build generates from the definitions of the messages.
     #[doc(hidden)]
     mod _generated {
         include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
     }
     ```

     Each file imports the module with its own name, and holds only what is written by hand, here `src/lifetime/requests.rs`:

     ```rust
     pub use crate::_generated::lifetime::requests::*;
     ```

     **Make no module that only passes on generated items.** If nothing is written by hand for the requests or the replies of a subject, or only a few lines, there is no file for them. The file of the subject imports them and has those lines, here `src/ownership.rs`:

     ```rust
     pub use crate::_generated::ownership::{replies::*, requests::*, *};
     ```

     A subject with nothing by hand and no tests has no file either, and `lib.rs` imports its items (`properties` in `connection`). A module whose name is public but that has about 20 lines or less is declared inline (`pub mod table` in `base`), unless it has modules in files of their own below it, as `base/src/formats.rs` has. What a module has in `_generated` doesn't change with any of this.

     These wildcards are fine, because the names in them are public ones of the crate that nobody writes here. The module `_generated` stays private, so that its items have only their usual path. `#[doc(hidden)]` keeps the documentation, which has private items too, from showing each one twice.

     A crate that includes its first one needs `build = "../build.rs"` in its manifest. A fact about macOS that its comment should have goes in the definition, and only what is about Rust goes in `generate.toml`. **No layout of a message is written by hand.** If the fields of a request don't say what we need one by one, or one is refused with a status that no codec gives, mark it there as `converted` with the reason. The generated `ROUTINEWire` then has the fields on the wire, and by hand are only our type, a `TryFrom<ROUTINEWire>` and a `From<&ROUTINE>` for the way back.

     `request!` can also describe a request that carries ports: they are in its `ports` section and the other fields in its `body`.

     The Rust type of a field follows from its type in the definitions, by `[types]` and `[units]` in `generate.toml`, and its codec from what the definition says about it: the `max` of a text or a list, and a `none`, which makes the field an `Option`. A field has its name from the definition, and one that nobody knows the meaning of is called after its place, such as `unknown_44`. So a name, a type or a codec for one field alone needs a comment with the reason. A text is a `Text`, which keeps what was sent, also if it is not UTF-8. The handler decides what that means. A field that is called `type` is `kind` in Rust. A request with a type of our own has its limits as generated constants, such as `RegisterCursorImages::MAX_NAME`.

     A yes or no is a `Bool<u8>` in the definitions if the stub reads its low byte, and a `Bool<u32>` if it reads the whole word. In Rust these are `bool` and `WideBool`. If neither is known, the definition keeps the number and says so.

     `reply!` describes a reply in the same way, with its ports, its texts and its lists. The fields of a reply come from the definition. Where some only mean something together, as in `GetSymbolicHotKeyRepresentationReply`, a constructor that takes our own types makes them, in `replies.rs`. Both macros also give the message's layout, which `meta/tests/definitions/` compares with the definitions in `skylight-protocol` ([README](../README.md#changing-a-message)).
   - **`sugarplum-skylight-protocol-base`** holds what more than one group uses, and knows no group: `formats/` the data formats (`plist` and `region`), `fields.rs` the types of fields, and `replies.rs` the replies that many routines have in common. What only one group uses is in the crate of that group, and moves here when a second one needs it.
   - **`skylight/` of `sugarplum-windowserver-base`** answers the messages and follows those groups: a request typed in `crates/skylight-protocol/window/src/ordering.rs` is answered in `crates/windowserver-base/src/skylight/window/ordering.rs`, and one of a group with one subject in the group's own file (`spaces.rs`). The crate that types the routine decides, not the port it comes on or what the handler touches. `request.rs` decodes a request and hands it to its group, as `request.rs` in `sugarplum-skylight-protocol` lists them. A handler is an implementation of `Handler` (`skylight/handler.rs`) on the request's type: one function that reads the request, checks that the app may, calls an operation and returns the answer. So the groups have no `requests`, `replies` or `raw` level. The subjects have the same names on both sides. A group whose variants are flat in `Call`, such as `session`, has no dispatcher.

     | File | Holds |
     | --- | --- |
     | `window.rs` | The dispatcher, a free function (`window_call`) that names the variants of the call in a `dispatch!`, and the tests that span subjects. With one subject also the handlers, in the order in which the dispatcher names them |
     | `window/ordering.rs`, and so on for each subject | Only the subject's handlers, in the order in which the dispatcher names them, and then its entries in the `stored…!` tables |
     | `window/helpers.rs` | Everything else: lookups, limits, conversions, constants, what several handlers use, and what is called when no routine is being answered. The subjects of a group share it, and a group that needs no helpers has none |
     | `skylight/handler.rs` | What every handler has in common: the `Handler` trait, the context `Cx`, `Answer`, `Outcome`, `run` and `dispatch!` |
     | `skylight/refusal.rs` | Why a request is refused: `Refusal`, and the `Reason`s with their texts and the kinds of warnings |

     - A handler returns `Ok` with the routine's reply, or `Err` with a `Refusal`: a `Reason` and the status that the client gets. State the status where the request is refused, because Apple's server has different ones for the same cause: `Reason::NoDisplay(display).with(ReturnCode::CG_RANGE_CHECK)`, or a `MigError` in place of the `ReturnCode`. `Ok(())` also answers a request that did nothing, if Apple's status for it is 0. `run` logs the request, and only `mach_request` (`request.rs`) makes bytes of the answer.
     - Don't log a refusal in the handler just to announce it: `mach_request` logs each one, with the routine, the sender, the status and the reason. Put the values that explain it in the reason, as their own types. Use the variant of `Reason` for the cause, or add one if there is none; its text is a sentence fragment without the routine or the sender. A refusal is logged at `debug`. If someone should look at it, give its variant a kind in `Reason::warning`: each kind warns once for a connection, and is at `debug` after that. A request that is ignored but answered with success is not a refusal, so its handler logs it, with `peer_warn!` if it is a warning. A line that traces every request of a routine, refused or not, may have the status, as in `OrderWindow`.
     - A routine about one window implements `WindowHandler` (`window/handler.rs`) instead, which gives it a window that exists and that the sender may read or change, as its `ACCESS` says. If that window is the request's `window`, start with `on_window!(Change, Answered);`, which states the access, the outcome and the window. Leave `over_limit` and `for_menu_bar` out where they don't apply.
     - A routine that only stores what was sent is an entry in a table at the end of its subject's file: `stored!` (defined in `window/handler.rs`, beside `on_window!`), or `stored_on_connection!` or `stored_on_region!` (in `connection/helpers.rs`). Write out the handler of any other.
     - A handler of `connection`, `displays`, `menu_bar` or `spaces` starts with `cx.app()?`, before it logs or changes anything. The routines that need no connection of the sender's are the exception, and the dispatcher lists them first: a minority in `connection`, and most of `menu_bar` and `spaces`.
     - A dispatcher is a `dispatch!`, for example `dispatch!(call, cx, WindowCall => WindowReply { SetTags, Terminate })`, and returns the group's enum of replies or a `Refusal`. It names each variant once and has no wildcard, so that a routine without a handler does not compile and no call is answered with another variant's reply.
     - What is not a handler, but needs the server's state, is a method of `WindowServer`: `helpers.rs` has its own `impl` block.

     What the server puts in a data format of one group is in a module named after the format (`displays/display_state.rs`).
   - **The rest of `sugarplum-windowserver-base`:** `operations/` holds the methods of `WindowServer` that change something and note what happened in `Outgoing`. `scene.rs` and `scene/` hold `Scene`: the windows (`scene/window.rs`), their look, their order and their ordering groups. The rest of the top level holds the other parts of the state, each in a file named after its subject (`focus.rs`, `connection.rs`, `spaces.rs`; rule 14), and what mirrors no group of routines, such as `event_queue.rs` and `window_list.rs`.
2. **Avoid `core`:** never name a crate, module, or directory `core`; use `base`.
3. **Prefer established crates:** use `zerocopy`, `num_enum`, `derive_more`, `bitflags`, `euclid`, `color`, `uuid`, `clap`, `tracing-appender`, and `directories` instead of hand-rolled equivalents. Use `thiserror` in libraries and `anyhow` in binaries. Use `getset` only on types with invariants; plain data structs keep public fields.
   - **Maps and sets:** use `rustc-hash`'s `FxHashMap` and `FxHashSet`, or `BTreeMap` and `BTreeSet` where the order matters. `IndexMap` is for the order of a file that is read. Where a client chooses the keys freely, use `ahash`'s `AHashMap` and `AHashSet`, because Fx hashes are easy to make collide; add `ahash` when a map first needs it. Clippy refuses std's `HashMap` and `HashSet` (`clippy::disallowed_types`, set in [`clippy.toml`](../clippy.toml)).
4. **Newtypes, flags, and typed geometry:** wrap IDs, UUIDs, codes and units in newtypes. Use a `#[repr(transparent)]` newtype directly in a C ABI signature when its inner type matches the ABI and every bit pattern is valid. Decode opaque inputs into Rust values at the FFI boundary. A value with its own meaning is a bare `String` or integer only where bytes or Apple's ABI are encoded and decoded. Use `derive_more` for conversions, `bitflags` for flag sets, and `euclid` for typed coordinates (desktop top-left, AppKit bottom-left, window-relative). `sugarplum-windowserver` uses Smithay's `Point`/`Rectangle` types.
   - **Colors:** a single color is a `color` crate type, which records its color space and whether alpha is premultiplied: `AlphaColor<Srgb>`, or `Rgba8` for 8-bit sRGB. `sugarplum-windowserver` uses Smithay's `Color32F` for what it draws. Don't label a value sRGB unless its source says so or it was converted. Pixel buffers stay as bytes.
   - **Time:** a length of time is a `std::time::Duration`, and a point on the host's monotonic clock is a `HostTime` from `sugarplum-models`. Don't hold either in an integer or put its unit in the name (`_ns`, `_ms`, `_secs`). Convert where bytes, Apple's ABI or an OS call are encoded or decoded. Private wire structs and log fields keep the unit in their names, because they hold plain numbers.
   - **The type says it, not the comment.** If a field's comment names a type, a unit, a set of bits or the meaning of each array element, that belongs in the field's type. Look in `sugarplum-models` first, and add the type if it is missing:

     | Comment on a raw field | Type |
     | --- | --- |
     | "the `SpaceMask` of `SLSCopySpaces`" on a `u32` | the existing `SpaceMask` |
     | "one `MouseButton::mask` bit each" on a `u32` | a `bitflags` set |
     | "low tag word" and "high tag word" on two `u32`s | one `WindowTags` |
     | "in milliseconds" on a `u32`, or a name ending in `_ms` | `Duration` |
     | "kind, zero, hot key, option" on a `[u32; 4]` | a struct with those fields |
     | "a key, button or modifiers, as `kind` says" on a `[u32; 3]` | an enum whose variants hold the data |
     | "a binary plist, as sent" on a `Vec<u8>` | the existing `PropertyList`, which also holds one that does not read |

     Give a kind of property list its own type over `PropertyList` when it appears in several places or has rules of its own, as `SerializedColorSpace` and `PressureConfiguration` do. When its values are needed, decode it into a struct instead. Otherwise plain `PropertyList` is right.

   - **Decoded messages count as decoded.** The public request and reply structs of the `sugarplum-skylight-protocol` crates and `sugarplum-ipc` carry typed fields. Only the private structs that mirror the wire bytes, and C ABI signatures, hold raw words. A reply whose fields only mean something together has them as the definition does, and a constructor that takes our own types.
   - **Keep what you don't recognize.** Decode flags with `from_bits_retain` and give enums a catch-all variant when Apple's software chooses the value, so an unknown one is carried as sent.
   - **Raw is right** for counts, lengths and indexes, and for a value nobody understands yet. Say "not understood" or "as sent" in its comment, and give it a type once its meaning is known.
5. **Crate boundaries:**
   - `sugarplum-models`: pure shared data, IDs and geometry. It depends on no other workspace crate.
   - `sugarplum-env`: every environment variable the Rust crates read, as a typed value. It has no dependencies.
   - `sugarplum-paths`: every runtime path, as Linux and as Darling name it, and the creation of the runtime directories. It depends on `sugarplum-env` for the overrides.
   - `sugarplum-keyboard`: which Mac key a Linux key is, which modifier it holds and what it types: the evdev key map, `uchr` keyboard layouts and the characters of key events (no I/O; builds and tests on macOS and Linux). It depends on `sugarplum-models` only.
   - `sugarplum-ipc`: the messages on WindowServer's socket as plain enums, a module with both directions for each kind of client (`relay`, `render_server`, `tool`), and their encoding: `encode` and the sans-IO `MessageDecoder`. The only I/O in it passes file descriptors beside the messages (`send_with_descriptors` and `ServerStream`), so that both ends follow one rule. Declare a payload of bytes with `serde_bytes`, and add no field that a message doesn't use.
   - `sugarplum-skylight-protocol`, in `crates/skylight-protocol/meta`: Big Sur WindowServer's Mach (MIG) wire format (no I/O; builds and tests on macOS and Linux). It adds request validation to the crates it brings together, and has each group under the name of a module and the modules of `-base` directly: `sugarplum_skylight_protocol::window` is `sugarplum-skylight-protocol-window`, and `sugarplum_skylight_protocol::message` is the `message` of `sugarplum-skylight-protocol-base`.
     - `sugarplum-skylight-protocol-base`: message layouts, the generated routine table, the macros that declare messages, and what several groups share. It depends on `sugarplum-models` only.
     - One crate for each group of typed routines, in the folder of its name. A group depends on `-base`, and on another group only where its messages carry the other's types: `connection` on `session`, and `window` on `transaction`. Dev-dependencies are no exception.
     - `sugarplum-skylight-protocol-generator`: the build scripts and `just show-generated` generate the declarations and the documentation with it. It depends on no other workspace crate. As a build dependency it is the one exception to what `sugarplum-models` and `-base` may depend on.
     - What needs more than one group, such as the state machine, depends on `sugarplum-skylight-protocol`. What needs few of them, such as the Mach relay, names them.
   - `sugarplum-mach-relay`: forwards Mach messages between Darling and the compositor's socket; decodes nothing beyond descriptors. For WindowServer it also tells LaunchServices which app is in front, and asks it what kind of app each one is.
   - `sugarplum-presenter`: how a process inside Darling presents frames of windows: the connection to WindowServer, its threads and the shared buffers. It does not draw.
   - `sugarplum-render-server`: hosts Apple's render server and draws the windows that show a layer context, on one thread. QuartzCore's calls are in `sugarplum-sys`; when a window is drawn is decided without them.
   - `sugarplum-windowserver-base`: all of WindowServer that needs no I/O (no Smithay, no sockets; builds and tests on macOS): the `WindowServer` state machine, which takes what clients send and the user's input, and returns what the clients are sent (`Outgoing`). It takes the modifier of each key and what keys type from `sugarplum-keyboard`.
   - `sugarplum-installer-apple-media`: Apple's files, unpacked from the user's macOS installer and compared with pinned hashes, and the check of the key for encrypted programs (files are its only I/O; builds and tests on macOS and Linux). It depends on no other workspace crate. The crates that read Apple's formats, such as `hfsplus` and `apple-aar`, stay behind its own types, and it limits every size that they take from the installer.
   - `sugarplum-installer-setup`: what the commands of `sugarplum` do. The user's side checks, asks and explains, all through the trait `Face`, so it can be tested without a terminal. Root's side runs in several processes: the systemd service and its unit files, the sandbox that reads the installer, the call of `install.sh`, and the format of the progress ([SETUP_PROGRESS.md](SETUP_PROGRESS.md)). It never prints the key or has it in an error, a `Debug` output, an argument or an environment. Every program that it runs gets an environment made anew (`Machine::command`). Its tests have stand-ins for `sudo`, `systemctl` and `systemd-run`, and look for the key in everything that is written.
   - `sugarplum-installer-cli`: the `sugarplum` program that a user runs on Linux. It has the arguments, and how everything looks: colours, bars and prompts on a terminal, plain lines elsewhere. What is said and done is in libraries. Only `extract`, a tool without questions, words its own messages here. Its hidden `internal` subcommands are the processes of `sugarplum-installer-setup`.
6. **Global state:** no new global state. The exceptions are a late-bound symbol cached in a `OnceLock` (rule 8) and the `thread_local!` `OVERRIDES` in `sugarplum-env`, with which a test sets the variables that its thread sees.
7. **Unsafe isolation:** `unsafe` lives only in `sugarplum-sys` and the small Smithay and `mmap` calls in `sugarplum-windowserver`.
   - Every `unsafe` block performs a single unsafe operation and carries a `// SAFETY:` comment explaining why the invariants hold (`clippy::undocumented_unsafe_blocks`, `clippy::multiple_unsafe_ops_per_block`, `clippy::missing_safety_doc`, `unsafe_op_in_unsafe_fn`).
   - Every other crate uses `#![forbid(unsafe_code)]`.
   - `sugarplum-sys` uses crate-level `#![allow(unsafe_code)]`. It keeps granular blocks, enforced by the safety lints above.
   - `unsafe` is for undefined behavior in our own process. A safe function whose misuse breaks another process or an outside contract, such as a raw write to a page that apps map, is not marked `unsafe`. Name it `_unvalidated`, list it under `disallowed-methods` in [`clippy.toml`](../clippy.toml) (`clippy::disallowed_methods`), and wrap it in functions that take typed values. Each use has an `#[expect(clippy::disallowed_methods, reason = "CORRECTNESS: …")]` that says why this call is right.
   - Every `#[allow]` and `#[expect]` has a specific `reason` (`clippy::allow_attributes_without_reason`).
8. **Darwin bindings:** all Darwin FFI lives in `sugarplum-sys` (one module per framework) behind safe typed functions. Late-bound symbols (HIToolbox and private symbols) remain cached in `OnceLock` behind typed functions returning `Result`. Use generated bindings for public calls, where they have them. A test may use `msg_send!` for a class that the module loads at run time. In C ABI signatures, preserve Apple's integer widths and convert to Rust types just inside the boundary.
9. **Documentation:** document public items as if for outside developers (`missing_docs`, `clippy::missing_errors_doc`, `clippy::missing_panics_doc`, `rustdoc::broken_intra_doc_links`). Requests and replies of the `sugarplum-skylight-protocol` crates have [a shape of their own](#documentation-of-requests-and-replies).
10. **Single-use helpers:** place a helper used by only one function inside that function (as a nested `fn` or closure), unless it has its own unit test. In `skylight/` of `sugarplum-windowserver-base`, a helper of one handler goes to the group's `helpers.rs` instead, unless it is a few lines nested in the handler (rule 1).
11. **`const fn` and `#[inline]`:** mark functions `const fn` where possible (`clippy::missing_const_for_fn`). Use `#[inline]` only on small, non-generic `pub` functions called from other crates.
12. **Logging and runtime paths:** use `tracing-appender` (`rolling::never`, non-blocking) and resolve runtime paths exclusively through `sugarplum-paths` (`HostPath` and `DarlingPath`; only the binaries `sugarplum-windowserver` and `sugarplum-installer-cli` call `directories`). The setup service has no log file (see [Logging](#logging)).
13. **Test layout:** unit tests go in an inline `#[cfg(test)] mod tests { … }` at the bottom of the file they test. Tests that only need a crate's public API may go in the crate's `tests/` directory instead. A unit test sends a request with `ask` or `send` of `skylight/request.rs`, and only a malformed one or one on another port with `call` or `effects`. Never give a test module its own file under `src/`, except in the crates of the message groups (rule 1). A test of a message that needs `request::decode`, or a group its crate does not depend on, goes in `crates/skylight-protocol/meta/tests/`, in the file of its group.
   - **Test sockets go in `/tmp`,** not `std::env::temp_dir()`: a socket's path is limited to about 100 bytes, and `TMPDIR` can be long, as in `nix develop` on macOS.
14. **State in parts:** each field of `WindowServer` is a part: a struct in a file named after its subject that owns everything about it, such as `Scene` (the windows and their order) or `Focus` (the front app and who gets the keys). Don't add a loose map, set, `Option`, counter or next id to `WindowServer`. Put new state in the part whose subject it is, or make a new part if there is none. `config`, `backings` and `clock` are the exceptions.
   - **Choose the part by subject**, not by what is easy to reach: which app is in front belongs in `Focus`, although every connection has a process. State stays on `AppConnection` if it goes with the connection and no rule spans connections, as an app's own hot keys do.
   - **Private fields:** a part with a rule to keep or something to clean up has private fields, and its methods keep the rule. "Only written by" or "never overlap" in a field's comment means that it needs an owner. A plain record without rules may have public fields.
   - **A part knows no other part.** It may name another's id and value types, such as `WindowKey`, but neither holds nor takes the part. Its struct and methods name no `WindowServer`, `Outgoing`, `Event` or `Backings`, and no status codes; an `impl` block of `WindowServer` in the same file may. A part returns what changed, or a small error type. `WindowServer` then decides who is told and what is redrawn, and the handler which status the client gets.
   - **Cleanup is a method of the part**, for what goes with a connection or a window. Call it `forget_connection` or `forget_window` in a new part. `WindowServer` calls it and doesn't filter a part's collections itself.
   - **What spans parts is a method of `WindowServer`**, such as activating an app or releasing a window. A part's own methods are its interface and not helpers, so rule 10 doesn't apply to one with a single caller.

## Documentation of Requests and Replies

Every request and reply of the `sugarplum-skylight-protocol` crates has a one-paragraph summary, a list with fixed labels, and then sections with a heading, if there is something for them. [`scripts/check-mig-docs.py`](../scripts/check-mig-docs.py) enforces this in `just check` and in the commit hook (`just install-git-hooks`), which also checks what is staged if the commit touches a `crates/skylight-protocol/*/src`.

**Most of it is generated.** [`sugarplum-skylight-protocol-generator`](../crates/skylight-protocol/generator/src/lib.rs) writes it from the texts of the [definitions](https://github.com/SugarplumProject/skylight-protocol/blob/main/definitions/README.md), which the [book](https://github.com/SugarplumProject/macos-internals/blob/main/src/reference/overview.md) shows too. So correct a fact about Big Sur there. Look at the result with `just show-generated`.

```rust
/// `DisplayIsThermallyLimited` (29719): by the name, asks whether a display is dimmed because it is too hot. *(inferred)*
///
/// - **Request:** 36 bytes, to the connection port.
/// - **Reply:** a boolean (40 bytes), `limited`: 1 if it is. *(recorded)* At 36, a `u8`. Seen: `0` (once).
/// - **Samples:** 1 in `status-items`.
///
/// # Not known
///
/// - What a display that does not exist gets.
///
/// In the book: [DisplayIsThermallyLimited](https://…).

/// The reply to [`AddSurface`](crate::AddSurface): `surface`.
///
/// - **Layout:** 40 bytes: a status of 0, then the fields.
```

**For a type that is written by hand** a build makes the same text an arm of a macro. Put it on the type by the name of the type, with `use crate::_generated::doc;`, and add only what is about our code:

```rust
#[doc = doc!(CreateWindow)]
/// `meta/tests/stub_errors.rs` has a request for each error.
pub struct CreateWindow {
```

The labels come in this order, each at most once. Each ends with a period, or with how we know it:

| On | Label | Required | What it says |
| --- | --- | --- | --- |
| request | `Client` | no | The SkyLight function that sends it, if the definition has a `client`. |
| request | `Request` | yes | Starts with the size, as `40 bytes` or `48 to 4144 bytes`. Then the port. |
| request | `Reply` | yes | Starts with `none` (no reply port), `a status`, `a boolean`, or a link to the reply's type. Then the statuses it can have. |
| request | `Samples` | yes | Starts with how many were recorded, or `none`. Then how many in each recording. |
| reply | `Layout` | yes | Starts with the size, as `40 bytes`. |
| reply | `Samples` | no | As for a request. |

**How we know something** comes after each statement about Big Sur:

| Mark | Meaning |
| --- | --- |
| *(recorded)* | Seen on the Big Sur reference VM |
| *(binary)* | Read from Apple's binary |
| *(run)* | Seen in one of our runs, on Darling |
| *(inferred)* | Our conclusion, not checked |
| *(public)* | Said by Apple's public headers |

- **A field** says what it means, then where it is in the message and which values were seen. A field that is several ones in the definitions lists them all. The count and the size of a list are described with the list.
- **An example** is a recorded message: its values by the names of the fields in Rust, then its bytes, in 4-byte words. Memory that the definitions don't read is shown as bytes, and what is cut says how long it is. If the bytes take more than 12 lines, the example says that they are in the book.
- **Samples** are the times the message was seen in each of the [recordings](https://github.com/SugarplumProject/skylight-protocol/blob/main/definitions/recordings.toml) of Apple's WindowServer. The number says how much evidence the documented values have.
- A request's summary starts with Apple's name for the routine and its id. A reply's starts with ``The reply to [`Request`]: ``.
- A request names its reply in code too, as `RequestMessage::Reply`: `request! { OrderWindow = 29210 -> () { … } }`, or with ports `request! { PlaceTap = 29828 -> PlaceTapReply ports { … } body { … } }`.
  - `()` is a status alone. Use it also for a routine whose clients send no reply port, if the server answers a request that has one.
  - `bool` is a status and a boolean, and `NoReply` is no reply at all. The `Reply` label describes the boolean, because its type can't.
  - Every other reply has a type of its own, also one that holds a single value or an array.
- The request links its reply's type. The checker compares the label with the type in the code, and names, ids and sizes too.

## Documentation of Shared Types and Formats

The types that several messages use, such as `WindowTags`, and the formats, such as the event stream, are described in the definitions too. Those that have a type of ours have their documentation at one place in Rust:

- **With a type of ours**, on that type: `[types]`, `[formats]` and `[use]` in `generate.toml` say which.
  - **An id, a quantity, an enum, flags or a structure** is generated whole: a `newtype!` around its number or `bitflags!`, with a constant for each value that has a name, or a `structure!` with its fields. `[use]` names its module, which has it from the same module of `_generated`. An enum is a newtype too, so that a value without a name is kept as it was sent; a `match` on it needs a `_`. Our methods, and values that only we know, are in an `impl` there. `[numbers]` has what only we know about the type itself, and with `by_hand` the reason if the type is written by hand.
  - **Any other**, and one that is by hand, gets its text with `#[doc = doc!(NAME)]`. After it comes what only our type does. The constants and variants keep a short comment of their own.
- **Without one**, only in the book. The list `only_in_book` in `generate.toml` names them, and our documentation links there. Don't make an empty item just to document something.

`just check-quick` fails if a type or a format is in neither, if no `doc!` of its crate uses a generated text, if no file imports a generated module, and if `lib.rs` doesn't include the generated code. The documentation also has to show each text, how we know it, the values seen and the examples. Every one of them is looked for by its place, so it does not help that another place says the same. If `skylight-idl` gets a new kind of text, the generator does not compile until [its model](../crates/skylight-protocol/generator/src/model.rs) says what happens with it. If one should be left out, `[unsaid]` in `generate.toml` names it with the reason.

## Fields of an Event

`FieldId` has generated constants too. Each has the name of its field, or its number if the field has none. `generate.toml` has what only our code knows about one.

A test that reads a stream decodes it with `event_stream::shapes::decode_stream`, which fails on a field that the definitions don't have or that has other values than there. It is behind the feature `test-support`, which another crate turns on through `sugarplum-skylight-protocol`.

## Logging

- Use `tracing` with structured fields for Rust runtime diagnostics. Initialize `tracing-subscriber` through [`sugarplum-logging`](../crates/logging/src/lib.rs) at executable entry points.
- Send the same events to stderr and an append-only file, both filtered by `SUGARPLUM_LOG`.
- The setup service of `sugarplum-installer-setup` is the exception: it writes its few diagnostics only to stderr, without `tracing`. It runs as root under systemd, which puts them in the journal, so it needs no file of its own. The key may be in none of them.
- Put routine lifecycle events at `info` and per-request, input, and frame diagnostics at `debug`.

## Environment Variables

Read every variable through [`sugarplum-env`](../crates/env/src/lib.rs). A build script reads its own, and so does the generator that it calls (`sugarplum-skylight-protocol-generator`), so that the crates it builds depend on nothing more. The naming rules are in [AGENTS.md](https://github.com/SugarplumProject/sugarplum/blob/main/AGENTS.md#tooling--repo-conventions).

## Unsafe Attributes per Crate

The lint levels come from the workspace. Each crate root only states whether it may use `unsafe`, because the workspace default is `deny`:

- `#![forbid(unsafe_code)]`: `sugarplum-models`, `sugarplum-env`, `sugarplum-paths`, `sugarplum-keyboard`, `sugarplum-ipc`, `sugarplum-windowserver-base`, `sugarplum-logging`, `sugarplum-installer-apple-media`, `sugarplum-installer-setup`, `sugarplum-installer-cli`, every `sugarplum-skylight-protocol` crate, `sugarplum-mach-relay`, `sugarplum-presenter` and `sugarplum-render-server`.
- `#![allow(unsafe_code)]`: `sugarplum-sys` and `sugarplum-windowserver`.

## Darwin ABI Boundaries

These stay explicit in `sugarplum-sys`.

| Boundary | Why it stays explicit |
| --- | --- |
| HIToolbox | The installed generated bindings omit the TIS and `UCKeyTranslate` entry points, which only the key layout tests call. Resolve functions and exported pointer constants separately and cache only successes. |
| LaunchServices | No public API reports the front app or gives the type of an app by its serial number. The private calls, and the few of CoreFoundation for what they return, are loaded on first use, so the Mach relay starts without the frameworks. |
| QuartzCore's render server | None of its calls is in the SDK. They are found once the library is loaded, all or none. |
| CoreFoundation | Borrowed and created objects need explicit validity and ownership checks. |
| Darwin and shared memory | Mach messages, ports, libc calls and mapped pixels still cross raw pointer or synchronization boundaries. The safe wrappers own those checks. |
