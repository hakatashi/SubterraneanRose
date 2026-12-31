//! Runs tests without the approval and the other machine, to develop the runner itself:
//!   local <runner.json> <folder with all DLLs and programs> <new folder> <test>...
//! It is not part of the program that is installed.

#[cfg(windows)]
fn main() {
    use std::io::Cursor;
    use std::path::PathBuf;
    use subrose_runner::{job, session, windows::StopKey};

    let args: Vec<String> = std::env::args().skip(1).collect();
    let config = std::fs::read_to_string(&args[0]).expect("runner.json");
    let sources = session::Sources::read(&serde_json::from_str(&config).expect("JSON")).unwrap();
    let (build, out) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]));
    let stop = StopKey::new().unwrap();
    std::fs::create_dir(&out).expect("a new folder");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut done = Vec::new();
    for name in &args[3..] {
        let test = job::test(name).expect("a known test");
        let folder = out.join(name);
        let (outcome, left) = session::run(&folder, &test, &build, &sources, &|| stop.is_pressed());
        println!("{name}: {} {left:?}", outcome.text());
        session::collect(&mut zip, &folder, name).unwrap();
        done.push((name.clone(), outcome, left));
    }
    use std::io::Write;
    zip.start_file("result.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(session::summary("", &done).to_string().as_bytes())
        .unwrap();
    std::fs::write(out.join("results.zip"), zip.finish().unwrap().into_inner()).unwrap();
}

#[cfg(not(windows))]
fn main() {}
