//! `sugarplum doctor`: a list of what is right and what is not, with a way to fix each problem.

use sugarplum_paths as paths;

use crate::computer;
use crate::face::{End, Problem, Tone, Unfinished};
use crate::front::Front;
use crate::inspect::{self, Finding};
use crate::machine::Machine;
use crate::source::Source;
use crate::versions::{self, VersionKey};

/// Checks the installation. It changes nothing and needs no root.
///
/// # Errors
///
/// If something is broken. The user knows it already.
pub fn doctor(front: Front<'_>) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    face.say(Tone::Title, "Checking Sugarplum");
    let mut broken = 0;
    match computer::check(machine) {
        Ok(system) => face.say(
            Tone::Good,
            &format!("Sugarplum can run on this computer ({system})."),
        ),
        Err(problem) => {
            face.problem(&problem);
            broken += 1;
        }
    }
    if front.is_setup_running()? {
        face.say(
            Tone::Plain,
            "A setup is running, so the rest can't be checked now. Wait until it is done, then run `sugarplum doctor` again.",
        );
        return Ok(());
    }
    front.check_package()?;
    match computer::login_screen(machine).warning() {
        Some(warning) => face.say(Tone::Warning, &warning),
        None => face.say(Tone::Good, "The login screen is SDDM."),
    }
    if !inspect::is_installed(machine) {
        return front.fail(&Problem::new(
            "Sugarplum isn't set up on this computer yet.",
            "Run `sugarplum setup`.",
        ));
    }

    let mut report =
        |what: &str, right: &str, wrong: &str, fix: &str, finding: &Finding| match finding {
            Finding::Right => face.say(Tone::Good, right),
            Finding::Unknown(why) => {
                face.say(Tone::Unchecked, &format!("{what}: not checked ({why})."))
            }
            Finding::Missing | Finding::Wrong(_) => {
                broken += 1;
                face.problem(&Problem::new(wrong, fix).because(finding.why()));
            }
        };

    face.begin("Checking macOS's files");
    let apple = inspect::apple(machine, face, front.interrupted);
    face.end(End::Left);
    let apple = apple?;
    report(
        "macOS's files",
        "macOS's files are complete.",
        "Some of macOS's files are missing or damaged.",
        "Run `sugarplum setup`. It needs the macOS installer once more.",
        &apple,
    );
    report(
        "The decryption key",
        "Your decryption key works.",
        "Your decryption key is missing or damaged.",
        "Run `sugarplum setup` and paste it again.",
        &inspect::key(machine),
    );
    let complete = inspect::is_complete(machine);
    // A setup would put the version of the package in the place of one with a name.
    let to_finish = unfinished(machine).map(|key| {
        format!("Run `sugarplum switch {key}`. It finishes the switch to that version, which was cut short.")
    });
    report(
        "The installation",
        "The installation is complete.",
        "The installation isn't complete, so nobody can log in to Sugarplum.",
        to_finish
            .as_deref()
            .unwrap_or("Run `sugarplum setup`. It finishes what is missing."),
        &complete,
    );
    let files = inspect::files(machine, &Source::Package);
    // Only if they are others, as the same files can come from a folder too.
    let development = inspect::development(machine).filter(|_| !files.is_right());
    // Whose programs check the rest. A development version is only to be measured by itself, and what is installed is root's.
    let payload = if development.is_some() {
        paths::installed_payload()
    } else {
        paths::package_payload()
    };
    if complete.is_right() {
        let all = versions::installed(machine);
        let named = all.iter().find(|version| version.is_in_use);
        if let Some(name) = named.and_then(|version| version.name.as_ref()) {
            face.say(Tone::Plain, &format!("The version in use is {name}."));
        }
        if let Some(chosen) = all.iter().find(|version| version.is_chosen)
            && let Some(key) = versions::key(&all, chosen)
        {
            let text = format!(
                "The version in use is only a temporary one. The chosen one is {}. Run `sugarplum switch {key}` to go back to it.",
                chosen.title()
            );
            face.say(Tone::Plain, &text);
        }
        // The files can be right and still not be those of the package that apt has just installed.
        match (&files, &development) {
            (_, Some(folder)) => {
                face.say(
                    Tone::Plain,
                    &format!("This is a development version, from {folder}. Run `sugarplum update` to switch to the version that apt installed."),
                );
                let found = inspect::development_files(machine);
                if !found.is_right() {
                    report(
                        "Its files",
                        "",
                        "Some of the files of the development version are missing or damaged.",
                        "Install it again with `sugarplum update --from FOLDER`, or switch with `sugarplum update`.",
                        &found,
                    );
                }
            }
            (Finding::Right, None) => {
                face.say(Tone::Good, "This is the version that apt installed.");
            }
            (Finding::Unknown(why), None) => face.say(
                Tone::Unchecked,
                &format!("Sugarplum's own files: not checked ({why})."),
            ),
            (Finding::Missing | Finding::Wrong(_), None) => face.say(
                Tone::Warning,
                "The installed files aren't those of the package, for example because apt has a newer version. Run `sugarplum update`.",
            ),
        }
        face.begin("Checking the system files");
        let contents = inspect::image_contents(machine, &payload, &paths::current_image(), face);
        face.end(End::Left);
        if front.is_interrupted() {
            return Err(Unfinished::Interrupted);
        }
        report(
            "The system files",
            "The system files are intact.",
            "Some of the system files were changed or damaged.",
            "Run `sugarplum setup`. It repairs them.",
            &contents,
        );
    }
    report(
        "The login screen",
        "Sugarplum's files for the login screen are in place.",
        "Sugarplum's files for the login screen are missing or damaged.",
        to_finish.as_deref().unwrap_or("Run `sugarplum setup`."),
        &inspect::login(machine, &payload),
    );
    if inspect::needs_restart(machine, &payload) {
        face.say(
            Tone::Warning,
            "The login screen doesn't know Sugarplum yet. Restart the computer.",
        );
    }
    if machine.at(&paths::previous_payload()).exists() {
        face.begin("Checking the earlier version");
        let previous = inspect::previous_contents(machine, face);
        face.end(End::Left);
        if front.is_interrupted() {
            return Err(Unfinished::Interrupted);
        }
        match previous {
            Finding::Right => face.say(
                Tone::Good,
                "The earlier version is intact, so you can go back to it.",
            ),
            Finding::Unknown(why) => face.say(
                Tone::Unchecked,
                &format!("The earlier version: not checked ({why}). `sugarplum rollback` checks it before it goes back."),
            ),
            Finding::Missing | Finding::Wrong(_) => face.say(
                Tone::Warning,
                "The earlier version is damaged, so you can't go back to it. The next update replaces it.",
            ),
        }
    }

    if broken == 0 {
        face.say(Tone::Title, "Sugarplum is fine");
        Ok(())
    } else {
        let problems = if broken == 1 {
            "1 problem"
        } else {
            &format!("{broken} problems")
        };
        face.say(Tone::Title, &format!("Found {problems}"));
        Err(Unfinished::Failed)
    }
}

