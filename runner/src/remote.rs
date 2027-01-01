//! The machine that asks for the tests. This program always starts the connection, with the SSH client of Windows, so
//! no port has to be open on this PC. The other side only accepts the three commands below (host/serve.py).

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use subrose_runner::build::LARGEST;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub struct Remote {
    ssh: PathBuf,
    host: String,
}

impl Remote {
    /// `host` is a name in the SSH configuration of the user, which has the address and the key.
    pub fn new(host: &str) -> Result<Self, String> {
        if host.is_empty() || host.starts_with('-') || host.contains(char::is_whitespace) {
            return Err("runner.json: bad host".to_owned());
        }
        // The full path, so that no other ssh.exe is used, which may have another configuration.
        let root = std::env::var_os("SystemRoot").ok_or("no SystemRoot")?;
        let ssh = PathBuf::from(root).join("System32\\OpenSSH\\ssh.exe");
        if !ssh.is_file() {
            return Err(format!("{} not found", ssh.display()));
        }
        Ok(Self {
            ssh,
            host: host.to_owned(),
        })
    }

    fn call(&self, command: &str, input: &[u8]) -> Result<Vec<u8>, String> {
        let mut child = Command::new(&self.ssh)
            // Never ask for anything, and notice when the other machine is gone.
            .args(["-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=10"])
            .args([
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=4",
            ])
            .args(["-o", "ClearAllForwardings=yes", &self.host, command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("ssh: {e}"))?;
        let mut stdin = child.stdin.take().expect("is a pipe");
        let mut stdout = child.stdout.take().expect("is a pipe").take(LARGEST + 1);
        let mut stderr = child.stderr.take().expect("is a pipe").take(4096);
        let (mut output, mut errors) = (Vec::new(), String::new());
        // All at the same time, because either side may wait for the other.
        thread::scope(|scope| {
            scope.spawn(move || stdin.write_all(input));
            scope.spawn(|| stderr.read_to_string(&mut errors));
            let _ = stdout.read_to_end(&mut output);
            // Otherwise ssh would wait forever to write the rest.
            drop(stdout);
        });
        let status = child.wait().map_err(|e| e.to_string())?;
        if output.len() as u64 > LARGEST {
            return Err("the answer is too large".to_owned());
        }
        if !status.success() {
            return Err(errors.lines().last().unwrap_or("ssh failed").to_owned());
        }
        Ok(output)
    }

    /// The next request, if there is one. It stays the next one until its results are sent.
    pub fn next(&self) -> Result<Option<String>, String> {
        let answer = self.call("next", b"")?;
        let text = String::from_utf8(answer).map_err(|e| e.to_string())?;
        Ok(Some(text).filter(|t| !t.trim().is_empty()))
    }

    pub fn artifact(&self, job: &str, name: &str) -> Result<Vec<u8>, String> {
        self.call(&format!("artifact {job} {name}"), b"")
    }

    pub fn send(&self, job: &str, results: &[u8]) -> Result<(), String> {
        self.call(&format!("result {job}"), results).map(|_| ())
    }
}
