//! A machine in a folder, with stand-ins for the programs of the system that write down how they were called, and a user in front of it.

use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use rustix::process::{Gid, Uid};
use sugarplum_env::with_vars;
use sugarplum_installer_apple_media::{
    Error, KeyError, Layout, MacOsVersion, Pin, Release, Rule, Tree,
};
use sugarplum_paths::{self as paths, HostPath};
use zeroize::Zeroizing;

use crate::face::{End, Face, Problem, Tone, Unfinished};
use crate::machine::{Machine, Owner, User};
use crate::progress::{Event, Outcome, Writer};
use crate::{Change, Front, SetupOptions, change, clean_up, run, setup, start};

/// What the machine takes for the right key. It looks like one, and is easy to find.
pub(crate) const KEY: &[u8] = b"not-the-key-but-a-stand-in-for-it-with-as-many-characters-as-it-";

/// For [`start()`] if no signal comes.
pub(crate) static GO_ON: AtomicBool = AtomicBool::new(false);

/// What each stand-in does first, after `here` is set to the folder of the test: it writes down its arguments and its environment.
const RECORD: &str = r#"set -u
name=${0##*/}
line="$name"
for argument; do line+=" $argument"; done
echo "$line" >> "$here/calls"
env >> "$here/environments"
"#;

/// The hash of the largest file, which has `a cache`.
const CACHE: &str = "4d6d50b0df1561b030d1432a950aad02c8f8ec615f60521c67fae42ba7ac2f67";

/// The hash of the file `tool` that the stand-in for systemd-run unpacks, which has `a tool`.
const TOOL: &str = "38af692dd9d8ad23452d6fa0eea8c069bcffb7baa53c479b9172d559e0b2f8b0";

/// What the unit does if all goes well: the last argument is the folder to make.
pub(crate) const UNPACK: &str = r#"out=${@: -1}
mkdir -p "$out/tools"
printf 'a tool' > "$out/tools/tool"
mkdir "$out/dyld"
printf 'a cache' > "$out/dyld/dyld_shared_cache_x86_64"
chmod 0600 "$out/tools/tool"
echo '{"version":1,"type":"step","step":"clean"}'
echo '{"version":1,"type":"progress","done":1,"total":2}'
echo '{"version":1,"type":"result","code":"ok","text":""}'
"#;

/// The service, which goes on when `systemctl` ends.
pub(crate) const RUN_SERVICE: &str = r#"echo active > "$here/set/state"
(
    "$here/bin/sugarplum" internal run
    echo inactive > "$here/set/state"
) > "$here/journal" 2>&1 < /dev/null &
"#;

/// What install.sh makes, without its checks.
pub(crate) const INSTALL: &str = r#"umask 022
root=$here/root opt=$here/root/opt/sugarplum development= name=
shift
while (($#)); do
    case $1 in
        --payload) payload=$2; shift ;;
        --development) development=1 ;;
        --name) name=$2; shift ;;
        --key) mkdir -p "$root/etc/sugarplum"; cp "$2" "$root/etc/sugarplum/dsmos-key"; chmod 644 "$root/etc/sugarplum/dsmos-key"; shift ;;
        # It takes the cache from the old files.
        --apple)
            cp -R "$2" "$opt/new"
            mv "$opt/apple/20G1443/dyld/dyld_shared_cache_x86_64" "$opt/new/dyld"
            rm -r "$opt/apple/20G1443"
            mv "$opt/new" "$opt/apple/20G1443"
            shift ;;
    esac
    shift
