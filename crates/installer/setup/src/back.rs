//! `sugarplum rollback` and `sugarplum uninstall`, as far as they need no root.

use std::fs;

use sugarplum_paths::{self as paths, HostPath};

use crate::direct::Change;
use crate::face::{End, Problem, Tone, Unfinished};
use crate::follow::as_root;
use crate::front::{Front, problem_of};
use crate::progress::Code;
use crate::versions;

/// Goes back to the version before. `is_sure` says not to ask.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn rollback(front: Front<'_>, is_sure: bool) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    face.say(Tone::Title, "Going back to the earlier version");
    front.refuse_setup("rollback")?;
    front.check_package()?;
    if fs::metadata(machine.at(&paths::previous_payload())).is_err() {
        return front.fail(&Problem::of(Code::NoPrevious, "rollback"));
    }
    let all = versions::installed(machine);
    let previous = all.iter().find(|version| version.is_previous);
    let name = previous
        .and_then(|previous| previous.name.as_ref())
        .map_or_else(String::new, |name| format!(", {name}"));
    let date = previous
        .and_then(|previous| previous.date(machine))
        .map_or_else(String::new, |date| format!(", installed on {date}"));
    face.say(
        Tone::Plain,
        &format!("This goes back to the version you had before{name}{date}."),
    );
    if let Some(chosen) = all.iter().find(|version| version.is_chosen) {
        let text = format!(
            "The version in use is only a temporary one. This ends its use, and goes back from {}.",
            chosen.title()
        );
        face.say(Tone::Plain, &text);
    }
    face.say(
        Tone::Plain,
        "Your own files stay as they are. If you change your mind, run `sugarplum rollback` again to come back to this version.",
    );
    front.ask_and_do("Go back to it?", is_sure, "rollback", &Change::Rollback)?;
    face.say(Tone::Title, "You have the earlier version now");
    face.say(
        Tone::Plain,
        "It starts the next time you log in to Sugarplum.",
    );
    Ok(())
}

/// Removes everything that a setup installed. `is_sure` says not to ask.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn uninstall(front: Front<'_>, is_sure: bool) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    face.say(Tone::Title, "Removing Sugarplum");
    front.refuse_setup("uninstall")?;
    let has_rest = |path: &HostPath| fs::symlink_metadata(machine.at(path)).is_ok();
    // Whatever is in the folder, as the package's prerm sees it too: a setup or a removal that was cut short can have left something.
    if !has_rest(&paths::installed_dir())
        && !has_rest(&paths::installed_key())
        && !paths::login_files()
            .iter()
            .any(|file| has_rest(&file.place))
    {
        face.say(
            Tone::Good,
            "Sugarplum isn't set up on this computer, so there is nothing to remove.",
        );
        return Ok(());
    }
    front.check_package()?;
    face.say(Tone::Plain, "This goes:");
    face.say(Tone::Item, "Sugarplum and macOS's files in /opt/sugarplum");
    face.say(Tone::Item, "Your decryption key in /etc/sugarplum");
    face.say(Tone::Item, "Sugarplum's entry on the login screen");
    face.say(Tone::Plain, "This stays:");
    let own = machine
        .user
        .as_ref()
        .map(|user| paths::user_prefix(&user.data_dir))
        .filter(|prefix| machine.at(prefix).exists());
    let home = own.map_or_else(
        || "The files that people made in Sugarplum, in ~/.local/share/sugarplum of each home".to_owned(),
        |own| {
            format!(
                "Your files from Sugarplum, in {}, and those of others in ~/.local/share/sugarplum of their homes",
                own.as_ref().display()
            )
        },
    );
    face.say(Tone::Item, &home);
    face.say(
        Tone::Item,
        "The Sugarplum package, with this command. You can remove it with apt",
    );
    front.ask_and_do(
        "Remove Sugarplum?",
        is_sure,
        "uninstall",
        &Change::Uninstall,
    )?;
    face.say(Tone::Title, "Sugarplum is removed");
    face.say(
        Tone::Plain,
        "To use it again, run `sugarplum setup`. It needs the installer and your key again.",
    );
    Ok(())
}

