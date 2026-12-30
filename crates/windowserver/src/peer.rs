//! Which process is at the other end of a client's socket.
//!
//! The kernel notes the process when it connects, so another one that is given the socket doesn't count, and neither does what
//! the client says. This keeps ordinary apps from taking the place of the render server. It is no protection from a program that
//! is out to do that: all of a session run as one user, who may change their own processes (`ptrace`) or start one that looks
//! like it.

use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

// A pid as this process sees it. [`Pid`] is the one that a process has for itself.
use rustix::process::Pid as HostPid;
use sugarplum_models::Pid;
use sugarplum_windowserver_base::Peer;

/// The process that opened the socket, by the pid that it has for itself. For a process in Darling that is its Darwin pid:
/// Darling runs it in a pid namespace of its own. It is the render server if it runs the program `render_server`, a path as the
/// kernel names it in `/proc/<pid>/maps`, and Darling's launchd started it.
///
/// [`Peer::Unknown`], with a line in the log, if the process is gone or can't be looked up.
pub fn identify(stream: &UnixStream, render_server: Option<&Path>) -> Peer {
    let host = match rustix::net::sockopt::socket_peercred(stream) {
        Ok(credentials) => credentials.pid,
        Err(error) => {
            tracing::warn!(%error, "a client's process is unknown");
            return Peer::Unknown;
        }
    };
    let read = |pid: HostPid, file: &str| std::fs::read(format!("/proc/{pid}/{file}"));
    let status = match read(host, "status") {
        Ok(status) => status,
        Err(error) => {
            tracing::warn!(%host, %error, "a client's process is unknown");
            return Peer::Unknown;
        }
    };
    let status = String::from_utf8_lossy(&status);
    let Some(pid) = innermost_pid(&status) else {
        tracing::warn!(%host, "a client's process has no pid in its status");
        return Peer::Unknown;
    };
    if render_server.is_some_and(|program| is_render_server(host, &status, program, read)) {
        Peer::RenderServer(pid)
    } else {
        Peer::Process(pid)
    }
}

/// Whether the process `host`, whose `/proc/<pid>/status` is `status`, runs `program` as a job of Darling's launchd. `read` reads
/// a file of a process in `/proc`. A process that is gone is not it.
///
/// `/proc/<pid>/exe` can't tell, because it is Darling's loader for every process in there, and the command line is what the
/// process says.
fn is_render_server(
    host: HostPid,
    status: &str,
    program: &Path,
    read: impl Fn(HostPid, &str) -> io::Result<Vec<u8>>,
) -> bool {
    // First, because it is cheap: a process of Darling has thousands of mappings.
    let launchd_started_it = field(status, "PPid:")
        .and_then(|parent| HostPid::from_raw(parent.trim().parse().ok()?))
        .and_then(|parent| read(parent, "status").ok())
        .is_some_and(|status| is_init_of_a_namespace(&String::from_utf8_lossy(&status)));
    launchd_started_it && read(host, "maps").is_ok_and(|maps| maps_program(&maps, program))
}

/// What a line of a `/proc/<pid>/status` says.
fn field<'a>(status: &'a str, name: &str) -> Option<&'a str> {
    status.lines().find_map(|line| line.strip_prefix(name))
}

/// The pid of a process in the innermost pid namespace that it is in: the last number of `NSpid:` in its
/// `/proc/<pid>/status`, which lists its pids from the reader's namespace inwards.
fn innermost_pid(status: &str) -> Option<Pid> {
    let pids = field(status, "NSpid:")?;
    pids.split_whitespace().last()?.parse().ok().map(Pid)
}

/// Whether a process is the first one of a pid namespace inside the reader's. In Darling's that is launchd.
fn is_init_of_a_namespace(status: &str) -> bool {
    let pids = field(status, "NSpid:").unwrap_or_default();
    pids.split_whitespace().count() > 1 && innermost_pid(status) == Some(Pid(1))
}