done
mkdir -p "$opt/versions"
if [[ -L $opt/payload ]]; then rm -rf "$opt/payload.previous"; mv "$opt/payload" "$opt/payload.previous"; ln -sfn images/0123456789abcdef "$opt/previous"; fi
# Each one gets the next number.
id=$(ls "$opt/versions" | wc -l)
id=$(printf %012d $((id + 1)))
cp -R "$payload" "$opt/versions/$id"
ln -s "versions/$id" "$opt/payload"
rm -f "$opt/payload/development" "$opt/payload/name" "$opt/chosen"
if [[ -n $name ]]; then echo "$name" > "$opt/payload/name"; fi
if [[ -n $development ]]; then echo "$payload" > "$opt/payload/development"; fi
echo 0123456789abcdef > "$opt/payload/image-id"
mkdir -p "$opt/images/0123456789abcdef"
echo '{"format": 1, "id": "0123456789abcdef"}' > "$opt/images/0123456789abcdef/image.json"
ln -sfn images/0123456789abcdef "$opt/current"
mkdir -p "$root/usr/local/bin" "$root/usr/local/share/wayland-sessions" "$root/etc/sddm.conf.d"
cp "$payload/runtime/session/sugarplum-session.sh" "$root/usr/local/bin/sugarplum-session"
cp "$payload/runtime/session/sddm/sugarplum.desktop" "$root/usr/local/share/wayland-sessions/sugarplum.desktop"
cp "$payload/runtime/session/sddm/sugarplum-sddm.conf" "$root/etc/sddm.conf.d/sugarplum.conf"
echo step clean
"#;

/// A machine for one test. Its folder goes away if the test passes.
pub(crate) struct Sandbox {
    pub(crate) machine: Machine,
    folder: PathBuf,
}

