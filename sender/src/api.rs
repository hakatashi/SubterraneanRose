//! The requests to the server. The meaning of the answers is defined in section 17.2 of docs/design.md.

use flate2::{Compression, write::GzEncoder};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::time::Duration;
use ureq::http::Response;
use ureq::{Agent, Body};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Enough for the largest log on a slow line.
const TIMEOUT: Duration = Duration::from_secs(120);
/// If the server does not say how long to wait.
const DEFAULT_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(24 * 60 * 60);

pub struct Api {
    agent: Agent,
    server: String,
}

/// Of a replay. The server tells the player if the end is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReplayState {
    Complete,
    /// What the recorder saved last before the game ended
    Partial,
}

/// What became of one log or replay.
#[derive(Debug, PartialEq)]
pub enum Upload {
    /// The server has it. The ID is the public one of the run.
    Stored(String),
    /// The server will never take it.
    Refused(String),
    /// The user has revoked the token.
    Revoked,
    /// The token is fine, but the account may not send.
    NotAllowed,
    /// A limit was reached. It applies to all files.
    Wait(Duration),
    /// Worth another try later.
    Failed(String),
}

pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub url: String,
    pub expires_in: Duration,
    pub interval: Duration,
}

struct Reply {
    status: u16,
    retry_after: Option<Duration>,
    body: Value,
}

impl Reply {
    fn read(response: Result<Response<Body>, ureq::Error>) -> Result<Self, String> {
        let mut response = response.map_err(|e| e.to_string())?;
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .map(|s| Duration::from_secs(s).min(LONGEST_WAIT));
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            status: response.status().as_u16(),
            retry_after,
            // Something between here and the server may answer with a page.
            body: serde_json::from_str(&text).unwrap_or(Value::Null),
        })
    }

    fn text(&self, key: &str) -> &str {
        self.body[key].as_str().unwrap_or_default()
    }

    fn describe(&self) -> String {
        format!("{} {}", self.status, self.text("error"))
            .trim_end()
            .to_owned()
    }
}

/// The same log must always give the same bytes, or the server takes a repeated upload for a different log. So the
/// header has no time.
pub fn compress(log: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(log)
        .and_then(|()| gz.finish())
        .expect("writing to memory does not fail")
}

impl Api {
    pub fn new(server: &str) -> Self {
        let config = Agent::config_builder()
            .http_status_as_error(false)
            // The token must not follow a redirect to another place.
            .max_redirects(0)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("throse-sender/", env!("CARGO_PKG_VERSION")));
        #[cfg(windows)]
        let config = config.tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        );
        Self {
            agent: config.build().into(),
            server: server.trim_end_matches('/').to_owned(),
        }
    }

    pub fn server(&self) -> &str {
        &self.server
    }

    pub fn upload(&self, token: &str, run: &str, log: &[u8]) -> Upload {
        let path = format!("/v1/runs/{run}");
        self.put(
            token,
            &path,
            &compress(log),
            ("content-type", "application/gzip"),
        )
    }

    /// Replays are already compressed by the format of the game.
    pub fn upload_replay(
        &self,
        token: &str,
        run: &str,
        state: ReplayState,
        replay: &[u8],
    ) -> Upload {
        let state = match state {
            ReplayState::Complete => "complete",
            ReplayState::Partial => "partial",
        };
        let path = format!("/v1/runs/{run}/replay");
        self.put(token, &path, replay, ("x-replay-state", state))
    }

    fn put(&self, token: &str, path: &str, body: &[u8], header: (&str, &str)) -> Upload {
        let sha256: String = Sha256::digest(body)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let reply = Reply::read(
            self.agent
                .put(format!("{}{path}", self.server))
                .header("authorization", format!("Bearer {token}"))
                .header("x-content-sha256", sha256)
                .header(header.0, header.1)
                .send(body),
        );
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => return Upload::Failed(error),
        };
        // Only answers that surely come from our server may stop anything for good. So the code has to match too.
        match (reply.status, reply.text("error")) {
            (202, _) if !reply.text("id").is_empty() => Upload::Stored(reply.text("id").to_owned()),
            (401, "unauthorized") => Upload::Revoked,
            (403, "not_allowed") => Upload::NotAllowed,
            (429, _) => Upload::Wait(reply.retry_after.unwrap_or(DEFAULT_WAIT)),
            (400, code @ ("bad_run_id" | "digest_required" | "bad_replay_state"))
            | (404, code @ "run_not_found")
            | (411, code @ "length_required")
            | (409, code @ ("different_log" | "different_replay"))
            | (413, code @ "too_large") => Upload::Refused(code.to_owned()),
            _ => Upload::Failed(reply.describe()),
        }
    }

    /// The error is a code of the server, or a description.
    pub fn device_code(&self) -> Result<DeviceCode, String> {
        let reply = Reply::read(
            self.agent
                .post(format!("{}/v1/device/code", self.server))
                .send_empty(),
        )?;
        let seconds = |key: &str| reply.body[key].as_u64().map(Duration::from_secs);
        let code = DeviceCode {
            device_code: reply.text("deviceCode").to_owned(),
            user_code: reply.text("userCode").to_owned(),
            url: reply.text("verificationUrl").to_owned(),
            expires_in: seconds("expiresIn").unwrap_or_default(),
            interval: seconds("interval").unwrap_or(Duration::from_secs(5)),
        };
        if reply.status != 200 || code.device_code.is_empty() || code.user_code.is_empty() {
            return Err(reply.describe());
        }
        Ok(code)
    }

    /// The server hands out the token only once.
    pub fn device_token(&self, device_code: &str) -> Result<String, String> {
        let reply = Reply::read(
            self.agent
                .post(format!("{}/v1/device/token", self.server))
                .content_type("application/json")
                .send(json!({ "deviceCode": device_code }).to_string()),
        )?;
        match (reply.status, reply.text("token"), reply.text("error")) {
            (200, token, _) if !token.is_empty() => Ok(token.to_owned()),
            (400 | 429, _, code) if !code.is_empty() => Err(code.to_owned()),
            _ => Err(reply.describe()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The other tests use plain HTTP, but TLS and the certificates depend on Windows. Any answer is fine, so this
    /// only needs Cloudflare and not a working server. Wine cannot do this (it insists on revocation lists).
    #[test]
    #[cfg(windows)]
    #[ignore = "needs the network"]
    fn connects_with_tls() {
        let api = Api::new(crate::SERVER);
        let reply = Reply::read(api.agent.get(format!("{}/v1/health", api.server)).call());
        assert!(reply.is_ok(), "{:?}", reply.err());
    }

    /// If an update of the compressor changes this, a log whose answer got lost before the update is refused after it
    /// (decision 0006). Both sides still have the log, so the hash may be updated, but not without noticing.
    #[test]
    fn compression_is_stable() {
        let log: String = (0..5000)
            .map(|i| format!("f\t{i}\t1\t{}\n", i * 7 % 1000))
            .collect();
        let hash: String = Sha256::digest(compress(log.as_bytes()))
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            hash,
            "572c5f12a85abff95a1a4b3dbae1cfff534db379630b1b2088b43572ddad20f5"
        );
    }
}
