# The progress of the setup

`sugarplum setup` leaves its work to `sugarplum-setup.service`. The service writes how far it is to `/run/sugarplum/setup/progress.jsonl`, which every user can read. The command shows that file, and a graphical program can do the same. The types are in [`crates/installer/setup/src/progress.rs`](../crates/installer/setup/src/progress.rs).

`sugarplum rollback` and `sugarplum uninstall` don't need the service, and neither do `sugarplum switch` and `sugarplum versions remove`, which are for developers. The part of them that runs as root writes the same lines to its standard output. `rollback` and `switch` have the steps `check`, `verify`, `switch` and `session`, and the others have `check` and `remove`.

Each line is a JSON object:

```json
{"version":1,"type":"start","steps":["unpack","compare","check","apple","key","payload","image","switch","session","clean"]}
{"version":1,"type":"step","step":"unpack"}
{"version":1,"type":"progress","done":1048576,"total":12000000000}
{"version":1,"type":"step","step":"compare"}
{"version":1,"type":"result","code":"no-space","text":"Apple's files needs 2400 MB in /opt/sugarplum, and 100 MB are free"}
```

- `start` is the first line and has the steps to come. Without an installer to unpack, `unpack` and `compare` are not among them.
- `step` says that a step begins. The one before is done then.
- `progress` says how many bytes of the step are done, at most once for each percent. Only `unpack` and `compare` have it.
- `result` is the last line, also if the service was killed. `text` is for people, in English and on one line. It is empty if all went well.

## Reading it

- Each run has a new file, and the old one is removed. The file is there as soon as the service runs, so open it after the service was started. An open file stays that of its run.
- To wait for more, watch the file with inotify or look at it a few times a second. A line is complete once it has its newline.
- Stop at `result`. The service needs a moment more to end, and another setup can start only then. After a power loss there is no file, since `/run` is in memory.
- Refuse a `version` that is larger than the one you know. Ignore types, steps and fields that you don't know, and take an unknown `code` for `failed`: those can be added without a new version.
- The file never has the key, nor the path of the installer. If a development version can't be installed, `text` can name its folder, which every user can read in the installed files too.

## Steps

| Step | What happens |
| --- | --- |
| `unpack` | Apple's files are unpacked from the installer, with few rights. |
| `compare` | They are compared with the hashes of Apple's release. |
| `check` | Nobody may use Sugarplum now. |
| `apple` | Apple's files are installed. |
| `key` | The key is installed. |
| `payload` | Our files are installed. |
| `image` | The system image is made. |
| `verify` | The version to switch to is checked, which is there already. |
| `switch` | The new version takes the place of the old one. |
| `session` | The login screen gets its entry. |
| `clean` | Versions that are not needed any more are removed. |
| `remove` | Sugarplum is removed, or a version of it. |

## Results

| Code | What it means |
| --- | --- |
| `ok` | All is done. |
| `installer` | The installer can't be read, is damaged or is for another macOS. |
| `installer-unreadable` | The user can read the installer, but root can't, for example because it is on a mounted server. It has to be copied. |
| `key` | The key is missing or wrong. |
| `no-space` | The disk is full, or would be. |
| `session` | Somebody is logged in to a Sugarplum session. With an installer this can come before the first step, or after `compare`. |
| `darling` | A Darling that uses the installed files runs. |
| `locked` | Another installation runs, or somebody has locked its file. `text` says who. |
| `no-previous` | There is no version to go back to. |
| `previous-damaged` | The version to go back to, or to switch to, is damaged. |
| `no-version` | There is no installed version of that name. |
| `version-needed` | The version can't be removed: it is in use, or comes back after the temporary one that is in use. |
| `stopped` | It was stopped before it was done. |
| `arguments` | `install.sh` did not understand its arguments, which is a bug. |
| `failed` | Anything else. |

`no-previous`, `previous-damaged`, `no-version` and `version-needed` can't happen in a setup. They are here because the commands without the service have the same codes.
