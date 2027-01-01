//! One test: a fresh copy of the game, played by the automatic play, and the files that are sent back.

use crate::job::Test;
use crate::windows::{Job, has_window, is_hung};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Until the window of the game appears. thcrap has to load first.
const START_LIMIT: Duration = Duration::from_secs(90);
/// From the window to the title. A person would not add thprac while the game is still loading either.
const SETTLE: Duration = Duration::from_secs(10);
const THPRAC_LIMIT: Duration = Duration::from_secs(30);
/// From the injection of the driver to its first step, which normally takes one frame.
const FREEZE_LIMIT: Duration = Duration::from_secs(30);
/// How many times a test is started again after such a freeze.
const RETRIES: u32 = 2;
/// For what the game has started, above all the sender.
const END_LIMIT: Duration = Duration::from_secs(20);
const STEP: Duration = Duration::from_millis(100);

/// All that is taken from the folder of the game, so not the scores and replays, and no other tools.
const GAME_FILES: [&str; 4] = ["th11.exe", "th11.dat", "thbgm.dat", "th11.cfg"];
/// What programs need to run at all. The rest may tell something about the PC or its user.
const ENVIRONMENT: [&str; 11] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATH",
    "PATHEXT",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramData",
];
/// Nothing listens there. There is no token either, so this is only a second lock.
const NO_SERVER: &str = "http://127.0.0.1:9";

/// The folders on this PC, from runner.json.
#[derive(Debug, Clone)]
pub struct Sources {
    pub game: PathBuf,
    pub thcrap: PathBuf,
    /// The name of a run configuration in the folder "config" of thcrap.
    pub thcrap_config: String,
    pub thprac: PathBuf,
}

impl Sources {
    pub fn read(config: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            config[key]
                .as_str()
                .map(str::to_owned)
                .ok_or(format!("runner.json: no {key}"))
        };
        let sources = Self {
            game: text("game")?.into(),
            thcrap: text("thcrap")?.into(),
            thcrap_config: text("thcrap_config")?,
            thprac: text("thprac")?.into(),
        };
        let config = sources.thcrap.join("config").join(&sources.thcrap_config);
        // It becomes a part of a command line.
        if sources.thcrap_config.contains(['"', ' ', '/', '\\']) {
            return Err("runner.json: thcrap_config must be a file name without spaces".to_owned());
        }
        for path in [&sources.game.join("th11.exe"), &config, &sources.thprac] {
            if !path.is_file() {
                return Err(format!("{} not found", path.display()));
            }
        }
        Ok(sources)
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// The game has ended. Whether the test is good is decided from the files.
    Ended,
    TimedOut,
    Stopped,
    /// The game stopped answering before the automatic play began. This happens without any MOD too: see
    /// docs/procedures/windows-runner.md.
    Froze,
    Failed(String),
}

impl Outcome {
    pub fn text(&self) -> String {
        match self {
            Self::Ended => "ended".to_owned(),
            Self::TimedOut => "timeout".to_owned(),
            Self::Stopped => "stopped".to_owned(),
            Self::Froze => "froze while loading".to_owned(),
            Self::Failed(why) => format!("failed: {why}"),
        }
    }
}

struct Session<'a> {
    folder: &'a Path,
    test: &'a Test,
    build: &'a Path,
    sources: &'a Sources,
    stop: &'a dyn Fn() -> bool,
}

pub struct Done {
    pub name: String,
    pub outcome: Outcome,
    /// The programs that did not end by themselves.
    pub left: Vec<String>,
    /// How many times the game froze while loading. Only the last start counts for the rest.
    pub froze: u32,
}

/// Runs a test in `folder`, which must not exist. When this returns, nothing of the test is running.
pub fn run(
    folder: &Path,
    test: &Test,
    build: &Path,
    sources: &Sources,
    stop: &dyn Fn() -> bool,
) -> Done {
    let ((outcome, left), froze) = retry(|froze| {
        if froze > 0 {
            println!("  {}: froze while loading, starting again", test.name);
            clean(folder);
        }
        run_once(folder, test, build, sources, stop)
    });
    Done {
        name: test.name.clone(),
        outcome,
        left,
        froze,
    }
}

/// Calls `once` with the number of freezes so far, until the game does not freeze or there were too many. Returns the
/// last result and the number of freezes.
fn retry<T>(mut once: impl FnMut(u32) -> (Outcome, T)) -> ((Outcome, T), u32) {
    let mut froze = 0;
    loop {
        let result = once(froze);
        if result.0 != Outcome::Froze {
            return (result, froze);
        }
        froze += 1;
        if froze > RETRIES {
            return (result, froze);
        }
    }
}

