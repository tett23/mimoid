//! Runs a program and stops it when it takes too much memory (root ADR 0228).

use std::process::{Command, Output, Stdio};
use std::time::Duration;

/// Runs `cmd` and returns its output and its largest resident memory in MiB. Panics when the
/// memory goes above `cap_mib`. The memory reads as 0 where there is no `ps`. The program must
/// print less than a pipe holds.
pub fn output_below(cmd: &mut Command, cap_mib: u64) -> (Output, u64) {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the program");
    let pid = child.id().to_string();
    let mut peak = 0;
    while child.try_wait().expect("poll the program").is_none() {
        let rss = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()
            .and_then(|out| {
                String::from_utf8(out.stdout)
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            });
        peak = peak.max(rss.unwrap_or(0) >> 10);
        if peak > cap_mib {
            let _ = child.kill();
            let _ = child.wait();
            panic!("stopped {cmd:?} at {peak} MiB, above {cap_mib} MiB");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    (child.wait_with_output().expect("collect output"), peak)
}