impl Sandbox {
    pub(crate) fn new(test: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("sugarplum-setup-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        // The parts for root learn it from the system, which has no links in it.
        let folder = folder.canonicalize().unwrap();
        for path in [
            "root/run/systemd/system",
            "root/opt",
            "bin",
            "set",
            "parts",
            "root/home",
        ] {
            fs::create_dir_all(folder.join(path)).unwrap();
        }
        let machine = machine_in(&folder);
        let sandbox = Self { machine, folder };
        sandbox.script(
            "bin/systemctl",
            r#"case $1 in
    show) cat "$here/set/state" ;;
    *) if [[ -e $here/set/$1 ]]; then . "$here/set/$1"; fi ;;
esac
"#,
        );
        sandbox.script("bin/install", "mkdir \"${@: -1}\"\n");
        sandbox.script("bin/systemd-run", ". \"$here/set/unpack\"\n");
        sandbox.script("bin/sudo", ". \"$here/set/sudo\"\nshift\nexec \"$@\"\n");
        sandbox.set("sudo", "");
        sandbox.script("bin/python3", ". \"$here/set/image-$3\"\n");
        sandbox.set("image-id", "echo 0123456789abcdef");
        sandbox.set("image-verify", "");
        // That of Debian. Not every system has one with its options.
        sandbox.script("bin/date", "echo \"day ${1#--date=@}\"\n");
        // This program again, as the part that the arguments name (part_as_root).
        let test = std::env::current_exe().unwrap();
        let part = format!(
            "mkdir -p \"$here/parts/$2\"\ncd \"$here/parts/$2\"\nprintf %s \"${{3:-}}\" > argument\nexec '{}' --exact --nocapture testing::part_as_root\n",
            test.display()
        );
        sandbox.script("bin/sugarplum", &part);
        // The real one is tested with runtime/install.sh.
        let payload = "root/usr/lib/sugarplum/payload";
        for (file, contents) in [
            ("runtime/image.py", "the builder"),
            ("runtime/session/sugarplum-session.sh", "the launcher"),
            ("runtime/session/sddm/sugarplum.desktop", "the entry"),
            ("runtime/session/sddm/sugarplum-sddm.conf", "the setting"),
            ("bin/sugarplum-windowserver", "the compositor"),
            ("bin/sugarplum-mach-relay", "the relay"),
            ("bin/sugarplum-render-server", "the render server"),
            ("darling/darling.tar.zst", "the archive"),
        ] {
            sandbox.write(&format!("{payload}/{file}"), contents);
        }
        let script = r#"if [[ $1 == in-use || $1 == restart-needed || $1 == tidy ]]; then . "$here/set/$1"; exit; fi
echo "step check"
echo "installed something"
. "$here/set/$1"
"#;
        sandbox.script(&format!("{payload}/runtime/install.sh"), script);
        sandbox.set("in-use", "");
        sandbox.set("tidy", "");
        sandbox.set("restart-needed", "exit 1");
        sandbox.write(
            "root/etc/os-release",
            "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nVERSION_ID=\"13\"\nID=debian\n",
        );
        let units = sandbox.folder.join("root/etc/systemd/system");
        fs::create_dir_all(&units).unwrap();
        symlink(
            "/usr/lib/systemd/system/sddm.service",
            units.join("display-manager.service"),
        )
        .unwrap();
        sandbox.set("state", "inactive");
        sandbox.set("install", "echo step clean");
        sandbox.set("unpack", "");
        sandbox
    }

    /// Writes a file in the folder of the test.
    pub(crate) fn write(&self, path: &str, contents: &str) {
        let path = self.folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
    }

    /// Copies the files of the package to another folder of the machine, and returns its name there.
    pub(crate) fn copy_package(&self, folder: &str) -> PathBuf {
        let from = self.machine.at(&paths::package_payload());
        let status = std::process::Command::new("cp")
            .args(["-R", "-p"])
            .args([from, self.machine.at(&HostPath::new(folder))])
            .status()
            .unwrap();
        assert!(status.success());
        folder.into()
    }

    /// From now on the stand-ins do what the real programs do: systemd runs the service, and install.sh installs.
    pub(crate) fn make_real(&self) {
        self.set("unpack", UNPACK);
        self.set("start", RUN_SERVICE);
        self.set("install", INSTALL);
        for command in ["rollback", "switch", "remove"] {
            self.set(command, "echo step switch\n");
        }
        self.set(
            "uninstall",
            "echo step remove\nrm -r \"$here/root/opt/sugarplum\"\n",
        );
    }

    fn script(&self, path: &str, body: &str) {
        let path = self.folder.join(path);
        let here = self.folder.display();
        fs::write(&path, format!("#!/bin/bash\nhere='{here}'\n{RECORD}{body}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// What a stand-in does. `state` is what systemctl says, the others are scripts.
    pub(crate) fn set(&self, name: &str, value: &str) {
        fs::write(self.folder.join("set").join(name), value).unwrap();
    }

    /// The stand-ins that ran, with their arguments. The folder of the test is left out.
    pub(crate) fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.folder.join("calls")).unwrap_or_default();
        let root = self.machine.root.display().to_string();
        let folder = self.folder.display().to_string();
        calls
            .lines()
            .map(|line| line.replace(&root, "").replace(&folder, ""))
            .collect()
    }

    /// Begins with no calls again.
    pub(crate) fn forget_calls(&self) {
        fs::remove_file(self.folder.join("calls")).unwrap();
    }

    /// The environments that the stand-ins had.
    pub(crate) fn environments(&self) -> String {
        fs::read_to_string(self.folder.join("environments")).unwrap()
    }

    pub(crate) fn read(&self, path: &HostPath) -> String {
        fs::read_to_string(self.machine.at(path)).unwrap()
    }

    /// Looks for the key in every file: what the stand-ins got, the progress, and everything in the machine.
    pub(crate) fn assert_no_key(&self, except: &[&HostPath]) {
        fn walk(folder: &Path, except: &[PathBuf]) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if except.contains(&path) {
                    continue;
                }
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    walk(&path, except);
                } else {
                    let contents = fs::read(&path).unwrap_or_default();
                    let found = contents.windows(KEY.len()).any(|part| part == KEY);
                    assert!(!found, "the key is in {}", path.display());
                }
            }
        }
        let except: Vec<_> = except.iter().map(|path| self.machine.at(path)).collect();
        walk(&self.folder, &except);
    }
}