/// The driver writes to its log as soon as the game reads the keyboard. After that, a freeze is a failure of the test.
fn has_begun(driver_log: &Path) -> bool {
    fs::read(driver_log).is_ok_and(|log| !log.is_empty())
}

pub fn clean(folder: &Path) {
    // Windows may need a moment to close the files of a process that was stopped.
    for _ in 0..20 {
        if !folder.exists() || fs::remove_dir_all(folder).is_ok() {
            return;
        }
        sleep(Duration::from_millis(500));
    }
    println!("Cannot delete {}", folder.display());
}

fn run_once(
    folder: &Path,
    test: &Test,
    build: &Path,
    sources: &Sources,
    stop: &dyn Fn() -> bool,
) -> (Outcome, Vec<String>) {
    let session = Session {
        folder,
        test,
        build,
        sources,
        stop,
    };
    let job = match session.prepare().and_then(|()| Job::new()) {
        Ok(job) => job,
        Err(e) => return (Outcome::Failed(e), Vec::new()),
    };
    let outcome = session.play(&job).unwrap_or_else(|o| o);
    let since = Instant::now();
    while outcome == Outcome::Ended
        && !job.processes().is_empty()
        && since.elapsed() < END_LIMIT
        && !stop()
    {
        sleep(STEP);
    }
    let left = job.processes().into_iter().map(|(_, name)| name).collect();
    job.stop();
    while !job.processes().is_empty() && since.elapsed() < END_LIMIT * 2 {
        sleep(STEP);
    }
    (outcome, left)
}

fn copy_all(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if skip(&name.to_string_lossy().to_lowercase()) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy_all(&entry.path(), &to.join(name), skip)?;
        } else {
            fs::copy(entry.path(), to.join(name))?;
        }
    }
    Ok(())
}

