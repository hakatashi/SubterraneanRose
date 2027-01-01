//! What is asked for. It comes from another machine, so only what is expected is accepted.

use serde_json::Value;

/// The file with the tests. It is a part of the build, so its hash has been checked like that of the DLLs.
pub const TESTS: &str = "tests.json";
/// All names have to fit in the question to the person at the PC.
const MOST_TESTS: usize = 20;
/// Without "minutes" in tests.json.
const MINUTES: u64 = 10;
/// The folder with the build, next to those of the tests.
pub const BUILD: &str = "build";

#[derive(Debug, PartialEq)]
pub struct Test {
    pub name: String,
    pub thcrap: bool,
    pub thprac: bool,
    /// The recorder is damaged on purpose, to see that the test fails.
    pub broken: bool,
    pub steps: String,
    /// How long the automatic play may take.
    pub minutes: u64,
}

#[derive(Debug, PartialEq)]
pub struct Job {
    pub id: String,
    /// The ID of the workflow run on GitHub that has built the files.
    pub run: u64,
    /// The names of the tests. Whether they exist is only known once the build is here.
    pub tests: Vec<String>,
}

/// IDs and the names of tests are used as names of folders. An ID is also a part of a command.
fn is_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && name
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'z' | b'-'))
}

impl Job {
    pub fn parse(text: &str) -> Result<Self, String> {
        let job: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let id = job["id"]
            .as_str()
            .filter(|id| is_name(id))
            .ok_or("bad ID")?
            .to_owned();
        let run = job["run"].as_u64().ok_or("bad workflow run")?;
        let mut tests: Vec<String> = Vec::new();
        for name in job["tests"].as_array().ok_or("no tests")? {
            let name = name
                .as_str()
                .filter(|name| is_name(name) && *name != BUILD)
                .ok_or("bad name of a test")?;
            if tests.iter().any(|t| t == name) {
                return Err("the same test twice".to_owned());
            }
            tests.push(name.to_owned());
        }
        if tests.is_empty() || tests.len() > MOST_TESTS {
            return Err("no tests, or too many".to_owned());
        }
        Ok(Self { id, run, tests })
    }
}

/// Finds the tests with these names in the text of tests.json. That file may be newer than this program, so anything
/// unknown in them is an error. Otherwise, something else than what was meant would be tested.
pub fn find_tests(text: &str, names: &[String]) -> Result<Vec<Test>, String> {
    let all: Value = serde_json::from_str(text).map_err(|e| format!("{TESTS}: {e}"))?;
    names
        .iter()
        .map(|name| {
            let bad = |what: &str| format!("the test {name}: {what}");
            let test = all
                .get(name)
                .and_then(Value::as_object)
                .ok_or_else(|| bad("not in this build"))?;
            // The last three are only for the other machine.
            let known = [
                "route", "thprac", "broken", "steps", "minutes", "runs", "default", "playback",
            ];
            if let Some(key) = test.keys().find(|k| !known.contains(&k.as_str())) {
                return Err(bad(&format!("this runner does not know \"{key}\"")));
            }
            let flag = |key: &str| match test.get(key) {
                None => Ok(false),
                Some(value) => value.as_bool().ok_or_else(|| bad(key)),
            };
            Ok(Test {
                name: name.clone(),
                thcrap: match test.get("route").and_then(Value::as_str) {
                    Some("proxy") => false,
                    Some("thcrap") => true,
                    _ => return Err(bad("route")),
                },
                thprac: flag("thprac")?,
                broken: flag("broken")?,
                steps: test
                    .get("steps")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty() && !s.contains('\0'))
                    .ok_or_else(|| bad("steps"))?
                    .to_owned(),
                minutes: match test.get("minutes") {
                    None => MINUTES,
                    // A mistake must not become a test that never ends.
                    Some(value) => value
                        .as_u64()
                        .filter(|m| (1..=24 * 60).contains(m))
                        .ok_or_else(|| bad("minutes"))?,
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: &str = include_str!("../tests.json");

    #[test]
    fn accepts_names() {
        let job = Job::parse(r#"{"id":"20270101-1","run":5,"tests":["proxy","new-1"]}"#);
        let job = job.unwrap();
        assert_eq!((job.id.as_str(), job.run), ("20270101-1", 5));
        assert_eq!(job.tests, ["proxy", "new-1"]);
    }

    #[test]
    fn refuses_everything_else() {
        let many: Vec<String> = (0..=MOST_TESTS).map(|i| format!("t{i}")).collect();
        let many = serde_json::json!({"id": "a", "run": 5, "tests": many}).to_string();
        for text in [
            "",
            "{}",
            r#"{"id":"..","run":5,"tests":["proxy"]}"#,
            r#"{"id":"a b","run":5,"tests":["proxy"]}"#,
            r#"{"id":"","run":5,"tests":["proxy"]}"#,
            r#"{"id":"a","run":"5","tests":["proxy"]}"#,
            r#"{"id":"a","run":5,"tests":[]}"#,
            r#"{"id":"a","run":5,"tests":["../x"]}"#,
            r#"{"id":"a","run":5,"tests":["a\nb"]}"#,
            r#"{"id":"a","run":5,"tests":["build"]}"#,
            r#"{"id":"a","run":5,"tests":["proxy","proxy"]}"#,
            &many,
        ] {
            assert!(Job::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_test_can_be_read() {
        let all: Value = serde_json::from_str(ALL).unwrap();
        let names: Vec<String> = all.as_object().unwrap().keys().cloned().collect();
        for test in find_tests(ALL, &names).unwrap() {
            assert!(is_name(&test.name) && test.name != BUILD, "{}", test.name);
            let last = test.steps.split(' ').next_back();
            assert!(matches!(last, Some("close" | "crash")), "{}", test.name);
        }
        let tests = find_tests(ALL, &["proxy".to_owned(), "clear".to_owned()]).unwrap();
        assert!(tests[0].minutes == 10 && tests[1].minutes > 42);
        let tests = find_tests(ALL, &["thcrap-thprac".to_owned(), "broken".to_owned()]).unwrap();
        assert!(tests[0].thcrap && tests[0].thprac && !tests[0].broken);
        assert!(!tests[1].thcrap && !tests[1].thprac && tests[1].broken);
    }

    #[test]
    fn a_test_that_is_not_understood_is_refused() {
        let names = ["a".to_owned()];
        let good = r#"{"a":{"route":"proxy","steps":"start close","runs":[]}}"#;
        assert!(find_tests(good, &names).is_ok());
        for text in [
            "",
            "{}",
            r#"{"b":{"route":"proxy","steps":"start"}}"#,
            r#"{"a":{"route":"other","steps":"start"}}"#,
            r#"{"a":{"route":"proxy"}}"#,
            r#"{"a":{"route":"proxy","steps":""}}"#,
            r#"{"a":{"route":"proxy","steps":"start","thprac":"yes"}}"#,
            r#"{"a":{"route":"proxy","steps":"start","new":1}}"#,
            r#"{"a":{"route":"proxy","steps":"start","minutes":0}}"#,
            r#"{"a":{"route":"proxy","steps":"start","minutes":"60"}}"#,
            r#"{"a":{"route":"proxy","steps":"start","minutes":1441}}"#,
        ] {
            assert!(find_tests(text, &names).is_err(), "{text}");
        }
    }
}