/// The machine in the folder of a test.
fn machine_in(folder: &Path) -> Machine {
    let root = folder.join("root");
    let metadata = fs::metadata(&root).unwrap();
    let hash = |hex| sugarplum_installer_apple_media::Hash::from_hex(hex).unwrap();
    let trees = vec![
        Tree {
            name: "tools",
            extra: false,
            signature_file: false,
            layout: Layout::Flat,
            rules: &[Rule::Item("usr/bin/tool")],
            pins: vec![Pin::File("tool", hash(TOOL))].leak(),
        },
        Tree {
            name: "dyld",
            extra: false,
            signature_file: false,
            layout: Layout::Flat,
            rules: &[Rule::Item("dyld_shared_cache_x86_64")],
            pins: vec![Pin::File("dyld_shared_cache_x86_64", hash(CACHE))].leak(),
        },
    ];
    let release = Release {
        version: MacOsVersion {
            version: "11.0".into(),
            build: "1A1".into(),
        },
        trees: trees.leak(),
    };
    Machine {
        root,
        search_path: format!("{}:/usr/bin:/bin", folder.join("bin").display()).into(),
        program: folder.join("bin/sugarplum"),
        owner: Owner {
            user: Uid::from_raw(metadata.uid()),
            group: Gid::from_raw(metadata.gid()),
        },
        release: Box::leak(Box::new(release)),
        architecture: "x86_64".into(),
        is_root: false,
        user: Some(User {
            home: folder.join("root/home"),
            data_dir: "/home/.local/share".into(),
        }),
        version_of: |path| {
            let version = match &*fs::read_to_string(path).map_err(Error::Read)? {
                "an installer" => ("11.0", "1A1"),
                "another macOS" => ("12.0", "2B2"),
                _ => return Err(Error::NotAnInstaller("it is something else".into())),
            };
            Ok(MacOsVersion {
                version: version.0.into(),
                build: version.1.into(),
            })
        },
        check_key: |key| {
            if key == KEY {
                Ok(())
            } else {
                Err(KeyError::Wrong)
            }
        },
    }
}

/// Somebody who has the answers ready, and remembers what was said.
#[derive(Default)]
pub(crate) struct Person {
    /// `None` if there is nobody to ask.
    answers: Option<Mutex<VecDeque<String>>>,
    said: Mutex<Vec<String>>,
    pub(crate) interrupted: AtomicBool,
    /// Ctrl-C is pressed when this begins.
    pub(crate) interrupts_at: Option<&'static str>,
}

impl Person {
    pub(crate) fn new(answers: &[&str]) -> Self {
        let answers = answers.iter().map(|&answer| answer.to_owned()).collect();
        Self {
            answers: Some(Mutex::new(answers)),
            ..Self::default()
        }
    }

    fn add(&self, line: impl Into<String>) {
        self.said.lock().unwrap().push(line.into());
    }

    fn answer(&self, question: &str) -> Option<String> {
        self.add(format!("asked: {question}"));
        self.answers.as_ref().unwrap().lock().unwrap().pop_front()
    }

    pub(crate) fn text(&self) -> String {
        self.said.lock().unwrap().join("\n")
    }

    pub(crate) fn front<'a>(&'a self, sandbox: &'a Sandbox) -> Front<'a> {
        Front {
            machine: &sandbox.machine,
            face: self,
            interrupted: &self.interrupted,
        }
    }

    /// What was said has this.
    #[track_caller]
    pub(crate) fn heard(&self, text: &str) {
        let said = self.text();
        assert!(said.contains(text), "{text}\n--- is not in\n{said}");
    }

    #[track_caller]
    pub(crate) fn did_not_hear(&self, text: &str) {
        let said = self.text();
        assert!(!said.contains(text), "{text}\n--- is in\n{said}");
    }
}

impl Face for Person {
    fn say(&self, tone: Tone, text: &str) {
        self.add(format!("{tone:?}: {text}"));
    }

    fn problem(&self, problem: &Problem) {
        self.add(format!("Problem: {} | {}", problem.what, problem.next));
        if let Some(detail) = &problem.detail {
            self.add(format!("Detail: {detail}"));
        }
    }

    fn can_ask(&self) -> bool {
        self.answers.is_some()
    }

    fn ask_installer(&self) -> Option<String> {
        self.answer("installer")
    }

    fn ask_key(&self) -> Option<Zeroizing<String>> {
        self.answer("key").map(Zeroizing::new)
    }

    fn confirm(&self, question: &str) -> Option<bool> {
        self.answer(question).map(|answer| answer == "yes")
    }

