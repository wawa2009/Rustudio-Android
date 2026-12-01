//! The REST matchmaker for a Team Create join (docs/TEAMCREATE.md §3).
//!
//! The call order is: `GetCanCollaborate` (with a
//! `robloxctx-authenticated-userid` header), then `POST
//! gamejoin.roblox.com/v1/team-create {gameJoinAttemptId, placeId}`, polled
//! until ready, yielding a join script.
//!
//! **Every call here changes server state** (it can start an RCC server), so
//! callers explicitly request a live join. [`Matchmaker::join`] requires
//! [`LiveJoinConsent`]; the live-session entry point supplies it for that request.

use crate::error::{NetError, Result};
use crate::joinscript::JoinScript;
use rustudio_account::Session;

/// `POST gamejoin.roblox.com/v1/team-create` — the matchmaker.
pub const GAMEJOIN_TEAM_CREATE: &str = "https://gamejoin.roblox.com/v1/team-create";
/// `POST .../team-create-service/v1/GetCanCollaborate`. Needs a
/// `robloxctx-authenticated-userid` header, supplied by the matchmaker.
pub const CAN_COLLABORATE: &str =
    "https://apis.roblox.com/team-create-service/v1/GetCanCollaborate";

/// The matchmaker request body (`TeamCreateRequest`). Only the two required
/// fields; the optional ones (gamerTag, joinOrigin, …) are omitted.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TeamCreateRequest {
    #[serde(rename = "gameJoinAttemptId")]
    pub game_join_attempt_id: String,
    #[serde(rename = "placeId")]
    pub place_id: u64,
}

impl TeamCreateRequest {
    pub fn new(place_id: u64, game_join_attempt_id: impl Into<String>) -> Self {
        TeamCreateRequest {
            game_join_attempt_id: game_join_attempt_id.into(),
            place_id,
        }
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("TeamCreateRequest serializes")
    }
}

/// The matchmaker reply (`GameJoinResponse`). `status`: by Studio's game-join
/// convention, 0/1 mean wait-and-poll and 2 means ready (docs/TEAMCREATE.md §3.4,
/// recalled). `join_script` is the inner `JoinInformation` JSON (or fetched
/// from `join_script_url`).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct GameJoinResponse {
    #[serde(default, rename = "status", alias = "Status")]
    pub status: Option<i64>,
    #[serde(default, rename = "message", alias = "Message")]
    pub message: Option<String>,
    #[serde(default, rename = "jobId", alias = "JobId")]
    pub job_id: Option<String>,
    #[serde(
        default,
        rename = "joinScript",
        alias = "settings",
        alias = "JoinScript",
        alias = "Settings"
    )]
    pub join_script: Option<serde_json::Value>,
    #[serde(default, rename = "joinScriptUrl", alias = "JoinScriptUrl")]
    pub join_script_url: Option<String>,
    #[serde(default, rename = "queuePosition", alias = "QueuePosition")]
    pub queue_position: Option<i64>,
    #[serde(default, rename = "statusData", alias = "StatusData")]
    pub status_data: Option<serde_json::Value>,
}

impl GameJoinResponse {
    pub fn is_ready(&self) -> bool {
        self.status == Some(2) && (self.join_script.is_some() || self.join_script_url.is_some())
    }
    pub fn is_waiting(&self) -> bool {
        matches!(self.status, Some(0 | 1 | 22))
    }
    /// Parse the inner join script, if present inline.
    pub fn parse_join_script(&self) -> Result<JoinScript> {
        let v = self
            .join_script
            .as_ref()
            .ok_or_else(|| NetError::JoinScript("no inline joinScript".into()))?;
        // The joinScript can be an object or a JSON string holding an object.
        let text = match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        JoinScript::parse(&text).map_err(NetError::JoinScript)
    }
}

/// `GetCanCollaborate` request body.
#[derive(Debug, Clone, serde::Serialize)]
pub struct CanCollaborateRequest {
    #[serde(rename = "universeId")]
    pub universe_id: u64,
}