impl Session<'_> {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn prepare(&self) -> Result<(), String> {
        self.copy().map_err(|e| format!("preparing: {e}"))
    }

    fn copy(&self) -> io::Result<()> {
        // Fails if it exists. The records of an earlier test must not get into the results of this one.
        fs::create_dir(self.folder)?;
        for name in ["game/replay", "roaming", "local", "temp", "home", "out"] {
            fs::create_dir_all(self.path(name))?;
        }
        for name in GAME_FILES {
            fs::copy(self.sources.game.join(name), self.path("game").join(name))?;
        }
        let loader = if self.test.thcrap {
            // Without this DLL, thcrap does not look for updates of itself and its patches before every start.
            copy_all(&self.sources.thcrap, &self.path("thcrap"), &|name| {
                name == "logs"
                    || name.starts_with("throse")
                    || (name.starts_with("thcrap_update") && name.ends_with(".dll"))
            })?;
            fs::create_dir_all(self.path("thcrap/logs"))?;
            fs::write(
                self.path("thcrap/config/games.js"),
                r#"{"th11": "../game/th11.exe"}"#,
            )?;
            fs::copy(
                self.build.join("throse_thcrap.dll"),
                self.path("thcrap/bin/throse_thcrap.dll"),
            )?;
            self.path("thcrap/bin")
        } else {
            fs::copy(
                self.build.join("dinput8.dll"),
                self.path("game/dinput8.dll"),
            )?;
            self.path("game")
        };
        // As in the files that are distributed, the recorder is next to the loader.
        fs::create_dir_all(loader.join("throse"))?;
        for name in ["throse.dll", "throse-sender.exe"] {
            fs::copy(self.build.join(name), loader.join("throse").join(name))?;
        }
        if self.test.broken {
            fs::write(loader.join("throse/throse.dll"), "not a DLL")?;
        }
        if self.test.thprac {
            // The name is what the driver looks for.
            fs::copy(&self.sources.thprac, self.path("thprac.exe"))?;
        }
        Ok(())
    }

    fn environment(&self) -> Vec<(OsString, OsString)> {
        let mut all: Vec<(OsString, OsString)> = ENVIRONMENT
            .iter()
            .filter_map(|name| Some((name.into(), std::env::var_os(name)?)))
            .collect();
        for (name, folder) in [
            ("APPDATA", "roaming"),
            ("LOCALAPPDATA", "local"),
            ("TEMP", "temp"),
            ("TMP", "temp"),
            ("USERPROFILE", "home"),
            ("THROSE_SCENARIO_OUT", "out"),
        ] {
            all.push((name.into(), self.path(folder).into()));
        }
        for (name, value) in [
            ("THROSE_SERVER", NO_SERVER),
            ("THROSE_SCENARIO", &self.test.steps),
            ("THROSE_SCENARIO_SPEED", "1"),
            ("THROSE_SCENARIO_DRAW", "1"),
        ] {
            all.push((name.into(), value.into()));
        }
        // Windows wants them in this order.
        all.sort_by_key(|(name, _)| name.to_ascii_uppercase());
        all
    }

    /// Waits until `done` returns something.
    fn wait<T>(&self, limit: Duration, mut done: impl FnMut() -> Option<T>) -> Result<T, Outcome> {
        let since = Instant::now();
        loop {
            if let Some(value) = done() {
                return Ok(value);
            }
            if (self.stop)() {
                return Err(Outcome::Stopped);
            }
            if since.elapsed() > limit {
                return Err(Outcome::TimedOut);
            }
            sleep(STEP);
        }
    }

    fn play(&self, job: &Job) -> Result<Outcome, Outcome> {
        let environment = self.environment();
        let start = |exe: &Path, arguments: &str, folder: &Path, output: Option<&File>| {
            job.start(exe, arguments, folder, &environment, output)
                .map_err(Outcome::Failed)
        };
        let (game, thcrap) = (self.path("game"), self.path("thcrap"));
        if self.test.thcrap {
            let arguments = format!("{} th11", self.sources.thcrap_config);
            start(&thcrap.join("thcrap_loader.exe"), &arguments, &thcrap, None)?;
        } else {
            start(&game.join("th11.exe"), "", &game, None)?;
        }
        let id = self
            .wait(START_LIMIT, || {
                let found = job.processes().into_iter().find(|(_, n)| n == "th11.exe");
                found.map(|(id, _)| id).filter(|id| has_window(*id))
            })
            .map_err(|o| match o {
                Outcome::TimedOut => Outcome::Failed("the game did not show a window".to_owned()),
                other => other,
            })?;
        let since = Instant::now();
        self.wait(SETTLE * 2, || (since.elapsed() > SETTLE).then_some(()))?;

        if self.test.thprac {
            let exe = self.path("thprac.exe");
            let thprac = start(&exe, &format!("--attach {id}"), self.folder, None)?;
            // If it fails, it does not end, but opens a window.
            self.wait(THPRAC_LIMIT, || thprac.ended(Duration::ZERO))
                .map_err(|o| match o {
                    Outcome::TimedOut => Outcome::Failed("thprac was not applied".to_owned()),
                    other => other,
                })?;
        }

        let io = |e: io::Error| Outcome::Failed(e.to_string());
        let log = File::create(self.path("out/run.log")).map_err(io)?;
        let driver = self.build.join("scenario_driver.dll");
        let launcher = start(
            &self.build.join("scenario_launch.exe"),
            &format!("--attach {id} \"{}\"", driver.display()),
            self.folder,
            Some(&log),
        )?;
        let since = Instant::now();
        self.wait(Duration::from_secs(self.test.minutes * 60), || {
            if launcher.ended(Duration::ZERO).is_some() {
                return Some(Outcome::Ended);
            }
            let frozen = since.elapsed() > FREEZE_LIMIT
                && !has_begun(&self.path("out/driver.log"))
                && is_hung(id);
            frozen.then_some(Outcome::Froze)
        })
    }
}

