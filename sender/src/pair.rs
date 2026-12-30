//! Connects this PC to an account (section 12.3 of docs/design.md).

use crate::api::{Api, DeviceCode};
use std::time::{Duration, Instant};

/// As in RFC 8628.
const SLOW_DOWN: Duration = Duration::from_secs(5);
/// The limit of the server is per minute.
const RATE_LIMITED: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum PairError {
    Denied,
    Expired,
    RateLimited,
    Failed(String),
}

/// Returns the token when the user has approved. `show` has to present the code.
pub fn pair(
    api: &Api,
    show: impl FnOnce(&DeviceCode),
    sleep: fn(Duration),
) -> Result<String, PairError> {
    let code = api.device_code().map_err(|error| {
        if error.ends_with("rate_limited") {
            PairError::RateLimited
        } else {
            PairError::Failed(error)
        }
    })?;
    show(&code);
    let end = Instant::now() + code.expires_in;
    let mut interval = code.interval;
    loop {
        sleep(interval);
        let error = match api.device_token(&code.device_code) {
            Ok(token) => return Ok(token),
            Err(error) => error,
        };
        match error.as_str() {
            "authorization_pending" => {}
            "slow_down" => interval += SLOW_DOWN,
            "rate_limited" => sleep(RATE_LIMITED),
            "access_denied" => return Err(PairError::Denied),
            "expired_token" => return Err(PairError::Expired),
            "invalid_grant" | "invalid_request" => {
                return Err(PairError::Failed(error));
            }
            // The connection may come back while the user is still in the browser.
            _ => {}
        }
        if Instant::now() >= end {
            return Err(PairError::Expired);
        }
    }
}
