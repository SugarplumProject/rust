//! Running `install.sh`.

use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::thread;

use sugarplum_paths as paths;

use crate::machine::Machine;
use crate::progress::{Code, Event, Outcome, Step};
use crate::service::Log;
use crate::source::Source;

/// No line of another program is longer. The rest counts as another line.
const MAX_LINE: u64 = 64 << 10;

/// Calls `line` for each line, without its end.
pub(crate) fn for_each_line(output: impl Read, mut line: impl FnMut(&str)) -> io::Result<()> {
    let mut output = BufReader::new(output);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if output
            .by_ref()
            .take(MAX_LINE)
            .read_until(b'\n', &mut bytes)?
            == 0
        {
            return Ok(());
        }
        line(String::from_utf8_lossy(&bytes).trim_end_matches('\n'));
    }
}

/// Runs the `install.sh` of `source`, which is not the installed one: that is as old as what it installed.
///
/// `write` gets the steps, and `say` everything else that it prints.
pub(crate) fn run(
    machine: &Machine,
    source: &Source,
    arguments: &[&OsStr],
    write: &(dyn Fn(Event) + Sync),
    say: &(dyn Fn(&str) + Sync),
) -> Result<(), Outcome> {
    let failed = |error: io::Error| {
        Outcome::failure(
            Code::Failed,
            format_args!("could not run install.sh: {error}"),
        )
    };
    let mut child = machine
        .command("bash")
        .arg(machine.at(&paths::install_script(&source.payload())))
        .args(arguments)
        .arg("--progress")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Err(failed(io::ErrorKind::BrokenPipe.into()));
    };
    let mut reason = String::new();
    let read = thread::scope(|scope| {
        let errors = scope.spawn(|| {
            for_each_line(stderr, |line| {
                say(line);
                if !line.trim().is_empty() {
                    line.clone_into(&mut reason);
                }
            })
        });
        let output = for_each_line(stdout, |line| match line.strip_prefix("step ") {
            Some(name) => write(Event::Step {
                step: Step::from_name(name),
            }),
            None => say(line),
        });
        output.and(errors.join().unwrap_or(Ok(())))
    });
    let status = child.wait().map_err(failed)?;
    read.map_err(failed)?;
    if status.success() {
        return Ok(());
    }
    let code = Code::from_exit_code(status.code());
    let reason = reason.strip_prefix("install.sh: ").unwrap_or(&reason);
    Err(if reason.is_empty() {
        Outcome::failure(
            code,
            format_args!("install.sh ended without a reason: {status}"),
        )
    } else {
        Outcome::failure(code, reason)
    })
}

/// Fails if somebody has a session. A Darling is no reason yet: it matters only if the image will be another one, which `install.sh` finds
/// out itself.
pub(crate) fn refuse_session(machine: &Machine, source: &Source) -> Result<(), Outcome> {
    let session = Mutex::new(None);
    let say = |line: &str| {
        // `session PID USER` with tabs between.
        let mut words = line.split('\t');
        if let (Some("session"), Some(pid), Some(user)) = (words.next(), words.next(), words.next())
        {
            *session.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!(
                "{user} has a Sugarplum session (pid {pid}). Nothing was changed"
            ));
        }
    };
    match run(machine, source, &["in-use".as_ref()], &|_| {}, &say) {
        Err(outcome) if outcome.code == Code::Session => {
            let text = session.into_inner().unwrap_or_else(PoisonError::into_inner);
            Err(text.map_or(outcome, |text| Outcome::failure(Code::Session, text)))
        }
        Err(outcome) if outcome.code == Code::Darling => Ok(()),
        result => result,
    }
}

/// Removes what a run of `install.sh` that was cut short has left, so that its space is free.
pub(crate) fn tidy(machine: &Machine, source: &Source) -> Result<(), Outcome> {
    run(machine, source, &["tidy".as_ref()], &|_| {}, &|line| {
        eprintln!("{line}");
    })
}

/// Installs our files from `source`, and Apple's files and the key if there are new ones. With `repair` it also reads the system image in use.
pub(crate) fn install(
    machine: &Machine,
    source: &Source,
    apple: Option<&Path>,
    key: Option<&Path>,
    repair: bool,
    log: &Log,
) -> Result<(), Outcome> {
    let payload = machine.at(&source.payload());
    let mut arguments = vec![
        OsStr::new("install"),
        "--payload".as_ref(),
        payload.as_ref(),
    ];
    if source.is_development() {
        arguments.push("--development".as_ref());
    }
    if let Some(name) = source.name() {
        arguments.extend(["--name".as_ref(), OsStr::new(name.as_ref())]);
    }
    if let Some(apple) = apple {
        arguments.extend(["--apple".as_ref(), apple.as_os_str()]);
    }
    if let Some(key) = key {
        arguments.extend(["--key".as_ref(), key.as_os_str()]);
    }
    if repair {
        arguments.push("--repair".as_ref());
    }
    run(
        machine,
        source,
        &arguments,
        &|event| log.write(event),
        &|line| {
            eprintln!("{line}");
        },
    )
}
