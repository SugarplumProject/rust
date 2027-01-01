//! `sugarplum versions`, `sugarplum versions remove` and `sugarplum switch`, as far as they need no root. They are for developers, who have
//! several versions installed.

use crate::direct::Change;
use crate::face::{Problem, Tone, Unfinished};
use crate::front::Front;
use crate::inspect;
use crate::progress::Code;
use crate::versions::{self, Version, VersionKey};

/// Lists the installed versions, the newest first. It changes nothing and needs no root.
///
/// # Errors
///
/// If nothing is installed. The user knows it already.
pub fn versions(front: Front<'_>) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    let all = versions::installed(machine);
    if all.is_empty() {
        let problem = if inspect::is_installed(machine) {
            Problem::new(
                "The installation isn't complete.",
                "Run `sugarplum setup`. It finishes what is missing.",
            )
        } else {
            Problem::new(
                "Sugarplum isn't set up on this computer yet.",
                "Run `sugarplum setup`.",
            )
        };
        return front.fail(&problem);
    }
    face.say(Tone::Title, "Installed versions");
    let has_chosen = all.iter().any(|version| version.is_chosen);
    for version in &all {
        let mut text = version.title();
        if let Some(date) = version.date(machine) {
            text += &format!(", installed on {date}");
        }
        match &version.development {
            Some(folder) => text += &format!(", from {folder}"),
            None => text += ", from the package",
        }
        if version.is_in_use {
            text += if has_chosen {
                ". It is in use, but only for now"
            } else {
                ". It is in use"
            };
        }
        if version.is_chosen {
            text += ". It is in use again after the temporary one";
        }
        if version.is_previous {
            text += ". `sugarplum rollback` goes to it";
        }
        if !version.has_image {
            text += ". It can't be used, because its system files are gone";
        }
        face.say(Tone::Item, &format!("{text}."));
    }
    Ok(())
}

/// Switches to an installed version. `is_sure` says not to ask.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn switch(front: Front<'_>, version: &VersionKey, is_sure: bool) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    let command = format!("switch {version}");
    face.say(Tone::Title, "Switching to another version");
    front.refuse_setup(&command)?;
    front.check_package()?;
    let all = versions::installed(machine);
    let Some(found) = all.iter().find(|each| each.is(version)) else {
        return front.fail(&Problem::of(Code::NoVersion, &command));
    };
    let chosen = all.iter().find(|version| version.is_chosen);
    let is_unfinished = found.is_in_use && chosen.is_none();
    if is_unfinished && inspect::is_switched(machine) {
        face.say(
            Tone::Good,
            "That version is in use already. There is nothing to do.",
        );
        return Ok(());
    }
    let date = found
        .date(machine)
        .map_or_else(String::new, |date| format!(", installed on {date}"));
    let what = if is_unfinished {
        "finishes the switch"
    } else {
        "switches"
    };
    face.say(
        Tone::Plain,
        &format!("This {what} to {}{date}.", found.title()),
    );
    let back = match chosen {
        Some(chosen) if chosen.id == found.id => {
            "It ends the use of the temporary version.".to_owned()
        }
        // A rollback goes to whatever was in use before.
        None if is_unfinished => {
            "That version is in use already, but something cut the switch short.".to_owned()
        }
        Some(chosen) => format!(
            "If you change your mind, run `sugarplum rollback`. It goes to {}, as the version in use is only a temporary one.",
            chosen.title()
        ),
        None => "If you change your mind, run `sugarplum rollback` to come back to this version."
            .to_owned(),
    };
    face.say(
        Tone::Plain,
        &format!("Your own files stay as they are. {back}"),
    );
    front.ask_and_do(
        "Switch to it?",
        is_sure,
        &command,
        &Change::Switch(version.clone()),
    )?;
    face.say(Tone::Title, "You have that version now");
    face.say(
        Tone::Plain,
        "It starts the next time you log in to Sugarplum.",
    );
    Ok(())
}

