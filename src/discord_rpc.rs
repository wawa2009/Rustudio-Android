//! Discord Social SDK Rich Presence + Android OAuth2 PKCE integration
//! (`RustudioAndroid - <Place Name>`).
//!
//! On Android, dynamically loads `libdiscord_partner_sdk.so` (bundled from the
//! Discord Social SDK AAR) via `dlopen`/`dlsym` using the exact C ABI from
//! `cdiscord.h`, so desktop builds and `cargo check` have zero link-time
//! dependency on the proprietary binary.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Public Discord Application ID for Rustudio Android.
pub const DISCORD_APP_ID: u64 = 1576945794349662238;

const CALLBACK_POLL_ACTIVE: Duration = Duration::from_millis(75);
const CALLBACK_POLL_IDLE: Duration = Duration::from_millis(250);
#[cfg(target_os = "android")]
const RP_RETRY_COOLDOWN: Duration = Duration::from_secs(3);

/// Maximum time to wait in `AuthState::Authorizing` before assuming the user
/// dismissed Custom Tabs / Discord without completing authorization.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(120);

/// Refresh tokens slightly before nominal expiry (60 seconds).
pub const TOKEN_EXPIRY_MARGIN_SECS: u64 = 60;

/// Discord `Discord_Client_Status` enum values from `cdiscord.h`.
pub const STATUS_DISCONNECTED: i32 = 0;
pub const STATUS_CONNECTING: i32 = 1;
pub const STATUS_CONNECTED: i32 = 2;
pub const STATUS_READY: i32 = 3;
pub const STATUS_RECONNECTING: i32 = 4;
pub const STATUS_DISCONNECTING: i32 = 5;
pub const STATUS_HTTP_WAIT: i32 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthState {
    NotConnected,
    Authorizing,
    ExchangingToken,
    RefreshingToken,
    UpdatingToken,
    Connecting,
    Connected,
    Error(String),
}

impl AuthState {
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            AuthState::Authorizing
                | AuthState::ExchangingToken
                | AuthState::RefreshingToken
                | AuthState::UpdatingToken
                | AuthState::Connecting
        )
    }

    pub fn label(&self) -> String {
        match self {
            AuthState::Connected => "Connected".to_string(),
            AuthState::Authorizing | AuthState::ExchangingToken => "Authorizing...".to_string(),
            AuthState::RefreshingToken | AuthState::UpdatingToken | AuthState::Connecting => {
                "Connecting...".to_string()
            }
            AuthState::NotConnected => "Not connected".to_string(),
            AuthState::Error(msg) => {
                if msg.is_empty() {
                    "Connection error".to_string()
                } else {
                    format!("Error: {msg}")
                }
            }
        }
    }

    pub fn poll_interval(&self) -> Duration {
        if self.is_busy() {
            CALLBACK_POLL_ACTIVE
        } else {
            CALLBACK_POLL_IDLE
        }
    }
}

/// Returns `true` if `access_token` is non-empty and still has at least
/// `TOKEN_EXPIRY_MARGIN_SECS` remaining before `expires_at` (UNIX seconds).
pub fn is_token_valid(access_token: &str, expires_at: u64, now_secs: u64) -> bool {
    !access_token.is_empty() && expires_at > now_secs.saturating_add(TOKEN_EXPIRY_MARGIN_SECS)
}

/// Computes the absolute UNIX-seconds expiry timestamp from an OAuth `expires_in`.
pub fn compute_expires_at(now_secs: u64, expires_in: i32) -> u64 {
    if expires_in <= 0 {
        0
    } else {
        now_secs.saturating_add(expires_in as u64)
    }
}

/// Formats a Discord username (and display name when distinct) for storage and UI.
pub fn format_connected_user(username: &str, display_name: &str) -> Option<String> {
    let u = username.trim().trim_start_matches('@');
    let d = display_name.trim();
    if u.is_empty() {
        if d.is_empty() {
            None
        } else {
            Some(d.to_string())
        }
    } else if !d.is_empty() && !d.eq_ignore_ascii_case(u) {
        Some(format!("{d} (@{u})"))
    } else {
        Some(u.to_string())
    }
}

fn format_user_mention(user: &str) -> String {
    if user.starts_with('@') || user.contains("(@") {
        user.to_string()
    } else {
        format!("@{user}")
    }
}

#[cfg(target_os = "android")]
fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
enum TokenExchangeOutcome {
    Ok {
        access_token: String,
        refresh_token: String,
        expires_in: i32,
    },
    Err(String),
}

#[allow(dead_code)]
#[derive(Default)]
struct SharedState {
    #[cfg(target_os = "android")]
    result_fns: Option<ffi::ResultFns>,
    sdk_status: i32,
    last_sdk_error: Option<String>,
    pending_auth: Option<Result<(String, String), String>>,
    pending_token: Option<TokenExchangeOutcome>,
    pending_update_token: Option<Result<(), String>>,
    rp_failed: bool,
}

#[cfg(target_os = "android")]
mod ffi {
    use super::{SharedState, TokenExchangeOutcome};
    use std::ffi::{c_char, c_void};
    use std::sync::{Arc, Mutex};

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordString {
        pub ptr: *mut u8,
        pub size: usize,
    }

    impl DiscordString {
        pub fn from_bytes(bytes: &mut [u8]) -> Self {
            Self {
                ptr: bytes.as_mut_ptr(),
                size: bytes.len(),
            }
        }

        pub fn empty() -> Self {
            Self {
                ptr: std::ptr::null_mut(),
                size: 0,
            }
        }

