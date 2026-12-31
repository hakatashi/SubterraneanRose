//! Waits for tests, asks the person at the PC about each, runs them and sends the results back. See README.md.

#[cfg(windows)]
mod remote;

#[cfg(not(windows))]
fn main() {
    eprintln!("This program only works on Windows.");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(windows)]
mod app {
    use crate::remote::Remote;
    use serde_json::{Value, json};
    use std::fs;
    use std::io::{Cursor, Write};
    use std::path::Path;
    use std::process::ExitCode;
    use std::thread::sleep;
    use std::time::Duration;
    use subrose_runner::build::{ARTIFACTS, Build};
    use subrose_runner::job::{BUILD, Job, TESTS, find_tests};
    use subrose_runner::session::{self, Outcome, Sources};
    use subrose_runner::windows::{self, StopKey};
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    const POLL: Duration = Duration::from_secs(30);
    const APPROVAL_LIMIT: Duration = Duration::from_secs(30 * 60);
    const SEND_TRIES: u32 = 10;

    pub fn main() -> ExitCode {
        match start() {
            Ok(never) => never,
            Err(e) => {
                eprintln!("{e}\n\nPress Enter to close.");
                let _ = std::io::stdin().read_line(&mut String::new());
                ExitCode::FAILURE
            }
        }
    }

    fn start() -> Result<ExitCode, String> {
        if windows::is_elevated() {
            return Err("Do not run this as an administrator.".to_owned());
        }
        if !windows::is_only_instance() {
            return Err("The runner is running already.".to_owned());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let folder = exe.parent().ok_or("no folder")?;
        let config = fs::read_to_string(folder.join("runner.json"))
            .map_err(|e| format!("runner.json: {e}"))?;
        let config: Value =
            serde_json::from_str(&config).map_err(|e| format!("runner.json: {e}"))?;
        let sources = Sources::read(&config)?;
        let remote = Remote::new(config["host"].as_str().ok_or("runner.json: no host")?)?;
        let work = folder.join("work");
        // Left by a runner that was closed during a test.
        clean(&work);

        println!("subrose-runner {}", env!("CARGO_PKG_VERSION"));
        println!("Waiting for tests. Close this window to stop. Ctrl+Alt+End stops running tests.");
        let mut last_error = String::new();
        loop {
            match remote.next() {
                Ok(None) => last_error.clear(),
                Ok(Some(text)) => {
                    last_error.clear();
                    match Job::parse(&text) {
                        Ok(job) => handle(&job, &remote, &sources, &work),
                        // There is no ID to answer to.
                        Err(e) => println!("Ignored a request that is not valid: {e}"),
                    }
                }
                // The other machine may be off for days.
                Err(e) if e != last_error => {
                    println!("Cannot ask for tests: {e}");
                    last_error = e;
                }
                Err(_) => {}
            }
            sleep(POLL);
        }
    }

    fn clean(work: &Path) {
        // Windows may need a moment to close the files of a process that was stopped.
        for _ in 0..20 {
            if !work.exists() || fs::remove_dir_all(work).is_ok() {
                return;
            }
            sleep(Duration::from_millis(500));
        }
        println!("Cannot delete {}", work.display());
    }

    fn handle(job: &Job, remote: &Remote, sources: &Sources, work: &Path) {
        println!("Job {}", job.id);
        let result = run(job, remote, sources, work).unwrap_or_else(|reason| {
            println!("  not run: {reason}");
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            finish(&mut zip, &json!({ "refused": reason }))
                .and_then(|()| zip.finish().map_err(|e| e.to_string()))
                .map(Cursor::into_inner)
                .unwrap_or_default()
        });
        clean(work);
        // They exist only here, and without them the person would be asked again.
        for _ in 0..SEND_TRIES {
            match remote.send(&job.id, &result) {
                Ok(()) => {
                    println!("  sent the results");
                    return;
                }
                Err(e) => println!("  cannot send the results: {e}"),
            }
            if !is_waiting(job, remote) {
                println!("  the request was taken back");
                return;
            }
            sleep(POLL);
        }
    }

    /// Whether the other machine still wants the results. If it cannot be asked, it may.
    fn is_waiting(job: &Job, remote: &Remote) -> bool {
        match remote.next() {
            Ok(Some(text)) => Job::parse(&text).is_ok_and(|next| next.id == job.id),
            Ok(None) => false,
            Err(_) => true,
        }
    }

    fn finish(zip: &mut ZipWriter<Cursor<Vec<u8>>>, summary: &Value) -> Result<(), String> {
        zip.start_file("result.json", SimpleFileOptions::default())
            .map_err(|e| e.to_string())?;
        zip.write_all(summary.to_string().as_bytes())
            .map_err(|e| e.to_string())
    }

    /// An error means that nothing was run.
    fn run(job: &Job, remote: &Remote, sources: &Sources, work: &Path) -> Result<Vec<u8>, String> {
        let build = Build::look_up(job.run).map_err(|e| format!("GitHub: {e}"))?;
        while windows::game_is_running() {
            sleep(Duration::from_secs(5));
        }
        // The game may have run for hours.
        if !is_waiting(job, remote) {
            return Err("the request was taken back".to_owned());
        }
        println!("  commit {}, tests: {}", build.commit, job.tests.join(", "));
        let question = format!(
            "このコミットの MOD を、この PC で動かしますか?\n\n\
             コミット: {}\n件名: {}\nブランチ: {}\nテスト: {}\n\n\
             「OK」を押すと、ゲームが自動で動きます。途中で止めるには Ctrl+Alt+End を押します。",
            build.commit,
            build.title,
            build.branch,
            job.tests.join("、"),
        );
        if !windows::approve("SubterraneanRose のテスト", &question, APPROVAL_LIMIT) {
            return Err("not approved".to_owned());
        }
        // The game does not start twice, so a test would only fail.
        if windows::game_is_running() {
            return Err("a game was running".to_owned());
        }
        let stop = StopKey::new()?;

        let files = work.join(BUILD);
        fs::create_dir_all(&files).map_err(|e| e.to_string())?;
        for (name, _) in ARTIFACTS {
            build.unpack(name, &remote.artifact(&job.id, name)?, &files)?;
        }
        let tests = fs::read_to_string(files.join(TESTS)).map_err(|e| e.to_string())?;
        let tests = find_tests(&tests, &job.tests)?;

        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut done = Vec::new();
        for test in &tests {
            println!("  {} ...", test.name);
            let folder = work.join(&test.name);
            let (outcome, left) =
                session::run(&folder, test, &files, sources, &|| stop.is_pressed());
            println!("  {}: {}", test.name, outcome.text());
            session::collect(&mut zip, &folder, &test.name)?;
            let stopped = outcome == Outcome::Stopped;
            done.push((test.name.clone(), outcome, left));
            clean(&folder);
            if stopped {
                break;
            }
        }
        finish(&mut zip, &session::summary(&build.commit, &done))?;
        zip.finish()
            .map(Cursor::into_inner)
            .map_err(|e| e.to_string())
    }
}