    fn begin(&self, what: &str) {
        self.add(format!("Begin: {what}"));
        if self.interrupts_at == Some(what) {
            self.interrupted.store(true, Ordering::Relaxed);
        }
    }

    fn progress(&self, _done: u64, _total: u64) {}

    fn end(&self, end: End) {
        self.add(format!("End: {end:?}"));
    }
}

pub(crate) fn key() -> &'static str {
    str::from_utf8(KEY).unwrap()
}

/// A machine with an installer in the home, and nothing installed.
pub(crate) fn new_machine(test: &str) -> Sandbox {
    let sandbox = Sandbox::new(&format!("command-{test}"));
    sandbox.make_real();
    sandbox.write("root/home/Big Sur.iso", "an installer");
    sandbox.write("root/home/Monterey.iso", "another macOS");
    sandbox.write("root/home/notes.txt", "notes");
    sandbox
}

/// Adds a complete version whose image is there, which was installed so many seconds after 1970.
pub(crate) fn add_version(
    sandbox: &Sandbox,
    id: &str,
    image: &str,
    name: Option<&str>,
    seconds: u64,
) {
    let folder = format!("root/opt/sugarplum/versions/{id}");
    sandbox.write(&format!("{folder}/image-id"), &format!("{image}\n"));
    if let Some(name) = name {
        sandbox.write(&format!("{folder}/name"), &format!("{name}\n"));
    }
    sandbox.write(&format!("root/opt/sugarplum/images/{image}/image.json"), "");
    let image_id = paths::image_id(&paths::installed_version(id));
    fs::File::options()
        .write(true)
        .open(sandbox.machine.at(&image_id))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// The same with Sugarplum installed, and all that led to it forgotten.
pub(crate) fn installed_machine(test: &str) -> Sandbox {
    let sandbox = new_machine(test);
    let person = Person::new(&["~/Big Sur.iso", key()]);
    with_vars(&[], || {
        setup(person.front(&sandbox), SetupOptions::default())
    })
    .unwrap_or_else(|_| panic!("{}", person.text()));
    sandbox.forget_calls();
    sandbox
}

pub(crate) fn no_sudo(sandbox: &Sandbox) {
    let calls = sandbox.calls();
    assert!(
        !calls.iter().any(|call| call.starts_with("sudo")),
        "{calls:?}"
    );
}

/// Runs `setup` without variables.
pub(crate) fn set_up(
    sandbox: &Sandbox,
    person: &Person,
    options: SetupOptions,
) -> Result<(), Unfinished> {
    with_vars(&[], || setup(person.front(sandbox), options))
}

/// Is not a test but `sugarplum internal PART` for the stand-ins, which run this program in the folder `parts/PART`.
#[test]
fn part_as_root() {
    let here = std::env::current_dir().unwrap();
    let (Some(part), Some(parts)) = (here.file_name(), here.parent()) else {
        return;
    };
    if parts.file_name() != Some("parts".as_ref()) {
        return;
    }
    let mut machine = machine_in(parts.parent().unwrap());
    machine.is_root = true;
    // The argument of the part.
    let version = || fs::read_to_string("argument").unwrap().parse().unwrap();
    // The test framework has begun a line.
    println!();
    match part.to_str().unwrap() {
        "start" => {
            let result = start(&machine, std::io::stdin(), &GO_ON).map_err(|error| error.outcome());
            let outcome = result.err().unwrap_or_else(Outcome::ok);
            Writer::new(std::io::stdout())
                .write(Event::Result(outcome))
                .unwrap();
        }
        "run" => {
            let _ = run(&machine);
            clean_up(&machine);
        }
        "rollback" => drop(change(&machine, &Change::Rollback, std::io::stdout())),
        "switch" => drop(change(
            &machine,
            &Change::Switch(version()),
            std::io::stdout(),
        )),
        "remove" => drop(change(
            &machine,
            &Change::Remove(version()),
            std::io::stdout(),
        )),
        "uninstall" => drop(change(&machine, &Change::Uninstall, std::io::stdout())),
        part => panic!("{part}"),
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}