/// What to switch to if only the end of a switch is missing: the version in use, or the chosen one instead of a temporary one. It is `None`
/// if that version has no name or can't be used.
fn unfinished(machine: &Machine) -> Option<VersionKey> {
    if inspect::is_switched(machine) {
        return None;
    }
    let all = versions::installed(machine);
    let version = all
        .iter()
        .find(|version| version.is_chosen)
        .or_else(|| all.iter().find(|version| version.is_in_use))?;
    if version.name.is_some() && version.has_image {
        versions::key(&all, version)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    use sugarplum_paths::HostPath;

    use super::*;
    use crate::testing::{Person, Sandbox, add_version, installed_machine};

    #[test]
    fn a_healthy_installation_has_no_problem() {
        let sandbox = installed_machine("doctor");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
        person.heard("Title: Sugarplum is fine");
        person.did_not_hear("Problem");
        assert!(
            sandbox.calls().iter().all(|call| [
                "systemctl show",
                "python3",
                "install.sh restart-needed"
            ]
            .iter()
            .any(|start| call.starts_with(start))),
            "{:?}",
            sandbox.calls()
        );
    }

    #[test]
    fn a_doctor_finds_each_problem() {
        let found = |name: &str, change: &dyn Fn(&Sandbox), expected: &[&str], problems: usize| {
            let sandbox = installed_machine(&format!("doctor-{name}"));
            change(&sandbox);
            let person = Person::default();
            let result = doctor(person.front(&sandbox));
            assert_eq!(result.is_err(), problems > 0, "{name}: {}", person.text());
            for expected in expected {
                person.heard(expected);
            }
            let count = person.text().matches("Problem: ").count();
            assert_eq!(count, problems, "{name}: {}", person.text());
        };
        found(
            "two",
            &|sandbox| {
                sandbox.write("root/etc/sugarplum/dsmos-key", "short");
                sandbox.write("root/opt/sugarplum/apple/20G1443/tools/tool", "damaged");
            },
            &[
                "Some of macOS's files",
                "Your decryption key is",
                "Found 2 problems",
            ],
            2,
        );
        found(
            "newer-package",
            &|sandbox| {
                let package = "root/usr/lib/sugarplum/payload/bin/sugarplum-windowserver";
                sandbox.write(package, "newer");
            },
            &[
                "Warning: The installed files aren't those of the package",
                "`sugarplum update`",
            ],
            0,
        );
        found(
            "cut-short",
            &|sandbox| sandbox.write("root/opt/sugarplum/payload/image-id", "fedcba9876543210\n"),
            &["The installation isn't complete"],
            1,
        );
        found(
            "image",
            &|sandbox| sandbox.set("image-verify", "echo 'lib/a: has another content'; exit 1"),
            &[
                "Some of the system files were changed",
                "Detail: lib/a: has another content",
            ],
            1,
        );
        found(
            "login",
            &|sandbox| {
                fs::remove_file(sandbox.machine.root.join("etc/sddm.conf.d/sugarplum.conf"))
                    .unwrap();
            },
            &[
                "Sugarplum's files for the login screen are",
                "Found 1 problem",
            ],
            1,
        );
        found(
            "restart",
            &|sandbox| sandbox.set("restart-needed", ""),
            &["Restart the computer."],
            0,
        );
    }

    #[test]
    fn a_development_version_is_no_problem() {
        let sandbox = installed_machine("doctor-development");
        // The launcher too, which is installed from there.
        let launcher = "runtime/session/sugarplum-session.sh";
        sandbox.write(&format!("root/opt/sugarplum/payload/{launcher}"), "newer");
        sandbox.write("root/usr/local/bin/sugarplum-session", "newer");
        let note = "root/opt/sugarplum/payload/development";
        let long = format!("/{}", "a".repeat(5000));
        for (text, shown) in [
            ("/home/me/build\n", "/home/me/build"),
            ("/home/me/a build\nmore\n", "/home/me/a build"),
            ("/a\tb\u{1b}[2J\u{9b}\n", "/a?b?[2J?"),
            ("", "an unknown folder"),
            (&long, &long[..4096]),
        ] {
            sandbox.write(note, text);
            let person = Person::default();
            assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
            person.heard(&format!("Plain: This is a development version, from {shown}. Run `sugarplum update` to switch to the version that apt installed."));
            person.did_not_hear("Warning");
            person.heard("Title: Sugarplum is fine");
        }

        // Its own programs have looked at it, and not those of the package.
        let calls = sandbox.calls();
        let verify = "python3 -I /opt/sugarplum/payload/runtime/image.py verify ";
        assert!(
            calls.iter().any(|call| call.starts_with(verify)),
            "{calls:?}"
        );
        assert!(
            !calls.iter().any(|call| call.contains("/usr/lib/sugarplum")),
            "{calls:?}"
        );

        // What is wrong with one is still found.
        sandbox.write("root/usr/local/bin/sugarplum-session", "the launcher");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Err(Unfinished::Failed));
        person.heard("Problem: Sugarplum's files for the login screen are");
    }

    #[test]
    fn the_version_in_use_has_a_name() {
        let sandbox = installed_machine("doctor-name");
        sandbox.write("root/opt/sugarplum/payload/name", "issue-1\n");
        for (id, name) in [("00000000000a", Some("issue-2")), ("00000000000b", None)] {
            add_version(&sandbox, id, "aaaaaaaaaaaaaaaa", name, 0);
        }
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
        person.heard("Plain: The version in use is issue-1.");
        person.did_not_hear("temporary");
        for (id, title, key) in [
            ("00000000000a", "issue-2 (00000000000a)", "issue-2"),
            ("00000000000b", "no name (00000000000b)", "00000000000b"),
        ] {
            let link = sandbox.machine.at(&paths::chosen_payload());
            symlink(format!("versions/{id}"), &link).unwrap();
            let person = Person::default();
            assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
            person.heard(&format!("The version in use is only a temporary one. The chosen one is {title}. Run `sugarplum switch {key}` to go back to it."));
            fs::remove_file(link).unwrap();
        }
    }

    #[test]
    fn a_switch_that_was_cut_short_can_be_finished() {
        let cut = |name: &str, change: &dyn Fn(&Sandbox), expected: &str| {
            let sandbox = installed_machine(&format!("doctor-{name}"));
            let image = sandbox.machine.at(&paths::current_image());
            add_version(&sandbox, "00000000000a", "aaaaaaaaaaaaaaaa", Some("two"), 0);
            fs::remove_file(&image).unwrap();
            symlink("images/aaaaaaaaaaaaaaaa", &image).unwrap();
            sandbox.write(
                "root/opt/sugarplum/images/aaaaaaaaaaaaaaaa/image.json",
                r#"{"format": 1, "id": "aaaaaaaaaaaaaaaa"}"#,
            );
            change(&sandbox);
            let person = Person::default();
            let result = doctor(person.front(&sandbox));
            assert_eq!(result, Err(Unfinished::Failed), "{name}");
            person.heard("The installation isn't complete");
            person.heard(expected);
        };
        let name = |sandbox: &Sandbox| {
            sandbox.write("root/opt/sugarplum/payload/name", "one\n");
        };
        cut("cut", &name, "Run `sugarplum switch one`. It finishes");
        cut(
            "cut-temporary",
            &|sandbox| {
                name(sandbox);
                let link = sandbox.machine.at(&paths::chosen_payload());
                symlink("versions/00000000000a", link).unwrap();
            },
            "Run `sugarplum switch two`. It finishes",
        );
        // These need a setup.
        cut("cut-package", &|_| {}, "Run `sugarplum setup`. It finishes");
        cut(
            "cut-image",
            &|sandbox| {
                name(sandbox);
                sandbox.write("root/opt/sugarplum/payload/image-id", "fedcba9876543210\n");
            },
            "Run `sugarplum setup`. It finishes",
        );
    }

    #[test]
    fn a_development_version_has_all_its_files() {
        let compositor = "/opt/sugarplum/payload/bin/sugarplum-windowserver";
        for (name, change, expected) in [
            ("missing", "rm", "is missing"),
            ("folder", "rm FILE; mkdir", "is something else"),
            // Not opened, which would wait for somebody to write.
            ("pipe", "rm FILE; mkfifo", "is something else"),
            ("closed", "chmod 0", "ermission denied"),
        ] {
            if name == "closed" && rustix::process::geteuid().is_root() {
                // Root can read everything.
                continue;
            }
            let sandbox = installed_machine(&format!("doctor-development-{name}"));
            sandbox.write("root/opt/sugarplum/payload/development", "/home/me/build\n");
            let file = sandbox.machine.at(&HostPath::new(compositor));
            let script = format!("{} FILE", change).replace("FILE", "\"$1\"");
            let status = std::process::Command::new("sh")
                .args(["-c", &script, "sh"])
                .arg(&file)
                .status();
            assert!(status.unwrap().success(), "{name}");
            let person = Person::default();
            let result = doctor(person.front(&sandbox));
            assert_eq!(result, Err(Unfinished::Failed), "{name}");
            person.heard("Problem: Some of the files of the development version are missing");
            person.heard(compositor);
            person.heard(expected);
            person.heard("Found 1 problem");
        }
    }

    #[test]
    fn the_files_of_the_package_are_no_development_version() {
        let sandbox = installed_machine("doctor-same");
        sandbox.write("root/opt/sugarplum/payload/development", "/home/me/build\n");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
        person.heard("Good: This is the version that apt installed.");
        person.did_not_hear("development");
    }

    #[test]
    fn an_image_without_a_list_is_damaged_too() {
        let sandbox = installed_machine("image-list");
        for (text, expected) in [
            (
                "image.py: it is not an image of ours: no JSON",
                "Problem: Some of the system files",
            ),
            (
                "image.py: [Errno 13] Permission denied",
                "Problem: Some of the system files",
            ),
            ("python3: out of memory", "Unchecked: The system files"),
        ] {
            sandbox.set("image-verify", &format!("echo '{text}' >&2; exit 1"));
            let person = Person::default();
            let _ = doctor(person.front(&sandbox));
            person.heard(expected);
        }
    }

    #[test]
    fn what_a_session_can_not_read_is_broken() {
        let image = |sandbox: &Sandbox| {
            let link = sandbox.machine.at(&paths::current_image());
            link.canonicalize().unwrap()
        };
        let closed = |name: &str, path: &dyn Fn(&Sandbox) -> PathBuf, expected: &str| {
            let sandbox = installed_machine(&format!("doctor-closed-{name}"));
            let path = path(&sandbox);
            let mode = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let before = fs::metadata(&path).unwrap().permissions().mode();
            // The files are the user's here, so what is closed to everybody else is closed to all.
            mode(if name == "image" { 0o700 } else { 0 });
            let person = Person::default();
            let result = doctor(person.front(&sandbox));
            mode(before);
            assert_eq!(result, Err(Unfinished::Failed), "{name}: {}", person.text());
            person.heard(expected);
            person.heard("| Run `sugarplum setup`");
            person.did_not_hear("Unchecked");
        };
        // As install.sh closes it, which root sees too.
        let incomplete = "Problem: The installation isn't complete, so nobody can log in";
        closed("image", &image, incomplete);
        if rustix::process::geteuid().is_root() {
            // Root can read everything.
            return;
        }
        closed("image-for-all", &image, incomplete);
        let payload = |sandbox: &Sandbox| sandbox.machine.at(&paths::installed_payload());
        closed("payload", &payload, incomplete);
        let tools = |sandbox: &Sandbox| sandbox.machine.at(&paths::installed_apple()).join("tools");
        closed(
            "apple",
            &tools,
            "Problem: Some of macOS's files are missing or damaged.",
        );
        let key = |sandbox: &Sandbox| sandbox.machine.at(&paths::installed_key());
        closed(
            "key",
            &key,
            "Problem: Your decryption key is missing or damaged.",
        );
    }

    #[test]
    fn the_earlier_version_is_checked_by_its_own_program() {
        let sandbox = installed_machine("doctor-earlier");
        let earlier = "root/opt/sugarplum/payload.previous";
        sandbox.write(&format!("{earlier}/image-id"), "0123456789abcdef\n");
        let link = sandbox.machine.at(&paths::previous_image());
        symlink("images/0123456789abcdef", link).unwrap();
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
        person.heard("Warning: The earlier version is damaged");
        sandbox.write(&format!("{earlier}/runtime/image.py"), "its builder");
        let person = Person::default();
        assert_eq!(doctor(person.front(&sandbox)), Ok(()), "{}", person.text());
        person.heard("Good: The earlier version is intact");
        let verify = "python3 -I /opt/sugarplum/payload.previous/runtime/image.py verify ";
        let calls = sandbox.calls();
        assert!(
            calls.iter().any(|call| call.starts_with(verify)),
            "{calls:?}"
        );
    }

    #[test]
    fn a_closed_earlier_image_is_not_broken() {
        if rustix::process::geteuid().is_root() {
            // Root can read everything.
            return;
        }
        let sandbox = installed_machine("doctor-previous");
        sandbox.write(
            "root/opt/sugarplum/payload.previous/image-id",
            "fedcba9876543210\n",
        );
        let image = "root/opt/sugarplum/images/fedcba9876543210";
        sandbox.write(&format!("{image}/image.json"), "");
        let previous = sandbox.machine.at(&paths::previous_image());
        symlink("images/fedcba9876543210", &previous).unwrap();
        let mode = |mode| fs::set_permissions(&previous, fs::Permissions::from_mode(mode)).unwrap();
        mode(0);
        let person = Person::default();
        let result = doctor(person.front(&sandbox));
        mode(0o755);
        assert_eq!(result, Ok(()), "{}", person.text());
        person.heard("Unchecked: The earlier version: not checked (that needs root).");
    }
}
