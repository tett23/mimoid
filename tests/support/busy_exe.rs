//! Runs executables that the test process has just written.
//!
//! Linux refuses to run a file while any process holds a write descriptor for it (`ETXTBSY`,
//! "Text file busy"). Tests run on several threads. When one thread starts a child while another
//! thread is still writing an executable, the child inherits a copy of the write descriptor and
//! keeps it until its own `exec` closes it. The writer has closed its descriptor by then, so
//! neither `drop` nor `sync_all` prevents the error.
//!
//! Files that a child process writes (`cc`, `mimoid -o`) do not have this problem, because the
//! write descriptor is never open in the test process.
#![allow(dead_code)]

use std::io;
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};

const BUSY_LIMIT: Duration = Duration::from_secs(10);

/// Calls `run` until it stops failing with `ExecutableFileBusy`, for at most ten seconds.
pub fn retry_while_busy<T>(mut run: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match run() {
            Err(err)
                if err.kind() == io::ErrorKind::ExecutableFileBusy
                    && start.elapsed() < BUSY_LIMIT =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            result => return result,
        }
    }
}

/// `cmd.output()`, waiting while the executable is busy.
pub fn output(cmd: &mut Command) -> Output {
    retry_while_busy(|| cmd.output()).unwrap_or_else(|err| panic!("run {cmd:?}: {err:?}"))
}

/// `cmd.spawn()`, waiting while the executable is busy.
pub fn spawn(cmd: &mut Command) -> Child {
    retry_while_busy(|| cmd.spawn()).unwrap_or_else(|err| panic!("spawn {cmd:?}: {err:?}"))
}

/// Writes an executable script that a program under test runs.
///
/// The test cannot retry in that case, so a child process (`cp`) writes the final file.
pub fn write_script(path: &std::path::Path, body: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let source = path.with_extension("source");
        std::fs::write(&source, body).expect("write script source");
        let copied = Command::new("cp")
            .arg(&source)
            .arg(path)
            .status()
            .expect("run cp");
        assert!(copied.success(), "cp to {} failed", path.display());
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod script");
        std::fs::remove_file(&source).expect("remove script source");
    }
    #[cfg(not(unix))]
    std::fs::write(path, body).expect("write script");
}
