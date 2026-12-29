use std::{env, process::Command};

const CHILD_OK: &str = "otel-logger-child-ok";

/// Run one test in a clean environment, including under ordinary cargo test.
pub fn run_child(test: &str, configure: impl FnOnce(&mut Command)) -> String {
    let mut command = Command::new(env::current_exe().unwrap());
    command.args(["--exact", test, "--nocapture"]).env_clear();
    configure(&mut command);
    let output = command.output().unwrap();
    // A stale --exact filter also exits successfully, even if no test ran.
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stderr)
                .lines()
                .any(|line| line == CHILD_OK),
        "{test}: {output:?}"
    );
    String::from_utf8(output.stdout).unwrap()
}

pub fn child_done() {
    // Keep the marker out of the console log assertions.
    eprintln!("{CHILD_OK}");
}
