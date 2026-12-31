//! The files to test. They come from the machine that asks for the test, but which commit they belong to, and their
//! hashes, come from GitHub. So that machine cannot pass off anything else as the build of a commit.

use crate::job::TESTS;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;
use std::time::Duration;
use ureq::Agent;

const REPOSITORY: &str = "hakatashi/SubterraneanRose";
const WORKFLOW: &str = ".github/workflows/check.yml";
const TIMEOUT: Duration = Duration::from_secs(30);
pub const LARGEST: u64 = 64 * 1024 * 1024;

/// The artifacts of the workflow, and the files that are taken from each.
pub const ARTIFACTS: [(&str, &[&str]); 3] = [
    ("mod", &["dinput8.dll", "throse.dll", "throse_thcrap.dll"]),
    (
        "scenario",
        &["scenario_driver.dll", "scenario_launch.exe", TESTS],
    ),
    ("sender", &["throse-sender.exe"]),
];

#[derive(Debug)]
pub struct Build {
    pub commit: String,
    pub branch: String,
    pub title: String,
    /// The name of an artifact and its SHA-256. There may be several of the same name if the workflow ran again.
    hashes: Vec<(String, String)>,
}

/// Something from GitHub for people to read. A branch or a commit must not be able to fake the rest of the question.
fn one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    line.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .take(80)
        .collect()
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Build {
    /// `run` and `artifacts` are the answers of GitHub about the workflow run.
    fn check(id: u64, run: &Value, artifacts: &Value) -> Result<Self, String> {
        let expected = [
            ("the ID", run["id"] == id),
            ("the workflow", run["path"] == WORKFLOW),
            (
                "the repository",
                run["repository"]["full_name"] == REPOSITORY,
            ),
            // Anyone can make a fork, and a pull request from it would run the same workflow.
            (
                "the repository of the commit",
                run["head_repository"]["full_name"] == REPOSITORY,
            ),
            (
                "the event",
                run["event"] == "push" || run["event"] == "pull_request",
            ),
            ("the conclusion", run["conclusion"] == "success"),
        ];
        if let Some((what, _)) = expected.iter().find(|(_, ok)| !ok) {
            return Err(format!("{what} of the workflow run is not as expected"));
        }
        let commit = run["head_sha"].as_str().unwrap_or_default();
        if !is_hex(commit, 40) {
            return Err("the workflow run has no commit".to_owned());
        }
        let mut hashes = Vec::new();
        for artifact in artifacts["artifacts"].as_array().into_iter().flatten() {
            let hash = artifact["digest"]
                .as_str()
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|h| is_hex(h, 64));
            if let (Some(name), Some(hash)) = (artifact["name"].as_str(), hash)
                && artifact["workflow_run"]["id"] == id
            {
                hashes.push((name.to_owned(), hash.to_ascii_lowercase()));
            }
        }
        for (name, _) in ARTIFACTS {
            if !hashes.iter().any(|(n, _)| n == name) {
                return Err(format!("the workflow run has no artifact {name}"));
            }
        }
        Ok(Self {
            commit: commit.to_owned(),
            branch: one_line(run["head_branch"].as_str().unwrap_or_default()),
            title: one_line(run["head_commit"]["message"].as_str().unwrap_or_default()),
            hashes,
        })
    }

    /// Asks GitHub. This needs no account, because the repository is public.
    pub fn look_up(id: u64) -> Result<Self, String> {
        let config = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("subrose-runner/", env!("CARGO_PKG_VERSION")));
        #[cfg(windows)]
        let config = config.tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        );
        let agent: Agent = config.build().into();
        let get = |path: String| -> Result<Value, String> {
            let url = format!("https://api.github.com/repos/{REPOSITORY}/actions/runs/{path}");
            let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
            let text = response
                .body_mut()
                .read_to_string()
                .map_err(|e| e.to_string())?;
            serde_json::from_str(&text).map_err(|e| e.to_string())
        };
        Self::check(
            id,
            &get(id.to_string())?,
            &get(format!("{id}/artifacts?per_page=100"))?,
        )
    }

    /// Checks an artifact, and writes the files that are needed. Nothing is written if the hash is wrong.
    pub fn unpack(&self, name: &str, data: &[u8], folder: &Path) -> Result<(), String> {
        let hash: String = Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !self.hashes.iter().any(|(n, h)| n == name && *h == hash) {
            return Err(format!("{name}: the hash is not the one on GitHub"));
        }
        let files = ARTIFACTS.iter().find(|(n, _)| *n == name);
        let (_, files) = files.ok_or("unknown artifact")?;
        let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|e| e.to_string())?;
        for file in *files {
            let mut content = Vec::new();
            zip.by_name(file)
                .map_err(|e| format!("{name}: {file}: {e}"))?
                .take(LARGEST)
                .read_to_end(&mut content)
                .map_err(|e| e.to_string())?;
            fs::write(folder.join(file), content).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn run() -> Value {
        json!({
            "id": 7, "path": WORKFLOW, "event": "pull_request", "conclusion": "success",
            "repository": {"full_name": REPOSITORY}, "head_repository": {"full_name": REPOSITORY},
            "head_sha": "a".repeat(40), "head_branch": "topic", "head_commit": {"message": "Title\n\nBody"},
        })
    }

    fn artifacts(hash: &str) -> Value {
        let one = |name: &str| json!({"name": name, "digest": format!("sha256:{hash}"), "workflow_run": {"id": 7}});
        json!({"artifacts": [one("mod"), one("scenario"), one("sender"), one("other")]})
    }

    #[test]
    fn takes_a_build_of_this_repository() {
        let build = Build::check(7, &run(), &artifacts(&"0".repeat(64))).unwrap();
        assert_eq!(
            (build.branch.as_str(), build.title.as_str()),
            ("topic", "Title")
        );
    }

    #[test]
    fn refuses_other_builds() {
        let good = artifacts(&"0".repeat(64));
        for (key, value) in [
            ("id", json!(8)),
            ("path", json!(".github/workflows/other.yml")),
            ("event", json!("workflow_dispatch")),
            ("conclusion", json!("failure")),
            ("repository", json!({"full_name": "someone/else"})),
            ("head_repository", json!({"full_name": "someone/fork"})),
            ("head_repository", json!(null)),
            ("head_sha", json!("main")),
        ] {
            let mut run = run();
            run[key] = value;
            assert!(Build::check(7, &run, &good).is_err(), "{key}");
        }
        assert!(Build::check(7, &run(), &json!({})).is_err());
        assert!(Build::check(7, &run(), &artifacts("0")).is_err());
        let mut other = good;
        other["artifacts"][1]["workflow_run"]["id"] = json!(8);
        assert!(Build::check(7, &run(), &other).is_err());
    }

    #[test]
    fn titles_cannot_add_lines_or_change_the_direction() {
        assert_eq!(one_line("a\u{202e}b\u{7}c\nd"), "abc");
        assert_eq!(one_line(&"x".repeat(200)).len(), 80);
    }

    #[test]
    fn unpacks_only_what_has_the_right_hash() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["throse-sender.exe", "other.exe", "../evil.exe"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"content").unwrap();
        }
        let data = zip.finish().unwrap().into_inner();
        let hash: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let build = Build::check(7, &run(), &artifacts(&hash)).unwrap();
        let folder =
            std::env::temp_dir().join(format!("subrose-runner-test-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();

        let mut changed = data.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(build.unpack("sender", &changed, &folder).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        build.unpack("sender", &data, &folder).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        // The right hash, but not what the artifact must contain.
        assert!(build.unpack("mod", &data, &folder).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}