        pub unsafe fn to_rust_string(self) -> String {
            if self.ptr.is_null() || self.size == 0 {
                return String::new();
            }
            let slice = std::slice::from_raw_parts(self.ptr, self.size);
            String::from_utf8_lossy(slice).into_owned()
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordClient {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordActivity {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordActivityTimestamps {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    pub struct DiscordClientResult {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordAuthorizationCodeChallenge {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordAuthorizationCodeVerifier {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordAuthorizationArgs {
        pub opaque: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DiscordUserHandle {
        pub opaque: *mut c_void,
    }

    pub const ACTIVITY_TYPE_PLAYING: i32 = 0;
    pub const TOKEN_TYPE_BEARER: i32 = 1;
    pub const LOG_SEVERITY_INFO: i32 = 2;

    pub type FreeFn = Option<unsafe extern "C" fn(*mut c_void)>;

    pub type AuthorizationCb = Option<
        unsafe extern "C" fn(
            *mut DiscordClientResult,
            DiscordString,
            DiscordString,
            *mut c_void,
        ),
    >;

    pub type TokenExchangeCb = Option<
        unsafe extern "C" fn(
            *mut DiscordClientResult,
            DiscordString,
            DiscordString,
            i32,
            i32,
            DiscordString,
            *mut c_void,
        ),
    >;

    pub type UpdateTokenCb =
        Option<unsafe extern "C" fn(*mut DiscordClientResult, *mut c_void)>;

    pub type UpdateRichPresenceCb =
        Option<unsafe extern "C" fn(*mut DiscordClientResult, *mut c_void)>;

    pub type LogCb = Option<unsafe extern "C" fn(DiscordString, i32, *mut c_void)>;

    pub type OnStatusChangedCb = Option<unsafe extern "C" fn(i32, i32, i32, *mut c_void)>;

    #[derive(Clone, Copy)]
    pub struct ResultFns {
        pub free: unsafe extern "C" fn(*mut c_void),
        pub result_successful: unsafe extern "C" fn(*mut DiscordClientResult) -> bool,
        pub result_error: unsafe extern "C" fn(*mut DiscordClientResult, *mut DiscordString),
        pub result_error_code: unsafe extern "C" fn(*mut DiscordClientResult) -> i32,
    }

    impl ResultFns {
        pub unsafe fn format_error(self, result: *mut DiscordClientResult) -> String {
            if result.is_null() {
                return "null ClientResult".to_string();
            }
            let code = (self.result_error_code)(result);
            let mut ds = DiscordString::empty();
            (self.result_error)(result, &mut ds);
            let msg = ds.to_rust_string();
            if !ds.ptr.is_null() {
                (self.free)(ds.ptr as *mut c_void);
            }
            if msg.is_empty() {
                format!("error code {code}")
            } else if code != 0 {
                format!("{msg} (code {code})")
            } else {
                msg
            }
        }
    }

    pub struct Lib {
        _handle: *mut c_void,
        pub free: unsafe extern "C" fn(*mut c_void),
        pub run_callbacks: unsafe extern "C" fn(),

        pub client_init: unsafe extern "C" fn(*mut DiscordClient),
        pub client_drop: unsafe extern "C" fn(*mut DiscordClient),
        pub client_set_app_id: unsafe extern "C" fn(*mut DiscordClient, u64),
        pub client_add_log_callback:
            unsafe extern "C" fn(*mut DiscordClient, LogCb, FreeFn, *mut c_void, i32),
        pub client_set_status_changed_callback:
            unsafe extern "C" fn(*mut DiscordClient, OnStatusChangedCb, FreeFn, *mut c_void),
        pub client_get_default_presence_scopes: unsafe extern "C" fn(*mut DiscordString),
        pub client_create_auth_code_verifier:
            unsafe extern "C" fn(*mut DiscordClient, *mut DiscordAuthorizationCodeVerifier),
        pub client_authorize: unsafe extern "C" fn(
            *mut DiscordClient,
            *mut DiscordAuthorizationArgs,
            AuthorizationCb,
            FreeFn,
            *mut c_void,
        ),
        pub client_get_token: unsafe extern "C" fn(
            *mut DiscordClient,
            u64,
            DiscordString,
            DiscordString,
            DiscordString,
            TokenExchangeCb,
            FreeFn,
            *mut c_void,
        ),
        pub client_refresh_token: unsafe extern "C" fn(
            *mut DiscordClient,
            u64,
            DiscordString,
            TokenExchangeCb,
            FreeFn,
            *mut c_void,
        ),
        pub client_update_token: unsafe extern "C" fn(
            *mut DiscordClient,
            i32,
            DiscordString,
            UpdateTokenCb,
            FreeFn,
            *mut c_void,
        ),
        pub client_connect: unsafe extern "C" fn(*mut DiscordClient),
        pub client_disconnect: unsafe extern "C" fn(*mut DiscordClient),
        pub client_get_status: unsafe extern "C" fn(*mut DiscordClient) -> i32,
        pub client_update_rp: unsafe extern "C" fn(
            *mut DiscordClient,
            *mut DiscordActivity,
            UpdateRichPresenceCb,
            FreeFn,
            *mut c_void,
        ),
        pub client_clear_rp: unsafe extern "C" fn(*mut DiscordClient),

        pub auth_args_init: unsafe extern "C" fn(*mut DiscordAuthorizationArgs),
        pub auth_args_drop: unsafe extern "C" fn(*mut DiscordAuthorizationArgs),
        pub auth_args_set_client_id: unsafe extern "C" fn(*mut DiscordAuthorizationArgs, u64),
        pub auth_args_set_scopes:
            unsafe extern "C" fn(*mut DiscordAuthorizationArgs, DiscordString),
        pub auth_args_set_code_challenge: unsafe extern "C" fn(
            *mut DiscordAuthorizationArgs,
            *mut DiscordAuthorizationCodeChallenge,
        ),

        pub verifier_drop: unsafe extern "C" fn(*mut DiscordAuthorizationCodeVerifier),
        pub verifier_challenge: unsafe extern "C" fn(
            *mut DiscordAuthorizationCodeVerifier,
            *mut DiscordAuthorizationCodeChallenge,
        ),
        pub verifier_verifier:
            unsafe extern "C" fn(*mut DiscordAuthorizationCodeVerifier, *mut DiscordString),
        pub challenge_drop: unsafe extern "C" fn(*mut DiscordAuthorizationCodeChallenge),

        pub activity_init: unsafe extern "C" fn(*mut DiscordActivity),
        pub activity_drop: unsafe extern "C" fn(*mut DiscordActivity),
        pub activity_set_type: unsafe extern "C" fn(*mut DiscordActivity, i32),
        pub activity_set_state: unsafe extern "C" fn(*mut DiscordActivity, *mut DiscordString),
        pub activity_set_details: unsafe extern "C" fn(*mut DiscordActivity, *mut DiscordString),
        pub activity_set_timestamps:
            unsafe extern "C" fn(*mut DiscordActivity, *mut DiscordActivityTimestamps),
        pub timestamps_init: unsafe extern "C" fn(*mut DiscordActivityTimestamps),
        pub timestamps_drop: unsafe extern "C" fn(*mut DiscordActivityTimestamps),
        pub timestamps_set_start: unsafe extern "C" fn(*mut DiscordActivityTimestamps, u64),

        // Optional current-user inspection symbols (missing symbols must never fail Lib::load).
        pub client_get_current_user_v2:
            Option<unsafe extern "C" fn(*mut DiscordClient, *mut DiscordUserHandle) -> bool>,
        pub user_handle_username:
            Option<unsafe extern "C" fn(*mut DiscordUserHandle, *mut DiscordString)>,
        pub user_handle_display_name:
            Option<unsafe extern "C" fn(*mut DiscordUserHandle, *mut DiscordString)>,
        pub user_handle_drop: Option<unsafe extern "C" fn(*mut DiscordUserHandle)>,

        pub result_fns: ResultFns,
    }

    // SAFETY: Discord Social SDK client is driven strictly from the UI thread in RustudioApp.
    unsafe impl Send for Lib {}

    unsafe fn sym<T>(handle: *mut c_void, name: &[u8]) -> Option<T> {
        let ptr = libc::dlsym(handle, name.as_ptr() as *const c_char);
        if ptr.is_null() {
            log::warn!(
                "discord_rpc: missing symbol {}",
                String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
            );
            None
        } else {
            Some(std::mem::transmute_copy(&ptr))
        }
    }

    impl Lib {
        pub fn load() -> Option<Self> {
            unsafe {
                let handle = libc::dlopen(
                    b"libdiscord_partner_sdk.so\0".as_ptr() as *const c_char,
                    libc::RTLD_NOW | libc::RTLD_GLOBAL,
                );
                if handle.is_null() {
                    log::info!("discord_rpc: libdiscord_partner_sdk.so not available");
                    return None;
                }
                let free = sym(handle, b"Discord_Free\0")?;
                let result_successful = sym(handle, b"Discord_ClientResult_Successful\0")?;
                let result_error = sym(handle, b"Discord_ClientResult_Error\0")?;
                let result_error_code = sym(handle, b"Discord_ClientResult_ErrorCode\0")?;
                Some(Self {
                    _handle: handle,
                    free,
                    run_callbacks: sym(handle, b"Discord_RunCallbacks\0")?,
                    client_init: sym(handle, b"Discord_Client_Init\0")?,
                    client_drop: sym(handle, b"Discord_Client_Drop\0")?,
                    client_set_app_id: sym(handle, b"Discord_Client_SetApplicationId\0")?,
                    client_add_log_callback: sym(handle, b"Discord_Client_AddLogCallback\0")?,
                    client_set_status_changed_callback: sym(
                        handle,
                        b"Discord_Client_SetStatusChangedCallback\0",
                    )?,
                    client_get_default_presence_scopes: sym(
                        handle,
                        b"Discord_Client_GetDefaultPresenceScopes\0",
                    )?,
                    client_create_auth_code_verifier: sym(
                        handle,
                        b"Discord_Client_CreateAuthorizationCodeVerifier\0",
                    )?,
                    client_authorize: sym(handle, b"Discord_Client_Authorize\0")?,
                    client_get_token: sym(handle, b"Discord_Client_GetToken\0")?,
                    client_refresh_token: sym(handle, b"Discord_Client_RefreshToken\0")?,
                    client_update_token: sym(handle, b"Discord_Client_UpdateToken\0")?,
                    client_connect: sym(handle, b"Discord_Client_Connect\0")?,
                    client_disconnect: sym(handle, b"Discord_Client_Disconnect\0")?,
                    client_get_status: sym(handle, b"Discord_Client_GetStatus\0")?,
                    client_update_rp: sym(handle, b"Discord_Client_UpdateRichPresence\0")?,
                    client_clear_rp: sym(handle, b"Discord_Client_ClearRichPresence\0")?,
                    auth_args_init: sym(handle, b"Discord_AuthorizationArgs_Init\0")?,
                    auth_args_drop: sym(handle, b"Discord_AuthorizationArgs_Drop\0")?,
                    auth_args_set_client_id: sym(
                        handle,
                        b"Discord_AuthorizationArgs_SetClientId\0",
                    )?,
                    auth_args_set_scopes: sym(handle, b"Discord_AuthorizationArgs_SetScopes\0")?,
                    auth_args_set_code_challenge: sym(
                        handle,
                        b"Discord_AuthorizationArgs_SetCodeChallenge\0",
                    )?,
                    verifier_drop: sym(handle, b"Discord_AuthorizationCodeVerifier_Drop\0")?,
                    verifier_challenge: sym(
                        handle,
                        b"Discord_AuthorizationCodeVerifier_Challenge\0",
                    )?,
                    verifier_verifier: sym(
                        handle,
                        b"Discord_AuthorizationCodeVerifier_Verifier\0",
                    )?,
                    challenge_drop: sym(handle, b"Discord_AuthorizationCodeChallenge_Drop\0")?,
                    activity_init: sym(handle, b"Discord_Activity_Init\0")?,
                    activity_drop: sym(handle, b"Discord_Activity_Drop\0")?,
                    activity_set_type: sym(handle, b"Discord_Activity_SetType\0")?,
                    activity_set_state: sym(handle, b"Discord_Activity_SetState\0")?,
                    activity_set_details: sym(handle, b"Discord_Activity_SetDetails\0")?,
                    activity_set_timestamps: sym(handle, b"Discord_Activity_SetTimestamps\0")?,
                    timestamps_init: sym(handle, b"Discord_ActivityTimestamps_Init\0")?,
                    timestamps_drop: sym(handle, b"Discord_ActivityTimestamps_Drop\0")?,
                    timestamps_set_start: sym(handle, b"Discord_ActivityTimestamps_SetStart\0")?,
                    client_get_current_user_v2: sym(handle, b"Discord_Client_GetCurrentUserV2\0"),
                    user_handle_username: sym(handle, b"Discord_UserHandle_Username\0"),
                    user_handle_display_name: sym(handle, b"Discord_UserHandle_DisplayName\0"),
                    user_handle_drop: sym(handle, b"Discord_UserHandle_Drop\0"),
                    result_fns: ResultFns {
                        free,
                        result_successful,
                        result_error,
                        result_error_code,
                    },
                })
            }
        }
    }

    pub fn clone_shared_raw(shared: &Arc<Mutex<SharedState>>) -> *mut c_void {
        Arc::into_raw(Arc::clone(shared)) as *mut c_void
    }

    pub unsafe extern "C" fn free_shared_arc(ptr: *mut c_void) {
        if !ptr.is_null() {
            let _ = Arc::from_raw(ptr as *const Mutex<SharedState>);
        }
    }

    unsafe fn with_shared<F: FnOnce(&mut SharedState)>(user_data: *mut c_void, f: F) {
        if user_data.is_null() {
            return;
        }
        let arc_ref = &*(user_data as *const Mutex<SharedState>);
        if let Ok(mut guard) = arc_ref.lock() {
            f(&mut guard);
        }
    }

    pub unsafe extern "C" fn on_log(
        message: DiscordString,
        severity: i32,
        _user_data: *mut c_void,
    ) {
        let msg = message.to_rust_string();
        let trimmed = msg.trim();
        if trimmed.is_empty() {
            return;
        }
        match severity {
            1 => log::debug!("discord_sdk: {trimmed}"),
            2 => log::info!("discord_sdk: {trimmed}"),
            3 => log::warn!("discord_sdk: {trimmed}"),
            4 => log::error!("discord_sdk: {trimmed}"),
            _ => log::debug!("discord_sdk({severity}): {trimmed}"),
        }
    }

    pub unsafe extern "C" fn on_status_changed(
        status: i32,
        error: i32,
        error_detail: i32,
        user_data: *mut c_void,
    ) {
        log::info!(
            "discord_rpc: status changed -> status={status} error={error} detail={error_detail}"
        );
        with_shared(user_data, |st| {
            st.sdk_status = status;
            if error != 0 {
                st.last_sdk_error = Some(format!("status error {error} (detail {error_detail})"));
            } else if status == super::STATUS_READY {
                st.last_sdk_error = None;
            }
        });
    }

    pub unsafe extern "C" fn on_authorize(
        result: *mut DiscordClientResult,
        code: DiscordString,
        redirect_uri: DiscordString,
        user_data: *mut c_void,
    ) {
        let code_s = code.to_rust_string();
        let redirect_s = redirect_uri.to_rust_string();
        with_shared(user_data, |st| {
            let Some(rf) = st.result_fns else {
                st.pending_auth = Some(Err("missing result fns".to_string()));
                return;
            };
            if !result.is_null() && (rf.result_successful)(result) {
                log::info!("discord_rpc: OAuth authorization succeeded, exchanging code");
                st.pending_auth = Some(Ok((code_s, redirect_s)));
            } else {
                let err = rf.format_error(result);
                log::warn!("discord_rpc: OAuth authorization failed: {err}");
                st.pending_auth = Some(Err(err));
            }
        });
    }

    pub unsafe extern "C" fn on_token_exchange(
        result: *mut DiscordClientResult,
        access_token: DiscordString,
        refresh_token: DiscordString,
        _token_type: i32,
        expires_in: i32,
        _scopes: DiscordString,
        user_data: *mut c_void,
    ) {
        let access_s = access_token.to_rust_string();
        let refresh_s = refresh_token.to_rust_string();
        with_shared(user_data, |st| {
            let Some(rf) = st.result_fns else {
                st.pending_token = Some(TokenExchangeOutcome::Err("missing result fns".to_string()));
                return;
            };
            if !result.is_null() && (rf.result_successful)(result) && !access_s.is_empty() {
                log::info!("discord_rpc: token exchange succeeded (expires_in={expires_in}s)");
                st.pending_token = Some(TokenExchangeOutcome::Ok {
                    access_token: access_s,
                    refresh_token: refresh_s,
                    expires_in,
                });
            } else {
                let err = rf.format_error(result);
                log::warn!("discord_rpc: token exchange failed: {err}");
                st.pending_token = Some(TokenExchangeOutcome::Err(err));
            }
        });
    }

    pub unsafe extern "C" fn on_update_token(
        result: *mut DiscordClientResult,
        user_data: *mut c_void,
    ) {
        with_shared(user_data, |st| {
            let Some(rf) = st.result_fns else {
                st.pending_update_token = Some(Err("missing result fns".to_string()));
                return;
            };
            if !result.is_null() && (rf.result_successful)(result) {
                log::info!("discord_rpc: UpdateToken succeeded");
                st.pending_update_token = Some(Ok(()));
            } else {
                let err = rf.format_error(result);
                log::warn!("discord_rpc: UpdateToken failed: {err}");
                st.pending_update_token = Some(Err(err));
            }
        });
    }

    pub unsafe extern "C" fn on_update_rp(
        result: *mut DiscordClientResult,
        user_data: *mut c_void,
    ) {
        with_shared(user_data, |st| {
            let Some(rf) = st.result_fns else {
                return;
            };
            if !result.is_null() && (rf.result_successful)(result) {
                log::debug!("discord_rpc: Rich Presence updated");
            } else {
                let err = rf.format_error(result);
                log::warn!("discord_rpc: UpdateRichPresence failed: {err}");
                st.rp_failed = true;
            }
        });
    }
}

pub struct DiscordRpc {
    #[cfg(target_os = "android")]
    lib: Option<ffi::Lib>,
    #[cfg(target_os = "android")]
    client: Option<ffi::DiscordClient>,
    #[cfg(target_os = "android")]
    load_attempted: bool,
    #[allow(dead_code)]
    shared: Arc<Mutex<SharedState>>,
    state: AuthState,
    connected_user: Option<String>,
    #[allow(dead_code)]
    user_queried: bool,
    #[allow(dead_code)]
    notified_connected: bool,
    auth_started_at: Option<Instant>,
    notices: VecDeque<(bool, String)>,
    #[allow(dead_code)]
    pending_code_verifier: Option<String>,
    #[allow(dead_code)]
    bootstrapped_tokens: bool,
    active: bool,
    last_details: String,
    last_state: String,
    last_poll: Instant,
    #[allow(dead_code)]
    last_rp_fail: Option<Instant>,
    #[allow(dead_code)]
    session_start_ms: u64,
}

impl Default for DiscordRpc {
    fn default() -> Self {
        let start_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            #[cfg(target_os = "android")]
            lib: None,
            #[cfg(target_os = "android")]
            client: None,
            #[cfg(target_os = "android")]
            load_attempted: false,
            shared: Arc::new(Mutex::new(SharedState::default())),
            state: AuthState::NotConnected,
            connected_user: None,
            user_queried: false,
            notified_connected: false,
            auth_started_at: None,
            notices: VecDeque::new(),
            pending_code_verifier: None,
            bootstrapped_tokens: false,
            active: false,
            last_details: String::new(),
            last_state: String::new(),
            last_poll: Instant::now(),
            last_rp_fail: None,
            session_start_ms: start_ms,
        }
    }
}

impl DiscordRpc {
    /// Human-readable status for Settings / UI (`"Connected as @username"`, `"Connected"`,
    /// `"Authorizing..."`, `"Connecting..."`, `"Not connected"`, or `"Error: ..."`).
    pub fn status_label(&self) -> String {
        if self.state == AuthState::Connected {
            if let Some(user) = self.connected_user.as_deref().filter(|s| !s.is_empty()) {
                return format!("Connected as {}", format_user_mention(user));
            }
        }
        self.state.label()
    }

    pub fn auth_state(&self) -> &AuthState {
        &self.state
    }

    pub fn is_connected(&self) -> bool {
        self.state == AuthState::Connected
    }

    /// Returns the connected Discord username (or `"Display Name (@username)"`) if known.
    pub fn connected_username(&self) -> Option<&str> {
        self.connected_user.as_deref()
    }

    /// Pops the next one-shot `(is_error, message)` status notice for toast/banner display.
    pub fn take_notice(&mut self) -> Option<(bool, String)> {
        self.notices.pop_front()
    }

    /// Returns `true` when authorization failed or was cancelled and no saved OAuth
    /// tokens remain, signaling the UI to toggle `discord_rpc_enabled` back off.
    pub fn auth_failed_without_tokens(&self) -> bool {
        if !matches!(self.state, AuthState::Error(_)) {
            return false;
        }
        let tokens = rustudio_core::rustudio_settings::discord_tokens();
        tokens.discord_access_token.is_empty() && tokens.discord_refresh_token.is_empty()
    }

    /// Fully signs out of Discord: clears persisted tokens and username, disconnects
    /// the SDK client, and resets local state to `NotConnected`.
    pub fn disconnect(&mut self) {
        rustudio_core::rustudio_settings::clear_discord_tokens();
        self.connected_user = None;
        self.clear();
    }

    fn push_notice(&mut self, is_error: bool, message: String) {
        self.notices.push_back((is_error, message));
    }

    fn fail_auth(&mut self, err: String) {
        self.auth_started_at = None;
        self.pending_code_verifier = None;
        self.state = AuthState::Error(err.clone());
        self.push_notice(true, format!("Discord connection failed: {err}"));
    }

    fn check_auth_timeout(&mut self) {
        if self.state == AuthState::Authorizing
            && self.auth_started_at.is_some_and(|t| t.elapsed() >= AUTH_TIMEOUT)
        {
            log::warn!("discord_rpc: authorization timed out after {}s", AUTH_TIMEOUT.as_secs());
            self.fail_auth("Authorization timed out or was cancelled".to_string());
        }
    }

    /// Starts the Discord Social SDK OAuth2 PKCE flow (Custom Tabs / Discord app).
    /// Callable from the "Connect Discord" modal button and Settings.
    pub fn begin_authorize(&mut self) {
        #[cfg(target_os = "android")]
        {
            if !self.ensure_initialized() {
                self.fail_auth("Discord SDK unavailable".to_string());
                return;
            }
            let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) else {
                return;
            };
            unsafe {
                let mut verifier = ffi::DiscordAuthorizationCodeVerifier {
                    opaque: std::ptr::null_mut(),
                };
                (lib.client_create_auth_code_verifier)(client, &mut verifier);

                let mut verifier_ds = ffi::DiscordString::empty();
                (lib.verifier_verifier)(&mut verifier, &mut verifier_ds);
                let verifier_str = verifier_ds.to_rust_string();
                if !verifier_ds.ptr.is_null() {
                    (lib.free)(verifier_ds.ptr as *mut std::ffi::c_void);
                }

                let mut challenge = ffi::DiscordAuthorizationCodeChallenge {
                    opaque: std::ptr::null_mut(),
                };
                (lib.verifier_challenge)(&mut verifier, &mut challenge);

                let mut scopes_ds = ffi::DiscordString::empty();
                (lib.client_get_default_presence_scopes)(&mut scopes_ds);
                let scopes_str = scopes_ds.to_rust_string();
                if !scopes_ds.ptr.is_null() {
                    (lib.free)(scopes_ds.ptr as *mut std::ffi::c_void);
                }

                let mut args = ffi::DiscordAuthorizationArgs {
                    opaque: std::ptr::null_mut(),
                };
                (lib.auth_args_init)(&mut args);
                (lib.auth_args_set_client_id)(&mut args, DISCORD_APP_ID);
                let mut scopes_bytes = scopes_str.into_bytes();
                (lib.auth_args_set_scopes)(&mut args, ffi::DiscordString::from_bytes(&mut scopes_bytes));
                (lib.auth_args_set_code_challenge)(&mut args, &mut challenge);

                self.pending_code_verifier = Some(verifier_str);
                self.bootstrapped_tokens = true;
                self.user_queried = false;
                self.notified_connected = false;
                self.auth_started_at = Some(Instant::now());
                self.state = AuthState::Authorizing;

                let ud = ffi::clone_shared_raw(&self.shared);
                (lib.client_authorize)(
                    client,
                    &mut args,
                    Some(ffi::on_authorize),
                    Some(ffi::free_shared_arc),
                    ud,
                );

                (lib.auth_args_drop)(&mut args);
                (lib.challenge_drop)(&mut challenge);
                (lib.verifier_drop)(&mut verifier);
            }
            log::info!("discord_rpc: launched OAuth2 PKCE authorization flow");
        }

        #[cfg(not(target_os = "android"))]
        {
            self.user_queried = false;
            self.notified_connected = false;
            self.auth_started_at = Some(Instant::now());
            self.state = AuthState::Authorizing;
        }
    }

    #[cfg(target_os = "android")]
    fn ensure_initialized(&mut self) -> bool {
        if !self.load_attempted {
            self.load_attempted = true;
            self.lib = ffi::Lib::load();
        }
        let Some(lib) = self.lib.as_ref() else {
            return false;
        };
        if self.client.is_none() {
            if let Ok(mut st) = self.shared.lock() {
                st.result_fns = Some(lib.result_fns);
            }
            let mut client = ffi::DiscordClient {
                opaque: std::ptr::null_mut(),
            };
            unsafe {
                (lib.client_init)(&mut client);
                (lib.client_set_app_id)(&mut client, DISCORD_APP_ID);
                (lib.client_add_log_callback)(
                    &mut client,
                    Some(ffi::on_log),
                    None,
                    std::ptr::null_mut(),
                    ffi::LOG_SEVERITY_INFO,
                );
                let ud = ffi::clone_shared_raw(&self.shared);
                (lib.client_set_status_changed_callback)(
                    &mut client,
                    Some(ffi::on_status_changed),
                    Some(ffi::free_shared_arc),
                    ud,
                );
            }
            self.client = Some(client);
            self.last_details.clear();
            self.last_state.clear();
            log::info!("discord_rpc: initialized client for app {DISCORD_APP_ID}");
        }
        true
    }

    #[cfg(target_os = "android")]
    fn call_update_token(&mut self, access_token: &str) {
        let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) else {
            return;
        };
        let mut bytes = access_token.as_bytes().to_vec();
        let ud = ffi::clone_shared_raw(&self.shared);
        self.state = AuthState::UpdatingToken;
        unsafe {
            (lib.client_update_token)(
                client,
                ffi::TOKEN_TYPE_BEARER,
                ffi::DiscordString::from_bytes(&mut bytes),
                Some(ffi::on_update_token),
                Some(ffi::free_shared_arc),
                ud,
            );
        }
    }

    #[cfg(target_os = "android")]
    fn call_refresh_token(&mut self, refresh_token: &str) {
        let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) else {
            return;
        };
        let mut bytes = refresh_token.as_bytes().to_vec();
        let ud = ffi::clone_shared_raw(&self.shared);
        self.state = AuthState::RefreshingToken;
        unsafe {
            (lib.client_refresh_token)(
                client,
                DISCORD_APP_ID,
                ffi::DiscordString::from_bytes(&mut bytes),
                Some(ffi::on_token_exchange),
                Some(ffi::free_shared_arc),
                ud,
            );
        }
    }

    #[cfg(target_os = "android")]
    fn query_current_user(&mut self) {
        self.user_queried = true;
        let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) else {
            return;
        };
        let (Some(get_user), Some(get_username)) =
            (lib.client_get_current_user_v2, lib.user_handle_username)
        else {
            return;
        };
        unsafe {
            let mut handle = ffi::DiscordUserHandle {
                opaque: std::ptr::null_mut(),
            };
            if !(get_user)(client, &mut handle) {
                return;
            }
            let mut uname_ds = ffi::DiscordString::empty();
            (get_username)(&mut handle, &mut uname_ds);
            let username = uname_ds.to_rust_string();
            if !uname_ds.ptr.is_null() {
                (lib.free)(uname_ds.ptr as *mut std::ffi::c_void);
            }

            let display_name = if let Some(get_display) = lib.user_handle_display_name {
                let mut dname_ds = ffi::DiscordString::empty();
                (get_display)(&mut handle, &mut dname_ds);
                let dn = dname_ds.to_rust_string();
                if !dname_ds.ptr.is_null() {
                    (lib.free)(dname_ds.ptr as *mut std::ffi::c_void);
                }
                dn
            } else {
                String::new()
            };

            if let Some(drop_fn) = lib.user_handle_drop {
                (drop_fn)(&mut handle);
            }

            if let Some(formatted) = format_connected_user(&username, &display_name) {
                log::info!(
                    "discord_rpc: connected as {}",
                    format_user_mention(&formatted)
                );
                rustudio_core::rustudio_settings::set_discord_username(&formatted);
                self.connected_user = Some(formatted);
            }
        }
    }

    /// Drives the OAuth2 PKCE + connection state machine, polls `Discord_RunCallbacks`,
    /// and pushes Rich Presence updates once `Discord_Client_GetStatus == 3 (Ready)`.
    pub fn tick(&mut self, enabled: bool, place_name: Option<&str>) {
        if !enabled {
            if self.active || self.state != AuthState::NotConnected {
                self.clear();
            }
            return;
        }

        let details = match place_name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => {
                let mut s = format!("Editing {name}");
                if s.len() > 120 {
                    s.truncate(120);
                }
                s
            }
            None => "Browsing Start Page".to_string(),
        };
        let state = "RustudioAndroid".to_string();

        #[cfg(target_os = "android")]
        {
            if !self.ensure_initialized() {
                return;
            }

            // On first enabled tick, restore persisted OAuth tokens if present.
            if !self.bootstrapped_tokens {
                self.bootstrapped_tokens = true;
                let tokens = rustudio_core::rustudio_settings::discord_tokens();
                if !tokens.discord_username.is_empty() && self.connected_user.is_none() {
                    self.connected_user = Some(tokens.discord_username.clone());
                }
                let now = unix_now_secs();
                if is_token_valid(&tokens.discord_access_token, tokens.discord_token_expires_at, now)
                {
                    log::info!("discord_rpc: using saved access token");
                    self.call_update_token(&tokens.discord_access_token);
                } else if !tokens.discord_refresh_token.is_empty() {
                    log::info!("discord_rpc: saved access token expired; refreshing");
                    self.call_refresh_token(&tokens.discord_refresh_token);
                }
            }

            // Poll Discord_RunCallbacks frequently during auth/connect, ~250ms when ready/idle.
            if self.last_poll.elapsed() >= self.state.poll_interval() {
                self.last_poll = Instant::now();
                if let Some(lib) = self.lib.as_ref() {
                    unsafe {
                        (lib.run_callbacks)();
                    }
                }
            }

            // Drain callback outcomes pushed by SDK callbacks.
            let (pending_auth, pending_token, pending_update, rp_failed, last_sdk_err) = {
                match self.shared.lock() {
                    Ok(mut st) => (
                        st.pending_auth.take(),
                        st.pending_token.take(),
                        st.pending_update_token.take(),
                        std::mem::take(&mut st.rp_failed),
                        st.last_sdk_error.clone(),
                    ),
                    Err(_) => (None, None, None, false, None),
                }
            };

            if let Some(auth_res) = pending_auth {
                self.auth_started_at = None;
                match auth_res {
                    Ok((code, redirect_uri)) => {
                        let verifier = self.pending_code_verifier.take().unwrap_or_default();
                        if let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut())
                        {
                            let mut code_b = code.into_bytes();
                            let mut ver_b = verifier.into_bytes();
                            let mut redir_b = redirect_uri.into_bytes();
                            let ud = ffi::clone_shared_raw(&self.shared);
                            self.state = AuthState::ExchangingToken;
                            unsafe {
                                (lib.client_get_token)(
                                    client,
                                    DISCORD_APP_ID,
                                    ffi::DiscordString::from_bytes(&mut code_b),
                                    ffi::DiscordString::from_bytes(&mut ver_b),
                                    ffi::DiscordString::from_bytes(&mut redir_b),
                                    Some(ffi::on_token_exchange),
                                    Some(ffi::free_shared_arc),
                                    ud,
                                );
                            }
                        }
                    }
                    Err(err) => {
                        self.fail_auth(err);
                    }
                }
            }

            self.check_auth_timeout();

            if let Some(token_res) = pending_token {
                match token_res {
                    TokenExchangeOutcome::Ok {
                        access_token,
                        refresh_token,
                        expires_in,
                    } => {
                        let expires_at = compute_expires_at(unix_now_secs(), expires_in);
                        rustudio_core::rustudio_settings::set_discord_tokens(
                            &access_token,
                            &refresh_token,
                            expires_at,
                        );
                        self.call_update_token(&access_token);
                    }
                    TokenExchangeOutcome::Err(err) => {
                        if self.state == AuthState::RefreshingToken {
                            rustudio_core::rustudio_settings::clear_discord_tokens();
                            self.connected_user = None;
                        }
                        self.fail_auth(err);
                    }
                }
            }

            if let Some(update_res) = pending_update {
                match update_res {
                    Ok(()) => {
                        if let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut())
                        {
                            self.state = AuthState::Connecting;
                            unsafe {
                                (lib.client_connect)(client);
                            }
                        }
                    }
                    Err(err) => {
                        self.fail_auth(err);
                    }
                }
            }

            if rp_failed {
                self.active = false;
                self.last_details.clear();
                self.last_state.clear();
                self.last_rp_fail = Some(Instant::now());
            }

            // Query authoritative SDK status.
            let sdk_status = if let (Some(lib), Some(client)) =
                (self.lib.as_ref(), self.client.as_mut())
            {
                unsafe { (lib.client_get_status)(client) }
            } else {
                STATUS_DISCONNECTED
            };

            if sdk_status == STATUS_READY {
                self.state = AuthState::Connected;
                self.auth_started_at = None;
                if !self.user_queried {
                    self.query_current_user();
                }
                if !self.notified_connected {
                    self.notified_connected = true;
                    let msg = match self.connected_user.as_deref().filter(|s| !s.is_empty()) {
                        Some(u) => format!("Connected to Discord as {}", format_user_mention(u)),
                        None => "Connected to Discord".to_string(),
                    };
                    self.push_notice(false, msg);
                }
            } else if matches!(sdk_status, STATUS_CONNECTING | STATUS_CONNECTED | STATUS_RECONNECTING | STATUS_HTTP_WAIT)
                && !matches!(self.state, AuthState::Authorizing | AuthState::ExchangingToken | AuthState::RefreshingToken | AuthState::UpdatingToken)
            {
                self.state = AuthState::Connecting;
            } else if sdk_status == STATUS_DISCONNECTED && self.state == AuthState::Connected {
                self.active = false;
                self.user_queried = false;
                self.notified_connected = false;
                match last_sdk_err {
                    Some(err) => self.fail_auth(err),
                    None => self.state = AuthState::NotConnected,
                }
            }

            // Only push Rich Presence once status == 3 (Ready) and outside any retry cooldown.
            let cooldown_ok = self
                .last_rp_fail
                .map_or(true, |t| t.elapsed() >= RP_RETRY_COOLDOWN);
            if sdk_status == STATUS_READY && cooldown_ok {
                if let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) {
                    if !self.active || self.last_details != details || self.last_state != state {
                        self.last_details = details.clone();
                        self.last_state = state.clone();
                        self.active = true;
                        unsafe {
                            let mut act = ffi::DiscordActivity {
                                opaque: std::ptr::null_mut(),
                            };
                            (lib.activity_init)(&mut act);
                            (lib.activity_set_type)(&mut act, ffi::ACTIVITY_TYPE_PLAYING);

                            let mut details_bytes = details.into_bytes();
                            let mut details_str = ffi::DiscordString::from_bytes(&mut details_bytes);
                            (lib.activity_set_details)(&mut act, &mut details_str);

                            let mut state_bytes = state.into_bytes();
                            let mut state_str = ffi::DiscordString::from_bytes(&mut state_bytes);
                            (lib.activity_set_state)(&mut act, &mut state_str);

                            let mut ts = ffi::DiscordActivityTimestamps {
                                opaque: std::ptr::null_mut(),
                            };
                            (lib.timestamps_init)(&mut ts);
                            (lib.timestamps_set_start)(&mut ts, self.session_start_ms);
                            (lib.activity_set_timestamps)(&mut act, &mut ts);
                            (lib.timestamps_drop)(&mut ts);

                            let ud = ffi::clone_shared_raw(&self.shared);
                            (lib.client_update_rp)(
                                client,
                                &mut act,
                                Some(ffi::on_update_rp),
                                Some(ffi::free_shared_arc),
                                ud,
                            );
                            (lib.activity_drop)(&mut act);
                        }
                    }
                }
            }
        }

