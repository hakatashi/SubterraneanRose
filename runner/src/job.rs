//! What is asked for. Everything in it comes from another machine, so only known values are accepted.

use serde_json::Value;

/// The tests, which host/request.py reads too.
const TESTS: &str = include_str!("../tests.json");

#[derive(Debug, PartialEq)]
pub struct Test {
    pub name: String,
    pub thcrap: bool,
    pub thprac: bool,
    /// The recorder is damaged on purpose, to see that the test fails.
    pub broken: bool,
    pub steps: String,
}

#[derive(Debug, PartialEq)]
pub struct Job {
    pub id: String,
    /// The ID of the workflow run on GitHub that has built the files.
    pub run: u64,
    pub tests: Vec<Test>,
}

pub fn test(name: &str) -> Option<Test> {
    let all: Value = serde_json::from_str(TESTS).expect("tests.json is valid");
    let test = all.get(name)?;
    Some(Test {
        name: name.to_owned(),
        thcrap: test["route"] == "thcrap",
        thprac: test["thprac"] == true,
        broken: test["broken"] == true,
        steps: test["steps"].as_str()?.to_owned(),
    })
}

/// The ID is used as the name of a folder and in a command.
fn is_id(id: &str) -> bool {
    (1..=40).contains(&id.len())
        && id
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'z' | b'-'))
}

impl Job {
    pub fn parse(text: &str) -> Result<Self, String> {
        let job: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let id = job["id"]
            .as_str()
            .filter(|id| is_id(id))
            .ok_or("bad ID")?
            .to_owned();
        let run = job["run"].as_u64().ok_or("bad workflow run")?;
        let mut tests: Vec<Test> = Vec::new();
        for name in job["tests"].as_array().ok_or("no tests")? {
            let test = name.as_str().and_then(test).ok_or("unknown test")?;
            if tests.contains(&test) {
                return Err("the same test twice".to_owned());
            }
            tests.push(test);
        }
        if tests.is_empty() {
            return Err("no tests".to_owned());
        }
        Ok(Self { id, run, tests })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_known_tests() {
        let job = Job::parse(r#"{"id":"20270101-1","run":5,"tests":["proxy","thcrap-thprac"]}"#);
        let job = job.unwrap();
        assert_eq!((job.id.as_str(), job.run), ("20270101-1", 5));
        assert!(!job.tests[0].thcrap && !job.tests[0].thprac && !job.tests[0].broken);
        assert!(job.tests[1].thcrap && job.tests[1].thprac);
    }

    #[test]
    fn refuses_everything_else() {
        for text in [
            "",
            "{}",
            r#"{"id":"..","run":5,"tests":["proxy"]}"#,
            r#"{"id":"a b","run":5,"tests":["proxy"]}"#,
            r#"{"id":"","run":5,"tests":["proxy"]}"#,
            r#"{"id":"a","run":"5","tests":["proxy"]}"#,
            r#"{"id":"a","run":5,"tests":[]}"#,
            r#"{"id":"a","run":5,"tests":["cmd"]}"#,
            r#"{"id":"a","run":5,"tests":["proxy","proxy"]}"#,
        ] {
            assert!(Job::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn every_test_can_be_read() {
        let all: Value = serde_json::from_str(TESTS).unwrap();
        for name in all.as_object().unwrap().keys() {
            assert!(test(name).unwrap().steps.ends_with(" close"), "{name}");
        }
    }
}