/// Removes all installed versions of a name, or the one with an ID. `is_sure` says not to ask.
///
/// # Errors
///
/// Why it is not done. The user knows it already.
pub fn remove_versions(
    front: Front<'_>,
    version: &VersionKey,
    is_sure: bool,
) -> Result<(), Unfinished> {
    let Front { machine, face, .. } = front;
    let command = format!("versions remove {version}");
    face.say(Tone::Title, "Removing installed versions");
    front.refuse_setup(&command)?;
    front.check_package()?;
    let all = versions::installed(machine);
    let found: Vec<&Version> = all.iter().filter(|each| each.is(version)).collect();
    if found.is_empty() {
        return front.fail(&Problem::of(Code::NoVersion, &command));
    }
    if found
        .iter()
        .any(|version| version.is_in_use || version.is_chosen)
    {
        return front.fail(&Problem::of(Code::VersionNeeded, &command));
    }
    face.say(Tone::Plain, "This goes:");
    for version in &found {
        face.say(Tone::Item, &version.title());
    }
    face.say(
        Tone::Plain,
        "Your own files and the other versions stay as they are.",
    );
    if found.iter().any(|version| version.is_previous) {
        face.say(
            Tone::Warning,
            "`sugarplum rollback` goes to this one, so there will be no earlier version after that.",
        );
    }
    front.ask_and_do(
        "Remove it?",
        is_sure,
        &command,
        &Change::Remove(version.clone()),
    )?;
    face.say(Tone::Title, "It is removed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use sugarplum_paths as paths;

    use super::*;
    use crate::testing::{Person, Sandbox, add_version, installed_machine, new_machine, no_sudo};

    /// One of the package is in use. `one` was there before it, and `two` is another one.
    fn machine(test: &str) -> Sandbox {
        let sandbox = installed_machine(test);
        add_version(&sandbox, "00000000000a", "aaaaaaaaaaaaaaaa", Some("one"), 0);
        add_version(
            &sandbox,
            "00000000000b",
            "bbbbbbbbbbbbbbbb",
            Some("two"),
            86400,
        );
        sandbox.write(
            "root/opt/sugarplum/versions/00000000000b/development",
            "/home/me/a\u{1b}build\n",
        );
        lead(&sandbox, &paths::previous_payload(), "00000000000a");
        sandbox
    }

    fn lead(sandbox: &Sandbox, link: &paths::HostPath, id: &str) {
        symlink(format!("versions/{id}"), sandbox.machine.at(link)).unwrap();
    }

    #[test]
    fn the_list_says_what_each_version_is() {
        let sandbox = machine("list");
        let person = Person::default();
        versions(person.front(&sandbox)).unwrap();
        person.heard("Item: no name (000000000001), installed on ");
        person.heard(
            ", from the package. It is in use.\nItem: two (00000000000b), installed on day 86400",
        );
        person.heard(", from /home/me/a?build.\nItem: one (00000000000a), installed on day 0");
        person.heard("`sugarplum rollback` goes to it.");
        no_sudo(&sandbox);

        lead(&sandbox, &paths::chosen_payload(), "00000000000b");
        let image = sandbox
            .machine
            .at(&paths::installed_image("aaaaaaaaaaaaaaaa"));
        fs::remove_dir_all(image).unwrap();
        let person = Person::default();
        versions(person.front(&sandbox)).unwrap();
        person.heard("It is in use, but only for now.");
        person.heard("from /home/me/a?build. It is in use again after the temporary one.");
        person.heard("It can't be used, because its system files are gone.");
    }

    #[test]
    fn there_is_no_list_of_nothing() {
        let sandbox = new_machine("list-nothing");
        let person = Person::default();
        assert_eq!(versions(person.front(&sandbox)), Err(Unfinished::Failed));
        person.heard("Sugarplum isn't set up on this computer yet.");
    }

    #[test]
    fn a_switch_asks_first() {
        let sandbox = machine("switch");
        let two = "two".parse().unwrap();
        let person = Person::default();
        let result = switch(person.front(&sandbox), &two, false);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("run `sugarplum switch two --yes`");
        let person = Person::default();
        let result = switch(person.front(&sandbox), &"three".parse().unwrap(), true);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("There is no installed version with that name or ID.");
        // The one in use.
        let person = Person::default();
        switch(
            person.front(&sandbox),
            &"000000000001".parse().unwrap(),
            true,
        )
        .unwrap();
        person.heard("There is nothing to do.");
        no_sudo(&sandbox);

        let person = Person::new(&["yes"]);
        switch(person.front(&sandbox), &two, false).unwrap();
        person.heard("This switches to two (00000000000b), installed on day 86400");
        person.heard("run `sugarplum rollback` to come back to this version");
        person.heard("Title: You have that version now");
        let calls = sandbox.calls();
        assert!(
            calls.contains(&"sudo -- /bin/sugarplum internal switch two".to_owned()),
            "{calls:?}"
        );
        assert_eq!(calls.last().unwrap(), "install.sh switch two --progress");

        sandbox.set("switch", "echo 'install.sh: damaged' >&2; exit 9");
        let person = Person::default();
        let result = switch(person.front(&sandbox), &two, true);
        assert_eq!(result, Err(Unfinished::Failed));
        person.heard("That version is damaged, so you still have the one you had.");
    }

    #[test]
    fn a_switch_that_was_cut_short_is_finished() {
        let finished = |sandbox: &Sandbox, key: &str| {
            let person = Person::default();
            switch(person.front(sandbox), &key.parse().unwrap(), true).unwrap();
            person.heard("This finishes the switch to ");
            person.did_not_hear("There is nothing to do.");
            person.did_not_hear("sugarplum rollback");
            person.heard("Title: You have that version now");
            assert_eq!(
                sandbox.calls().last().unwrap(),
                &format!("install.sh switch {key} --progress")
            );
        };
        // Cut before the link to the image: it is the one of another version.
        let sandbox = machine("switch-cut");
        fs::remove_file(sandbox.machine.at(&paths::installed_payload())).unwrap();
        lead(&sandbox, &paths::installed_payload(), "00000000000b");
        for file in paths::login_files() {
            let copy = format!("root/opt/sugarplum/versions/00000000000b/{}", file.name);
            sandbox.write(&copy, &sandbox.read(&file.place));
        }
        finished(&sandbox, "two");
        // Cut after it, so only the files for the login screen are still the others.
        let sandbox = machine("switch-cut-late");
        sandbox.write("root/usr/local/bin/sugarplum-session", "another");
        finished(&sandbox, "000000000001");
    }

    #[test]
    fn a_switch_can_end_the_use_of_a_temporary_version() {
        let sandbox = machine("switch-temporary");
        lead(&sandbox, &paths::chosen_payload(), "00000000000b");
        for (key, expected) in [
            ("two", "It ends the use of the temporary version."),
            (
                "one",
                "It goes to two (00000000000b), as the version in use is only a temporary one.",
            ),
            // The temporary one, which stays then.
            ("000000000001", "It goes to two (00000000000b)"),
        ] {
            let person = Person::default();
            switch(person.front(&sandbox), &key.parse().unwrap(), true).unwrap();
            person.heard(expected);
        }
    }

    #[test]
    fn versions_are_removed_by_name() {
        let sandbox = machine("remove");
        let remove = |key: &str, person: &Person, is_sure| {
            remove_versions(person.front(&sandbox), &key.parse().unwrap(), is_sure)
        };
        let person = Person::default();
        for (key, expected) in [
            ("three", "There is no installed version"),
            ("000000000001", "That version is in use, or"),
        ] {
            assert_eq!(remove(key, &person, true), Err(Unfinished::Failed));
            person.heard(expected);
        }
        let person = Person::default();
        assert_eq!(remove("one", &person, false), Err(Unfinished::Failed));
        person.heard("Item: one (00000000000a)");
        person.heard("there will be no earlier version after that");
        person.heard("run `sugarplum versions remove one --yes`");
        no_sudo(&sandbox);
        let person = Person::default();
        remove("two", &person, true).unwrap();
        person.did_not_hear("no earlier version");
        person.heard("Title: It is removed");
        assert_eq!(
            sandbox.calls().last().unwrap(),
            "install.sh remove two --progress"
        );
    }
}