/// Adds the files of a test to the results. Only known files, because others may tell something about the PC.
pub fn collect(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    folder: &Path,
    name: &str,
) -> Result<(), String> {
    let options = SimpleFileOptions::default();
    let mut add = |path: String, content: &[u8]| {
        zip.start_file(format!("{name}/{path}"), options)
            .map_err(|e| e.to_string())?;
        zip.write_all(content).map_err(|e| e.to_string())
    };
    for file in ["driver.log", "trace.log", "run.log"] {
        if let Ok(content) = fs::read(folder.join("out").join(file)) {
            add(file.to_owned(), &content)?;
        }
    }
    for (from, to, extension) in [
        ("local/throse/runs", "throse/runs", ".log"),
        // Saved by the recorder, and by the game. The name of the player is not in them, because the scores of the PC
        // are not copied.
        ("local/throse/runs", "throse/runs", ".rpy"),
        ("game/replay", "replay", ".rpy"),
        ("local/throse/starts", "throse/starts", ""),
        ("local/throse", "throse", ".lock"),
        ("game/snapshot", "snapshot", ".bmp"),
        // thcrap changes the pictures of the game to this.
        ("game/snapshot", "snapshot", ".png"),
    ] {
        for entry in fs::read_dir(folder.join(from)).into_iter().flatten() {
            let entry = entry.map_err(|e| e.to_string())?;
            let file = entry.file_name().to_string_lossy().into_owned();
            if entry.path().is_file() && file.ends_with(extension) {
                let content = fs::read(entry.path()).map_err(|e| e.to_string())?;
                add(format!("{to}/{file}"), &content)?;
            }
        }
    }
    if let Ok(log) = fs::read(folder.join("thcrap/logs/thcrap_log.txt")) {
        add("thcrap.log".to_owned(), plugin_lines(&log).as_bytes())?;
    }
    // An empty folder means that the loader ran, and that no start is counted as failed.
    if folder.join("local/throse/starts").is_dir() {
        zip.add_directory(format!("{name}/throse/starts"), options)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What thcrap says about the loader. The whole log has the paths of this PC.
fn plugin_lines(log: &[u8]) -> String {
    String::from_utf8_lossy(log)
        .lines()
        .filter(|l| l.starts_with("[Plugin] ") && l.contains("throse"))
        .map(|l| match l.contains(":\\") || l.contains(":/") {
            true => "[Plugin] (a line about throse with a path)\n".to_owned(),
            false => format!("{l}\n"),
        })
        .collect()
}

/// The description of all tests of a job.
pub fn summary(commit: &str, tests: &[Done]) -> Value {
    let tests: Vec<Value> = tests
        .iter()
        .map(|t| json!({"name": t.name, "outcome": t.outcome.text(), "left": t.left, "froze": t.froze}))
        .collect();
    json!({"runner": env!("CARGO_PKG_VERSION"), "commit": commit, "tests": tests})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_path_of_the_pc_is_sent() {
        let log = "C:\\someone\\thcrap\n[Plugin] throse_thcrap.dll: initialized and active\n\
                   [Plugin] Error loading C:\\someone\\throse_thcrap.dll: x\n[Plugin] a.dll: b\n";
        let lines = plugin_lines(log.as_bytes());
        assert!(!lines.contains("someone") && !lines.contains("a.dll"));
        assert_eq!(lines.lines().count(), 2);
    }

    #[test]
    fn only_freezes_while_loading_are_tried_again() {
        let run = |outcomes: Vec<Outcome>| {
            let mut left = outcomes.into_iter();
            let ((outcome, ()), froze) = retry(|_| (left.next().expect("too many starts"), ()));
            (outcome, froze, left.count())
        };
        use Outcome::*;
        assert_eq!(run(vec![Ended, Ended]), (Ended, 0, 1));
        assert_eq!(run(vec![Froze, Ended, Ended]), (Ended, 1, 1));
        assert_eq!(run(vec![Froze, Froze, Stopped]), (Stopped, 2, 0));
        assert_eq!(run(vec![Froze, Froze, Froze, Ended]), (Froze, 3, 1));
        assert_eq!(run(vec![TimedOut, Ended]), (TimedOut, 0, 1));
    }

    #[test]
    fn a_test_has_begun_with_the_first_line_of_the_driver() {
        let log = std::env::temp_dir().join(format!("subrose-begun-{}", std::process::id()));
        assert!(!has_begun(&log));
        fs::write(&log, "").unwrap();
        assert!(!has_begun(&log));
        fs::write(&log, "1\tstart\tstart\n").unwrap();
        assert!(has_begun(&log));
        fs::remove_file(log).unwrap();
    }

    #[test]
    fn unknown_files_are_not_collected() {
        let folder = std::env::temp_dir().join(format!("subrose-collect-{}", std::process::id()));
        for name in [
            "out/run.log",
            "out/secret.txt",
            "local/throse/starts/1",
            "game/scoreth11.dat",
            "game/replay/th11_01.rpy",
            "game/replay/other.txt",
            "local/throse/runs/a.partial.rpy",
        ] {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        collect(&mut zip, &folder, "t").unwrap();
        let zip = zip::ZipArchive::new(zip.finish().unwrap()).unwrap();
        let mut names: Vec<&str> = zip.file_names().collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "t/replay/th11_01.rpy",
                "t/run.log",
                "t/throse/runs/a.partial.rpy",
                "t/throse/starts/",
                "t/throse/starts/1",
            ]
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
