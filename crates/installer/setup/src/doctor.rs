//! `sugarplum doctor`: a list of what is right and what is not, with a way to fix each problem.

use sugarplum_paths as paths;

use crate::computer;
use crate::face::{End, Problem, Tone, Unfinished};
use crate::front::Front;
use crate::inspect::{self, Finding};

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
            "A setup is running, so the rest can't be checked now. Run `sugarplum setup` to see how far it is.",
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
    report(
        "The installation",
        "The installation is complete.",
        "The installation isn't complete, so nobody can log in to Sugarplum.",
        "Run `sugarplum setup`. It finishes what is missing.",
        &complete,
    );
    let files = inspect::files(machine);
    if complete.is_right() {
        // The files can be right and still not be those of the package that apt has just installed.
        match &files {
            Finding::Right => face.say(Tone::Good, "This is the version that apt installed."),
            Finding::Unknown(why) => face.say(
                Tone::Unchecked,
                &format!("Sugarplum's own files: not checked ({why})."),
            ),
            Finding::Missing | Finding::Wrong(_) => face.say(
                Tone::Warning,
                "The installed files aren't those of the package, for example because apt has a newer version. Run `sugarplum update`.",
            ),
        }
        face.begin("Checking the system files");
        let contents = inspect::image_contents(machine, &paths::current_image(), face);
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
        "Run `sugarplum setup`.",
        &inspect::login(machine),
    );
    if inspect::needs_restart(machine) {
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::PathBuf;

    use super::*;
    use crate::testing::{Person, Sandbox, installed_machine};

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