impl CanCollaborateRequest {
    pub fn to_json(universe_id: u64) -> String {
        serde_json::to_string(&CanCollaborateRequest { universe_id })
            .expect("CanCollaborateRequest serializes")
    }
}

/// A capability token proving the caller means to open a live session (which
/// can start an RCC server). Construct it only at a real user action.
pub struct LiveJoinConsent(());
impl LiveJoinConsent {
    /// The caller affirms the user asked to join this live Team Create
    /// session and understands it contacts Roblox and may start a server.
    pub fn user_requested_live_join() -> Self {
        LiveJoinConsent(())
    }
}

/// Polling budget: Studio uses `FIntStudioTeamCreateGamejoinRequestTimeoutMs`
/// = 10000 per attempt (docs/TEAMCREATE.md §3.3).
#[derive(Debug, Clone, Copy)]
pub struct PollBudget {
    pub attempts: u32,
    pub delay_ms: u64,
}
impl Default for PollBudget {
    fn default() -> Self {
        PollBudget {
            // A cold Team Create server (nobody in the place) takes well
            // over 10 s to start; Studio keeps polling, so wait up to ~90 s.
            attempts: 90,
            delay_ms: 1000,
        }
    }
}

pub struct Matchmaker<'a> {
    session: &'a Session,
}

/// `POST gamejoin.roblox.com/v1/team-create-preemptive`: warms the RCC.
pub const GAMEJOIN_TEAM_CREATE_PREEMPTIVE: &str =
    "https://gamejoin.roblox.com/v1/team-create-preemptive";

/// What the matchmaker handed back: the join script plus the raw JSON (a
/// secret: it holds the tickets and tokens; never log or persist it except
/// to a 0600 research file the caller shreds).
pub struct JoinResult {
    pub join: JoinScript,
    pub raw: crate::Redacted,
}

impl<'a> Matchmaker<'a> {
    pub fn new(session: &'a Session) -> Self {
        Matchmaker { session }
    }

    fn post(&self, url: &str, body: &str) -> Result<(u16, String)> {
        self.post_timeout(url, body, std::time::Duration::from_secs(10))
    }

    fn post_timeout(&self, url: &str, body: &str, timeout: std::time::Duration) -> Result<(u16, String)> {
        let uid = self.session.profile.id.to_string();
        Ok(self.session.post_csrf_with_timeout(
            url,
            "application/json",
            body.as_bytes(),
            &[
                ("robloxctx-authenticated-userid", uid.as_str()),
                // gamejoin answers a browser user agent with HTTP 500
                // InternalServerError [verified: live 2026-11-05].
                ("User-Agent", "RobloxStudio/WinInet"),
            ],
            Some(timeout),
        )?)
    }

    /// `GetCanCollaborate` for a universe. Read-only on Roblox's side.
    pub fn can_collaborate(&self, universe_id: u64) -> Result<()> {
        let (status, text) = self.post(CAN_COLLABORATE, &CanCollaborateRequest::to_json(universe_id))?;
        if status != 200 {
            return Err(NetError::Http { what: "GetCanCollaborate".into(), status });
        }
        let v: serde_json::Value = serde_json::from_str(&text)?;
        if v.get("CanCollaborate").and_then(|b| b.as_bool()) == Some(true) {
            Ok(())
        } else {
            Err(NetError::CannotCollaborate(
                v.get("Error").and_then(|e| e.as_str()).unwrap_or("unknown").to_string(),
            ))
        }
    }

    /// The whole Studio open sequence (docs/TEAMCREATE.md §3): GetCanCollaborate,
    /// team-create-preemptive, then `/v1/team-create` polled until ready.
    /// **State-changing** (it can start an RCC): requires [`LiveJoinConsent`].
    pub fn join(
        &self,
        universe_id: u64,
        place_id: u64,
        consent: LiveJoinConsent,
        budget: PollBudget,
    ) -> Result<JoinResult> {
        self.join_with_progress(universe_id, place_id, consent, budget, &mut |_, _| {})
    }