        #[cfg(not(target_os = "android"))]
        {
            self.check_auth_timeout();
            if !self.active || self.last_details != details || self.last_state != state {
                self.last_details = details;
                self.last_state = state;
                self.active = true;
            }
            if self.last_poll.elapsed() >= self.state.poll_interval() {
                self.last_poll = Instant::now();
            }
        }
    }

    pub fn clear(&mut self) {
        self.active = false;
        self.last_details.clear();
        self.last_state.clear();
        self.bootstrapped_tokens = false;
        self.pending_code_verifier = None;
        self.user_queried = false;
        self.notified_connected = false;
        self.auth_started_at = None;
        self.state = AuthState::NotConnected;
        if let Ok(mut st) = self.shared.lock() {
            st.pending_auth = None;
            st.pending_token = None;
            st.pending_update_token = None;
            st.rp_failed = false;
            st.last_sdk_error = None;
        }
        #[cfg(target_os = "android")]
        if let (Some(lib), Some(client)) = (self.lib.as_ref(), self.client.as_mut()) {
            unsafe {
                (lib.client_clear_rp)(client);
                (lib.client_disconnect)(client);
                (lib.run_callbacks)();
            }
        }
    }
}

impl Drop for DiscordRpc {
    fn drop(&mut self) {
        #[cfg(target_os = "android")]
        if let (Some(lib), Some(mut client)) = (self.lib.as_ref(), self.client.take()) {
            unsafe {
                if self.active {
                    (lib.client_clear_rp)(&mut client);
                }
                (lib.client_disconnect)(&mut client);
                (lib.client_drop)(&mut client);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_expiry_validation() {
        let now = 1_700_000_000u64;
        // Empty token is never valid.
        assert!(!is_token_valid("", now + 3600, now));
        // Zero expiry is treated as expired.
        assert!(!is_token_valid("tok", 0, now));
        // Within safety margin (<= 60s remaining) is treated as expired.
        assert!(!is_token_valid("tok", now + TOKEN_EXPIRY_MARGIN_SECS, now));
        assert!(!is_token_valid("tok", now + 10, now));
        // Beyond safety margin is valid.
        assert!(is_token_valid("tok", now + TOKEN_EXPIRY_MARGIN_SECS + 1, now));
        assert!(is_token_valid("tok", now + 604_800, now));
    }

    #[test]
    fn compute_expires_at_handles_edge_cases() {
        assert_eq!(compute_expires_at(1_000, 0), 0);
        assert_eq!(compute_expires_at(1_000, -5), 0);
        assert_eq!(compute_expires_at(1_000, 3600), 4_600);
    }

    #[test]
    fn status_labels_and_poll_intervals() {
        assert_eq!(AuthState::NotConnected.label(), "Not connected");
        assert_eq!(AuthState::Authorizing.label(), "Authorizing...");
        assert_eq!(AuthState::ExchangingToken.label(), "Authorizing...");
        assert_eq!(AuthState::RefreshingToken.label(), "Connecting...");
        assert_eq!(AuthState::UpdatingToken.label(), "Connecting...");
        assert_eq!(AuthState::Connecting.label(), "Connecting...");
        assert_eq!(AuthState::Connected.label(), "Connected");
        assert_eq!(AuthState::Error("denied".into()).label(), "Error: denied");

        assert_eq!(AuthState::Authorizing.poll_interval(), CALLBACK_POLL_ACTIVE);
        assert_eq!(AuthState::Connecting.poll_interval(), CALLBACK_POLL_ACTIVE);
        assert_eq!(AuthState::Connected.poll_interval(), CALLBACK_POLL_IDLE);
        assert_eq!(AuthState::NotConnected.poll_interval(), CALLBACK_POLL_IDLE);
    }

    #[test]
    fn default_state_and_clear_reset() {
        let mut rpc = DiscordRpc::default();
        assert_eq!(rpc.status_label(), "Not connected");
        assert!(!rpc.is_connected());

        rpc.begin_authorize();
        assert_eq!(rpc.status_label(), "Authorizing...");

        rpc.clear();
        assert_eq!(rpc.status_label(), "Not connected");
        assert!(!rpc.active);
    }

    #[test]
    fn format_connected_user_and_status_label() {
        assert_eq!(format_connected_user("", ""), None);
        assert_eq!(format_connected_user("alice", ""), Some("alice".to_string()));
        assert_eq!(format_connected_user("@alice", "Alice"), Some("alice".to_string()));
        assert_eq!(
            format_connected_user("alice", "Alice Dev"),
            Some("Alice Dev (@alice)".to_string())
        );
        assert_eq!(format_connected_user("", "Alice Dev"), Some("Alice Dev".to_string()));

        let mut rpc = DiscordRpc::default();
        rpc.state = AuthState::Connected;
        assert_eq!(rpc.status_label(), "Connected");
        assert_eq!(rpc.connected_username(), None);

        rpc.connected_user = Some("alice".to_string());
        assert_eq!(rpc.connected_username(), Some("alice"));
        assert_eq!(rpc.status_label(), "Connected as @alice");

        rpc.connected_user = Some("Alice Dev (@alice)".to_string());
        assert_eq!(rpc.status_label(), "Connected as Alice Dev (@alice)");
    }

    #[test]
    fn auth_timeout_emits_error_notice_and_flags_missing_tokens() {
        rustudio_core::rustudio_settings::clear_discord_tokens();

        let mut rpc = DiscordRpc::default();
        rpc.begin_authorize();
        assert_eq!(rpc.state, AuthState::Authorizing);
        assert!(rpc.take_notice().is_none());
        assert!(!rpc.auth_failed_without_tokens());

        // Simulate elapsed time past AUTH_TIMEOUT.
        rpc.auth_started_at = Some(Instant::now() - AUTH_TIMEOUT - Duration::from_secs(1));
        rpc.tick(true, Some("TestPlace"));

        assert_eq!(
            rpc.state,
            AuthState::Error("Authorization timed out or was cancelled".to_string())
        );
        assert!(rpc.auth_failed_without_tokens());
        assert_eq!(
            rpc.take_notice(),
            Some((
                true,
                "Discord connection failed: Authorization timed out or was cancelled".to_string()
            ))
        );
        // Notice queue is one-shot.
        assert!(rpc.take_notice().is_none());

        // If tokens exist, auth_failed_without_tokens returns false.
        rustudio_core::rustudio_settings::set_discord_tokens("acc", "ref", 9_999_999_999);
        assert!(!rpc.auth_failed_without_tokens());
        rustudio_core::rustudio_settings::clear_discord_tokens();
    }

    #[test]
    fn disconnect_clears_tokens_username_and_resets_state() {
        rustudio_core::rustudio_settings::set_discord_tokens("acc", "ref", 9_999_999_999);
        rustudio_core::rustudio_settings::set_discord_username("alice");

        let mut rpc = DiscordRpc::default();
        rpc.state = AuthState::Connected;
        rpc.connected_user = Some("alice".to_string());
        rpc.active = true;

        rpc.disconnect();

        assert_eq!(rpc.state, AuthState::NotConnected);
        assert_eq!(rpc.connected_username(), None);
        assert_eq!(rpc.status_label(), "Not connected");
        assert!(!rpc.active);
        assert_eq!(
            rustudio_core::rustudio_settings::discord_tokens(),
            rustudio_core::rustudio_settings::DiscordTokens::default()
        );
    }
}