impl Front<'_> {
    pub(crate) fn refuse_setup(&self, command: &str) -> Result<(), Unfinished> {
        if self.is_setup_running()? {
            return self.fail(&Problem::new(
                "A setup is running right now.",
                format!("Wait until it is done, then run `sugarplum {command}` again."),
            ));
        }
        Ok(())
    }

    /// Does it as root, after the user has agreed. `command` is what the user ran.
    pub(crate) fn ask_and_do(
        &self,
        question: &str,
        is_sure: bool,
        command: &str,
        change: &Change,
    ) -> Result<(), Unfinished> {
        self.check_sudo(command)?;
        if !is_sure {
            if !self.face.can_ask() {
                return self.fail(&Problem::new(
                    "This needs a yes, and there is nobody to ask here. Nothing was changed.",
                    format!("If you are sure, run `sugarplum {command} --yes`."),
                ));
            }
            if self.face.confirm(question) != Some(true) {
                return self.nothing_changed();
            }
        }
        let outcome = as_root(self.machine, &change.arguments(), None, &mut |event| {
            self.show(event);
        });
        let outcome = self.outcome_of(outcome, command)?;
        self.face.end(if outcome.code == Code::Ok {
            End::Done
        } else {
            End::Failed
        });
        if outcome.code == Code::Ok {
            Ok(())
        } else {
            self.fail(&problem_of(&outcome, command))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Person, installed_machine, new_machine, no_sudo};
    use crate::update;

    #[test]
    fn a_rollback_asks_first() {
        let sandbox = installed_machine("rollback");
        let person = Person::default();
        assert_eq!(
            rollback(person.front(&sandbox), true),
            Err(Unfinished::Failed)
        );
        person.heard("There is no earlier version to go back to.");

        sandbox.write(
            "root/opt/sugarplum/payload.previous/image-id",
            "0123456789abcdef\n",
        );
        let person = Person::default();
        assert_eq!(
            rollback(person.front(&sandbox), false),
            Err(Unfinished::Failed)
        );
        person.heard("run `sugarplum rollback --yes`");
        let person = Person::new(&["no"]);
        assert_eq!(
            rollback(person.front(&sandbox), false),
            Err(Unfinished::Interrupted)
        );
        no_sudo(&sandbox);

        let person = Person::new(&["yes"]);
        rollback(person.front(&sandbox), false).unwrap();
        person.heard("run `sugarplum rollback` again to come back to this version");
        person.heard("Begin: Switching over\nEnd: Done\nTitle: You have the earlier version now");
        let calls = sandbox.calls();
        assert!(
            calls.contains(&"sudo -- /bin/sugarplum internal rollback".to_owned()),
            "{calls:?}"
        );
        assert_eq!(calls.last().unwrap(), "install.sh rollback --progress");

        sandbox.set(
            "rollback",
            "echo 'bin/a: has another content'; echo 'install.sh: damaged' >&2; exit 9",
        );
        let person = Person::default();
        assert_eq!(
            rollback(person.front(&sandbox), true),
            Err(Unfinished::Failed)
        );
        person.heard("That version is damaged, so you still have the one you had.");
        person.heard("bin/a: has another content");
    }

    #[test]
    fn an_uninstall_says_what_goes_and_what_stays() {
        let sandbox = installed_machine("uninstall");
        sandbox.write("root/home/.local/share/sugarplum/prefix/file", "mine");
        let person = Person::new(&[]);
        assert_eq!(
            uninstall(person.front(&sandbox), false),
            Err(Unfinished::Interrupted)
        );
        person.heard("Nothing was changed.");
        no_sudo(&sandbox);

        let person = Person::new(&["yes"]);
        uninstall(person.front(&sandbox), false).unwrap();
        person.heard("Item: Your files from Sugarplum, in /home/.local/share/sugarplum/prefix");
        person.heard("Title: Sugarplum is removed");
        assert!(!sandbox.machine.at(&paths::installed_dir()).exists());
    }

    #[test]
    fn an_uninstall_of_nothing_is_done() {
        let sandbox = new_machine("uninstall-nothing");
        let person = Person::default();
        uninstall(person.front(&sandbox), false).unwrap();
        person.heard("there is nothing to remove");
        no_sudo(&sandbox);
    }

    #[test]
    fn an_uninstall_takes_what_was_cut_short() {
        for path in [
            "setup/apple.partial/dyld/file",
            "images/0123456789abcdef.new-remove/lib/file",
            "payload.new-abcdef/file",
        ] {
            let sandbox = new_machine("uninstall-rest");
            sandbox.write(&format!("root/opt/sugarplum/{path}"), "?");
            let person = Person::default();
            uninstall(person.front(&sandbox), true).unwrap();
            person.heard("Title: Sugarplum is removed");
            assert!(!sandbox.machine.at(&paths::installed_dir()).exists());
        }
    }

    #[test]
    fn the_direct_parts_and_the_service_keep_each_other_out() {
        let sandbox = installed_machine("lock");
        // An uninstall that begins after the user's side has looked.
        sandbox.set("sudo", "echo active > \"$here/set/state\"");
        let person = Person::default();
        assert_eq!(
            uninstall(person.front(&sandbox), true),
            Err(Unfinished::Failed)
        );
        person.heard("Sugarplum is busy");
        sandbox.set("state", "inactive");

        // A setup that begins while an uninstall runs.
        sandbox.set("sudo", "");
        let lock = fs::File::open(sandbox.machine.at(&paths::setup_lock())).unwrap();
        lock.lock().unwrap();
        sandbox.write("root/usr/lib/sugarplum/payload/runtime/image.py", "newer");
        let person = Person::default();
        assert_eq!(
            update(person.front(&sandbox), None),
            Err(Unfinished::Failed)
        );
        person.heard("Sugarplum is busy");
    }
}