    /// [`Self::join`], reporting each poll: (attempt, Roblox's message).
    pub fn join_with_progress(
        &self,
        universe_id: u64,
        place_id: u64,
        consent: LiveJoinConsent,
        budget: PollBudget,
        progress: &mut dyn FnMut(u32, &str),
    ) -> Result<JoinResult> {
        let never = std::sync::atomic::AtomicBool::new(false);
        self.join_with_progress_cancel(universe_id, place_id, consent, budget, &never, progress)
    }

    /// Cancellable [`Self::join_with_progress`]: checks `cancel` before every
    /// request and during sleeps so cancelling stops polling immediately, skips
    /// the redundant blocking preemptive call before `/v1/team-create`, and uses
    /// a progressive poll interval (fast 500 ms for warm servers, backing off to
    /// 2 s during cold RCC spin-ups).
    pub fn join_with_progress_cancel(
        &self,
        universe_id: u64,
        place_id: u64,
        _consent: LiveJoinConsent,
        budget: PollBudget,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(u32, &str),
    ) -> Result<JoinResult> {
        use std::sync::atomic::Ordering;
        let sleep_cancellable = |dur: std::time::Duration| -> bool {
            let end = std::time::Instant::now() + dur;
            while std::time::Instant::now() < end {
                if cancel.load(Ordering::Acquire) {
                    return true;
                }
                let step = end
                    .saturating_duration_since(std::time::Instant::now())
                    .min(std::time::Duration::from_millis(100));
                if !step.is_zero() {
                    std::thread::sleep(step);
                }
            }
            cancel.load(Ordering::Acquire)
        };
        let poll_delay = |attempt: u32| -> std::time::Duration {
            let ms = if attempt < 4 {
                budget.delay_ms.min(500)
            } else if attempt < 16 {
                budget.delay_ms
            } else {
                budget.delay_ms.max(2000)
            };
            std::time::Duration::from_millis(ms)
        };
        let started = std::time::Instant::now();
        let total = std::time::Duration::from_secs(90);
        if cancel.load(Ordering::Acquire) {
            return Err(NetError::Other("Cancelled".into()));
        }
        self.can_collaborate(universe_id)?;
        if cancel.load(Ordering::Acquire) {
            return Err(NetError::Other("Cancelled".into()));
        }
        let mut attempt_id = new_attempt_id();
        let mut body = TeamCreateRequest::new(place_id, attempt_id.clone()).to_json();
        // Best-effort preemptive warm-up for cold Team Create servers (short timeout so
        // warm servers are unaffected; failures are non-fatal).
        if !cancel.load(Ordering::Acquire) {
            match self.post_timeout(
                GAMEJOIN_TEAM_CREATE_PREEMPTIVE,
                &body,
                std::time::Duration::from_secs(3),
            ) {
                Ok((st, _)) => log::info!(
                    "team-create preemptive warm-up for place {place_id}: HTTP {st}"
                ),
                Err(e) => log::debug!(
                    "team-create preemptive warm-up skipped for place {place_id}: {e}"
                ),
            }
        }
        let mut attempt_started = std::time::Instant::now();
        let mut attempt_rotations: u32 = 0;
        let mut last = String::new();
        let mut last_logged_status: Option<Option<i64>> = None;
        for attempt in 0..budget.attempts {
            if cancel.load(Ordering::Acquire) {
                return Err(NetError::Other("Cancelled".into()));
            }
            progress(attempt + 1, &last);
            let remaining = total.saturating_sub(started.elapsed());
            if remaining.is_zero() { break; }
            let reply = self.post_timeout(GAMEJOIN_TEAM_CREATE, &body,
                remaining.min(std::time::Duration::from_secs(10)));
            let (status, text) = match reply {
                Ok((status, _)) if retryable_http(status) => {
                    last = format!("Temporary server error (HTTP {status}); retrying");
                    log::warn!("team-create place {place_id} check {}: HTTP {status}", attempt + 1);
                    progress(attempt + 1, &last);
                    if sleep_cancellable(poll_delay(attempt).min(total.saturating_sub(started.elapsed()))) {
                        return Err(NetError::Other("Cancelled".into()));
                    }
                    continue;
                }
                Ok(reply) => reply,
                Err(_) => {
                    last = "Request timed out or connection failed; retrying".into();
                    log::warn!("team-create place {place_id} check {}: transport error", attempt + 1);
                    progress(attempt + 1, &last);
                    if sleep_cancellable(poll_delay(attempt).min(total.saturating_sub(started.elapsed()))) {
                        return Err(NetError::Other("Cancelled".into()));
                    }
                    continue;
                }
            };
            if status != 200 {
                return Err(NetError::Http { what: "Team Create request".into(), status });
            }
            let resp: GameJoinResponse = serde_json::from_str(&text)?;
            let Some(code) = resp.status else {
                let keys = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| {
                        v.as_object().map(|o| {
                            let mut ks: Vec<&str> = o.keys().map(String::as_str).collect();
                            ks.sort_unstable();
                            ks.join(", ")
                        })
                    })
                    .unwrap_or_else(|| "non-object".into());
                log::warn!(
                    "team-create place {place_id} check {}: HTTP 200 missing status field (keys: {keys})",
                    attempt + 1
                );
                return Err(NetError::Other(format!(
                    "Unexpected Team Create response (missing status; keys: {keys})"
                )));
            };
            if attempt == 0 || last_logged_status != Some(resp.status) || (attempt + 1) % 5 == 0 {
                last_logged_status = Some(resp.status);
                log::info!(
                    "team-create place {place_id} check {}: status={code} job={} queue={:?} has_script={} has_url={} msg={:?}",
                    attempt + 1,
                    resp.job_id.is_some(),
                    resp.queue_position,
                    resp.join_script.is_some(),
                    resp.join_script_url.is_some(),
                    resp.message.as_deref().unwrap_or("")
                );
            }
            if resp.is_ready() {
                if let Some(js) = resp.join_script.as_ref() {
                    let raw = match js {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    return Ok(JoinResult { join: resp.parse_join_script()?, raw: crate::Redacted::new(raw) });
                }
                if let Some(url) = resp.join_script_url.as_deref() {
                    let (st, fetched) = self.session.get_with_headers(url, &[("User-Agent", "RobloxStudio/WinInet")])?;
                    if st == 200 {
                        let join = JoinScript::parse(&fetched).map_err(NetError::JoinScript)?;
                        return Ok(JoinResult { join, raw: crate::Redacted::new(fetched) });
                    }
                    return Err(NetError::JoinScript(format!(
                        "joinScriptUrl returned HTTP {st}"
                    )));
                }
                return Err(NetError::JoinScript("no inline joinScript".into()));
            }
            if !resp.is_waiting() {
                return Err(NetError::Other(describe_matchmaker_status(
                    code,
                    resp.message.as_deref(),
                )));
            }
            // If a cold allocation stays at status 0 with no jobId and no queuePosition
            // for 25 s, rotate to a fresh gameJoinAttemptId (up to twice) so a wedged
            // server allocation gets a clean start instead of spinning for 90 s.
            if code == 0
                && resp.job_id.is_none()
                && resp.queue_position.unwrap_or(0) <= 0
                && attempt_started.elapsed() >= std::time::Duration::from_secs(25)
                && attempt_rotations < 2
            {
                attempt_rotations += 1;
                attempt_id = new_attempt_id();
                body = TeamCreateRequest::new(place_id, attempt_id.clone()).to_json();
                attempt_started = std::time::Instant::now();
                log::warn!(
                    "team-create place {place_id} stuck at status=0; rotating gameJoinAttemptId (retry {attempt_rotations})"
                );
                let _ = self.post_timeout(
                    GAMEJOIN_TEAM_CREATE_PREEMPTIVE,
                    &body,
                    std::time::Duration::from_secs(3),
                );
                last = format!("Retrying Team Create server request (attempt {})", attempt_rotations + 1);
            } else {
                last = match resp.message.filter(|m| !m.trim().is_empty()) {
                    Some(m) => m,
                    None => match (code, resp.queue_position) {
                        (_, Some(q)) if q > 0 => format!("Queued for server (position {q})"),
                        (22, _) => "Waiting in Roblox server queue".into(),
                        (1, _) => "Roblox server is loading the place".into(),
                        _ => "Waiting for Roblox to start the server".into(),
                    },
                };
            }
            if sleep_cancellable(poll_delay(attempt).min(total.saturating_sub(started.elapsed()))) {
                return Err(NetError::Other("Cancelled".into()));
            }
        }
        if !last.is_empty() {
            log::warn!("team-create place {place_id} timed out: {last}");
        }
        Err(NetError::MatchmakerTimeout)
    }
}

