//! Which process is at the other end of a client's socket.
//!
//! The kernel notes the process when it connects, so another one that is given the socket doesn't count, and neither does what
//! the client says. This keeps ordinary apps from taking the place of the Mach relay or the render server. It is no protection from a
//! program that is out to do that: all of a session run as one user, who may change their own processes (`ptrace`) or start one that
//! looks like it.

use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

// A pid as this process sees it. [`Pid`] is the one that a process has for itself.
use rustix::process::Pid as HostPid;
use sugarplum_models::Pid;
use sugarplum_windowserver_base::Peer;

/// The programs that a session trusts, each as the kernel names it in `/proc/<pid>/maps`. One that is not given is never found.
#[derive(Debug, Default)]
pub struct Trusted {
    /// Its Mach relay.
    pub mach_relay: Option<PathBuf>,
    /// Its render server.
    pub render_server: Option<PathBuf>,
}

/// The process that opened the socket, by the pid that it has for itself. For a process in Darling that is its Darwin pid:
/// Darling runs it in a pid namespace of its own. It is the relay or the render server if it runs that program and Darling's
/// launchd started it.
///
/// [`Peer::Unknown`], with a line in the log, if the process is gone or can't be looked up.
pub fn identify(stream: &UnixStream, trusted: &Trusted) -> Peer {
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
    peer_of(pid, host, &status, trusted, read)
}

/// What the process `host` is, whose `/proc/<pid>/status` is `status` and which has the pid `pid` for itself: one of the programs
/// that are trusted if it runs that as a job of Darling's launchd. `read` reads a file of a process in `/proc`. A process that is
/// gone is none of them.
///
/// `/proc/<pid>/exe` can't tell, because it is Darling's loader for every process in there, and the command line is what the
/// process says.
fn peer_of(
    pid: Pid,
    host: HostPid,
    status: &str,
    trusted: &Trusted,
    read: impl Fn(HostPid, &str) -> io::Result<Vec<u8>>,
) -> Peer {
    let launchd_started_it = || {
        field(status, "PPid:")
            .and_then(|parent| HostPid::from_raw(parent.trim().parse().ok()?))
            .and_then(|parent| read(parent, "status").ok())
            .is_some_and(|status| is_init_of_a_namespace(&String::from_utf8_lossy(&status)))
    };
    let Trusted {
        mach_relay,
        render_server,
    } = trusted;
    // In this order, because the parent is cheap to look up and a process of Darling has thousands of mappings.
    if (mach_relay.is_none() && render_server.is_none()) || !launchd_started_it() {
        return Peer::Process(pid);
    }
    let maps = read(host, "maps").unwrap_or_default();
    let runs = |program: Option<&Path>| program.is_some_and(|program| maps_program(&maps, program));
    if runs(mach_relay.as_deref()) {
        Peer::Relay(pid)
    } else if runs(render_server.as_deref()) {
        Peer::RenderServer(pid)
    } else {
        Peer::Process(pid)
    }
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
    use std::cell::Cell;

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

    /// The names of the two programs in this prefix.
    fn trusted(prefix: &str) -> Trusted {
        let program = |name| Some(PathBuf::from(format!("{prefix}/usr/local/libexec/{name}")));
        Trusted {
            mach_relay: program("sugarplum-mach-relay"),
            render_server: program("sugarplum-render-server"),
        }
    }

    #[test]
    fn the_relay_and_the_render_server_are_the_programs_that_darlings_launchd_started() {
        let prefix = "/home/user/prefix";
        let status = |parent: i32, pids: &str| format!("PPid:\t{parent}\nNSpid:\t{pids}\n");
        let code = |file: &str| mapping("r-xp", "00000000", file);
        let relay = PROGRAM.replace("render-server", "mach-relay");
        // launchd is 10, and 20 is an app that it started.
        let files = [
            ((10, "status"), status(9, "10\t1")),
            ((20, "status"), status(10, "20\t7")),
            ((21, "maps"), code(PROGRAM)),
            ((22, "maps"), code("/home/user/prefix/bin/bash")),
            ((24, "maps"), code(&relay)),
        ];
        // How often a process's mappings were read.
        let maps_read = Cell::new(0);
        let read = |pid: HostPid, file: &str| {
            maps_read.set(maps_read.get() + u32::from(file == "maps"));
            let found = files
                .iter()
                .find(|(name, _)| *name == (pid.as_raw_pid(), file));
            let (_, text) = found.ok_or(io::ErrorKind::NotFound)?;
            Ok(text.clone().into_bytes())
        };
        let host = |pid| HostPid::from_raw(pid).unwrap();
        let is = |pid, parent, trusted: &Trusted| {
            maps_read.set(0);
            let status = status(parent, "21\t8");
            let peer = peer_of(Pid(8), host(pid), &status, trusted, read);
            (peer, maps_read.get())
        };
        let both = trusted(prefix);
        for (pid, what) in [(21, Peer::RenderServer(Pid(8))), (24, Peer::Relay(Pid(8)))] {
            assert_eq!(is(pid, 10, &both), (what, 1));
            // An app started it, or something outside of Darling, or its parent is gone.
            for parent in [20, 1, 99] {
                assert_eq!(is(pid, parent, &both), (Peer::Process(Pid(8)), 0));
            }
            let lost = peer_of(Pid(8), host(pid), "", &both, read);
            assert_eq!(lost, Peer::Process(Pid(8)));
            // The one of another prefix.
            let other = trusted("/home/user/prefix-2");
            assert_eq!(is(pid, 10, &other), (Peer::Process(Pid(8)), 1));
            // If none is trusted there is nothing to look for.
            let none = Trusted::default();
            assert_eq!(is(pid, 10, &none), (Peer::Process(Pid(8)), 0));
        }
        // Another program, and a process that is gone.
        for pid in [22, 23] {
            assert_eq!(is(pid, 10, &both), (Peer::Process(Pid(8)), 1));
        }
        // One of them is not taken for the other.
        let Trusted {
            mach_relay,
            render_server,
        } = both;
        let only_relay = Trusted {
            mach_relay,
            render_server: None,
        };
        let only_render_server = Trusted {
            mach_relay: None,
            render_server,
        };
        assert_eq!(is(24, 10, &only_relay).0, Peer::Relay(Pid(8)));
        assert_eq!(is(21, 10, &only_relay).0, Peer::Process(Pid(8)));
        assert_eq!(is(24, 10, &only_render_server).0, Peer::Process(Pid(8)));
        assert_eq!(
            is(21, 10, &only_render_server).0,
            Peer::RenderServer(Pid(8))
        );
    }

    #[test]
    fn the_process_that_opened_a_socket_is_found_with_its_own_pid() {
        let (stream, _other) = UnixStream::pair().unwrap();
        let own = Peer::Process(Pid(std::process::id()));
        assert_eq!(identify(&stream, &Trusted::default()), own);
        // The right program is not enough.
        let program = std::env::current_exe().ok();
        let trusted = Trusted {
            mach_relay: program.clone(),
            render_server: program,
        };
        assert_eq!(identify(&stream, &trusted), own);
    }
}