/// Whether `maps`, a `/proc/<pid>/maps`, has the start of the file `program` mapped to be run. The names are compared as text:
/// the file is in an overlay that is mounted only for Darling, so this process has no such file.
fn maps_program(maps: &[u8], program: &Path) -> bool {
    // The one character that the kernel escapes there. A file that was removed has ` (deleted)` after its name.
    let mut name = Vec::new();
    for &byte in program.as_os_str().as_bytes() {
        match byte {
            b'\n' => name.extend_from_slice(b"\\012"),
            _ => name.push(byte),
        }
    }
    maps.split(|&byte| byte == b'\n').any(|line| {
        // Addresses, permissions, offset, device, inode and, after some spaces, the file's name, which may have more of them.
        let mut fields = line.splitn(6, |&byte| byte == b' ').skip(1);
        let (Some([_, _, b'x', _]), Some(offset), Some(file)) =
            (fields.next(), fields.next(), fields.nth(2))
        else {
            return false;
        };
        offset.iter().all(|&digit| digit == b'0') && file.trim_ascii_start() == name
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_innermost_pid_is_the_last_of_the_line() {
        let status = |line| format!("Name:\tmldr\nPid:\t4211\n{line}NStgid:\t4211\t57\t9\n");
        let pid = |line| innermost_pid(&status(line));
        assert_eq!(pid("NSpid:\t4211\n"), Some(Pid(4211)));
        assert_eq!(pid("NSpid:\t4211\t57\n"), Some(Pid(57)));
        assert_eq!(pid("NSpid:\t4211\t57\t8\n"), Some(Pid(8)));
        for unknown in ["", "NSpid:\n", "NSpid:\t4211\tx\n", "NSpid:\t4211\t-1\n"] {
            assert_eq!(pid(unknown), None, "{unknown:?}");
        }
        assert_eq!(innermost_pid(""), None);
    }

    #[test]
    fn only_the_first_process_of_an_inner_namespace_is_its_init() {
        for (pids, init) in [
            ("27306\t1", true),
            ("27306\t40\t1", true),
            ("27323\t6", false),
            ("27306\t11", false),
            // The host's own.
            ("1", false),
            ("", false),
        ] {
            let status = format!("Name:\tmldr\nPPid:\t1\nNSpid:\t{pids}\n");
            assert_eq!(is_init_of_a_namespace(&status), init, "{pids:?}");
        }
        assert!(!is_init_of_a_namespace(""));
    }

    const PROGRAM: &str = "/home/user/prefix/usr/local/libexec/sugarplum-render-server";

    /// A line as the kernel writes it, with the name in a column of its own.
    fn mapping(permissions: &str, offset: &str, file: &str) -> String {
        let start = format!("100000000-100128000 {permissions} {offset} 00:39 2666344");
        format!("{start:<73}{file}\n")
    }

    #[test]
    fn a_program_is_the_file_whose_start_is_mapped_to_be_run() {
        let runs = |maps: &str, program: &str| maps_program(maps.as_bytes(), Path::new(program));
        let code = mapping("r-xp", "00000000", PROGRAM);
        let others = concat!(
            "7f0000000000-7f0000001000 rw-p 00000000 00:00 0 \n",
            "7f0000002000-7f0000003000 r-xp 00000000 00:00 0                          [vdso]\n",
        );
        assert!(runs(&code, PROGRAM));
        assert!(runs(&format!("{others}{code}{others}"), PROGRAM));
        for (what, maps) in [
            ("nothing", String::new()),
            ("no such file", others.into()),
            ("data", mapping("r--p", "00000000", PROGRAM)),
            ("another part", mapping("r-xp", "00001000", PROGRAM)),
            (
                "a file that was removed",
                mapping("r-xp", "00000000", &format!("{PROGRAM} (deleted)")),
            ),
            (
                "a longer name",
                mapping("r-xp", "00000000", &format!("{PROGRAM}-2")),
            ),
            (
                "another prefix",
                mapping("r-xp", "00000000", &PROGRAM.replace("prefix", "prefix-2")),
            ),
            (
                "a place in front",
                mapping("r-xp", "00000000", &format!("/x {PROGRAM}")),
            ),
            ("half a line", "100000000-100128000 r-xp".into()),
        ] {
            assert!(!runs(&maps, PROGRAM), "{what}: {maps}");
        }
        // Spaces and backslashes are as they are, and only a line's end is not.
        let odd = mapping("r-xp", "00000000", r"/home/a  b\c/new\012line");
        assert!(runs(&odd, "/home/a  b\\c/new\nline"));
        assert!(!runs(&odd, "/home/a b\\c/new\nline"));
    }

    #[test]
    fn the_render_server_is_the_program_that_darlings_launchd_started() {
        let status = |parent: i32, pids: &str| format!("PPid:\t{parent}\nNSpid:\t{pids}\n");
        let code = |file: &str| mapping("r-xp", "00000000", file);
        // launchd is 10, and 20 is an app that it started.
        let files = [
            ((10, "status"), status(9, "10\t1")),
            ((20, "status"), status(10, "20\t7")),
            ((21, "maps"), code(PROGRAM)),
            ((22, "maps"), code("/home/user/prefix/bin/bash")),
        ];
        let read = |pid: HostPid, file: &str| {
            let found = files
                .iter()
                .find(|(name, _)| *name == (pid.as_raw_pid(), file));
            let (_, text) = found.ok_or(io::ErrorKind::NotFound)?;
            Ok(text.clone().into_bytes())
        };
        let host = |pid| HostPid::from_raw(pid).unwrap();
        let is = |pid, parent, program: &str| {
            is_render_server(
                host(pid),
                &status(parent, "21\t8"),
                Path::new(program),
                read,
            )
        };
        assert!(is(21, 10, PROGRAM));
        // An app started it, or something outside of Darling, or its parent is gone.
        assert!(!is(21, 20, PROGRAM));
        assert!(!is(21, 1, PROGRAM));
        assert!(!is(21, 99, PROGRAM));
        assert!(!is_render_server(host(21), "", Path::new(PROGRAM), read));
        // Another program, the one of another prefix, and a process that is gone.
        assert!(!is(22, 10, PROGRAM));
        assert!(!is(21, 10, &PROGRAM.replace("prefix", "prefix-2")));
        assert!(!is(23, 10, PROGRAM));
    }

    #[test]
    fn the_process_that_opened_a_socket_is_found_with_its_own_pid() {
        let (stream, _other) = UnixStream::pair().unwrap();
        let own = Peer::Process(Pid(std::process::id()));
        assert_eq!(identify(&stream, None), own);
        // The right program is not enough.
        let program = std::env::current_exe().unwrap();
        assert_eq!(identify(&stream, Some(&program)), own);
    }
}