fn retryable_http(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

fn describe_matchmaker_status(status: i64, message: Option<&str>) -> String {
    let reason = match status {
        3 => "Team Create is disabled for this place",
        4 => "Roblox server error starting Team Create",
        5 => "Team Create session ended",
        6 => "Team Create server is full",
        10 => "Session disconnected before join",
        11 => "Access to this place is restricted",
        12 => "Account is not authorized to edit this place",
        18 => "Too many join requests; please wait a moment",
        _ => "Roblox rejected the Team Create request",
    };
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => format!("{reason} (status {status}: {m})"),
        None => format!("{reason} (status {status})"),
    }
}

/// A fresh GUID-shaped join-attempt id. Not a secret.
fn new_attempt_id() -> String {
    // A v4-looking id from the system clock and address entropy. The server
    // only needs it unique per attempt; it is not a credential.
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let a = (n & 0xffff_ffff) as u32;
    let b = ((n >> 32) & 0xffff) as u16;
    let c = 0x4000u16 | (((n >> 48) & 0x0fff) as u16);
    let d = 0x8000u16 | (((n >> 60) & 0x3fff) as u16);
    let e = n & 0xffff_ffff_ffff;
    format!("{a:08x}-{b:04x}-{c:04x}-{d:04x}-{e:012x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_temporary_failures_but_not_permission_denials() {
        for status in [408, 429, 500, 502, 503, 504] { assert!(retryable_http(status)); }
        for status in [200, 400, 401, 403, 404] { assert!(!retryable_http(status)); }
    }

    #[test]
    fn request_body_shape() {
        let r = TeamCreateRequest::new(100000000000004, "ABC-123");
        let v: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
        assert_eq!(v["placeId"], 100000000000004u64);
        assert_eq!(v["gameJoinAttemptId"], "ABC-123");
        assert_eq!(v.as_object().unwrap().len(), 2);
    }

    #[test]
    fn can_collaborate_body() {
        let v: serde_json::Value =
            serde_json::from_str(&CanCollaborateRequest::to_json(10000000003)).unwrap();
        assert_eq!(v["universeId"], 10000000003u64);
    }

    #[test]
    fn response_ready_and_waiting() {
        let ready: GameJoinResponse = serde_json::from_str(
            r#"{"status":2,"joinScript":{"MachineAddress":"1.2.3.4","ServerPort":5}}"#,
        )
        .unwrap();
        assert!(ready.is_ready());
        let js = ready.parse_join_script().unwrap();
        assert_eq!(js.machine_address, "1.2.3.4");

        let waiting: GameJoinResponse = serde_json::from_str(r#"{"status":0}"#).unwrap();
        assert!(waiting.is_waiting() && !waiting.is_ready());
    }

    #[test]
    fn attempt_id_is_guid_shaped() {
        let id = new_attempt_id();
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[4].len(), 12);
    }
}
