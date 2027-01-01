//! Pure-Rust per-case loopback communication approval and policy validator for
//! pinned Dream cram execution (root ADR 0462).
//!
//! Static policy validation grants no authority to execute upstream code or to
//! bypass Linux guest network namespace isolation. Live guest enforcement
//! (SELinux/netns/cgroup/socket filtering and PID-namespace ownership probes)
//! remains a separate trusted-supervisor responsibility and is not implemented
//! on macOS hosts.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

/// Pinned Dream upstream commit (root ADR 0357 / ADR 0461 / ADR 0462).
pub const DREAM_REVISION: &str = "e701552727dfb7952cbfffae891ea1ad94726afc";

/// Port derivation constants from `test/cram/common.sh:2`: `10000 + $$ % 20000`.
pub const DREAM_PORT_BASE: u32 = 10_000;
pub const DREAM_PORT_MODULUS: u32 = 20_000;

/// Expected counts in the full pinned Dream cram suite (root ADR 0462).
pub const EXPECTED_TOTAL_CASES: usize = 31;
pub const EXPECTED_HTTP_CASES: usize = 29;
pub const EXPECTED_HTTPS_HTTP2_CASES: usize = 1;
pub const EXPECTED_WEBSOCKET_CASES: usize = 1;

const PROXY_ENV_KEYS: [&str; 4] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

/// Protocol profile for a verified Dream cram case.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum CaseProfile {
    Http,
    HttpsHttp2,
    HttpWebSocket,
}

/// Verified case entry supplied by static ADR 0461 metadata discovery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedCase {
    pub relative_path: String,
    pub profile: CaseProfile,
}

/// Verified case list pinned to `DREAM_REVISION`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedCaseList {
    revision: String,
    cases: BTreeMap<String, CaseProfile>,
}

impl VerifiedCaseList {
    pub fn new(revision: impl Into<String>, entries: Vec<VerifiedCase>) -> Result<Self, PolicyError> {
        let revision = revision.into();
        if revision != DREAM_REVISION {
            return Err(PolicyError::RevisionMismatch {
                expected: DREAM_REVISION.into(),
                actual: revision,
            });
        }
        if entries.is_empty() {
            return Err(PolicyError::InvalidCaseList("case list must not be empty".into()));
        }
        let mut cases = BTreeMap::new();
        for entry in entries {
            if !is_valid_case_relative_path(&entry.relative_path) {
                return Err(PolicyError::InvalidCasePath(entry.relative_path));
            }
            if cases.insert(entry.relative_path.clone(), entry.profile).is_some() {
                return Err(PolicyError::InvalidCaseList(format!(
                    "duplicate case path: {}",
                    entry.relative_path
                )));
            }
        }
        Ok(Self { revision, cases })
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn profile_for(&self, relative_path: &str) -> Option<CaseProfile> {
        self.cases.get(relative_path).copied()
    }

    /// Checks the pinned 31-case breakdown (29 HTTP, 1 HTTPS/HTTP2, 1 WebSocket).
    pub fn validate_full_suite_counts(&self) -> Result<(), PolicyError> {
        let (mut http, mut https_http2, mut websocket) = (0usize, 0usize, 0usize);
        for profile in self.cases.values() {
            match profile {
                CaseProfile::Http => http += 1,
                CaseProfile::HttpsHttp2 => https_http2 += 1,
                CaseProfile::HttpWebSocket => websocket += 1,
            }
        }
        if self.cases.len() == EXPECTED_TOTAL_CASES
            && http == EXPECTED_HTTP_CASES
            && https_http2 == EXPECTED_HTTPS_HTTP2_CASES
            && websocket == EXPECTED_WEBSOCKET_CASES
        {
            Ok(())
        } else {
            Err(PolicyError::InvalidCaseList(format!(
                "expected {EXPECTED_TOTAL_CASES} cases ({EXPECTED_HTTP_CASES} HTTP, \
                 {EXPECTED_HTTPS_HTTP2_CASES} HTTPS/HTTP2, {EXPECTED_WEBSOCKET_CASES} WebSocket), \
                 got {} ({http} HTTP, {https_http2} HTTPS/HTTP2, {websocket} WebSocket)",
                self.cases.len()
            )))
        }
    }
}

/// Source of the cram shell PID / ownership assertion.
/// Only `KernelVerified` is accepted; caller-supplied hints are always rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnershipProvenance {
    KernelVerified,
    CallerEnv,
    CallerSocketRequest,
    LogPid,
    ReusedPid,
}

/// Shell process binding established by the trusted supervisor before case code runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ShellOwnership {
    pub attempt_id: String,
    pub shell_invocation_id: String,
    pub net_ns_id: String,
    pub pid_ns_id: String,
    pub shell_pid_in_ns: u32,
    /// Monotonic kernel birth/start identifier distinguishing reused PIDs.
    pub shell_start_token: u64,
    pub provenance: OwnershipProvenance,
}

impl ShellOwnership {
    fn validate(&self, expected_attempt_id: &str) -> Result<(), PolicyError> {
        if self.provenance != OwnershipProvenance::KernelVerified {
            return Err(PolicyError::UnverifiedOwnership(format!(
                "provenance {:?} is not kernel-verified",
                self.provenance
            )));
        }
        if self.attempt_id.is_empty()
            || self.shell_invocation_id.is_empty()
            || self.net_ns_id.is_empty()
            || self.pid_ns_id.is_empty()
        {
            return Err(PolicyError::UnverifiedOwnership(
                "attempt, invocation, net_ns, and pid_ns identifiers must be non-empty".into(),
            ));
        }
        if self.attempt_id != expected_attempt_id {
            return Err(PolicyError::CrossAttempt {
                expected: expected_attempt_id.into(),
                actual: self.attempt_id.clone(),
            });
        }
        if self.shell_pid_in_ns == 0 || self.shell_start_token == 0 {
            return Err(PolicyError::UnverifiedOwnership(
                "shell_pid_in_ns and shell_start_token must be positive".into(),
            ));
        }
        Ok(())
    }

    fn matches_observed(&self, observed: &Self) -> Result<(), PolicyError> {
        if observed.provenance != OwnershipProvenance::KernelVerified {
            return Err(PolicyError::UnverifiedOwnership(format!(
                "observed provenance {:?} is not kernel-verified",
                observed.provenance
            )));
        }
        if observed.attempt_id != self.attempt_id {
            return Err(PolicyError::CrossAttempt {
                expected: self.attempt_id.clone(),
                actual: observed.attempt_id.clone(),
            });
        }
        if observed.net_ns_id != self.net_ns_id || observed.pid_ns_id != self.pid_ns_id {
            return Err(PolicyError::NamespaceMismatch);
        }
        if observed.shell_invocation_id != self.shell_invocation_id
            || observed.shell_pid_in_ns != self.shell_pid_in_ns
        {
            return Err(PolicyError::UnverifiedOwnership(
                "observed shell identity does not match approved shell".into(),
            ));
        }
        if observed.shell_start_token != self.shell_start_token {
            return Err(PolicyError::ReusedPid {
                pid: observed.shell_pid_in_ns,
            });
        }
        Ok(())
    }
}

/// Approved address family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressFamily {
    Ipv4,
    Ipv6,
}

impl AddressFamily {
    fn of_ip(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(_) => Self::Ipv4,
            IpAddr::V6(_) => Self::Ipv6,
        }
    }
}

/// Single numeric TCP loopback endpoint pinned for one case attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoopbackEndpoint {
    pub address: IpAddr,
    pub port: u16,
    pub family: AddressFamily,
}

impl LoopbackEndpoint {
    fn validate(&self, expected_port: u16) -> Result<(), PolicyError> {
        if self.address.is_unspecified() {
            return Err(PolicyError::WildcardAddress(self.address));
        }
        if !self.address.is_loopback() {
            return Err(PolicyError::NonLoopbackAddress(self.address));
        }
        if AddressFamily::of_ip(self.address) != self.family {
            return Err(PolicyError::AddressFamilyMismatch {
                expected: self.family,
                actual: AddressFamily::of_ip(self.address),
            });
        }
        if self.port != expected_port {
            return Err(PolicyError::PortMismatch {
                expected: expected_port,
                actual: self.port,
            });
        }
        Ok(())
    }
}

/// Pinned local resolver configuration verified for the guest environment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolverPin {
    pub digest_sha256: String,
    pub observed_digest_sha256: String,
    /// Ordered addresses returned by `getaddrinfo("localhost")` in the guest.
    pub localhost_entries: Vec<IpAddr>,
    pub external_dns_disabled: bool,
}

impl ResolverPin {
    fn validate(&self, endpoint: &LoopbackEndpoint) -> Result<(), PolicyError> {
        if !is_sha256_hex(&self.digest_sha256) || !is_sha256_hex(&self.observed_digest_sha256) {
            return Err(PolicyError::InvalidResolverPin(
                "resolver digest must be 64 lowercase hex characters".into(),
            ));
        }
        if self.digest_sha256 != self.observed_digest_sha256 {
            return Err(PolicyError::InvalidResolverPin(
                "observed resolver digest does not match pinned digest".into(),
            ));
        }
        if !self.external_dns_disabled {
            return Err(PolicyError::InvalidResolverPin(
                "external DNS must be disabled".into(),
            ));
        }
        let Some(&head) = self.localhost_entries.first() else {
            return Err(PolicyError::InvalidResolverPin(
                "localhost entries must not be empty".into(),
            ));
        };
        if self.localhost_entries.iter().any(|ip| !ip.is_loopback()) {
            return Err(PolicyError::InvalidResolverPin(
                "all localhost entries must be numeric loopback addresses".into(),
            ));
        }
        if head != endpoint.address || AddressFamily::of_ip(head) != endpoint.family {
            return Err(PolicyError::InvalidResolverPin(
                "approved endpoint must match the first verified localhost address and family".into(),
            ));
        }
        Ok(())
    }
}

/// Process role within a Dream cram case attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessRole {
    Shell,
    ExampleServer,
    CurlClient,
    NodeWebSocketClient,
    UnauthorizedChild,
}

/// Pre-approved child invocation bound to the same attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthorizedInvocation {
    pub invocation_id: String,
    pub attempt_id: String,
    pub role: ProcessRole,
    pub binary_sha256: String,
}

/// Client hygiene checks preventing host configuration or proxy inheritance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClientHygiene {
    pub inherits_host_config: bool,
    pub inherits_proxy_env: bool,
    pub env_keys: Vec<String>,
    pub https_trust_pinned: bool,
    pub tls_negative_control_preserved: bool,
    pub http2_control_preserved: bool,
}

impl ClientHygiene {
    fn validate(&self, profile: CaseProfile) -> Result<(), PolicyError> {
        if self.inherits_host_config {
            return Err(PolicyError::ClientHygieneViolation(
                "host client configuration inheritance is forbidden".into(),
            ));
        }
        if self.inherits_proxy_env {
            return Err(PolicyError::ClientHygieneViolation(
                "host proxy environment inheritance is forbidden".into(),
            ));
        }
        if let Some(bad_key) = self.env_keys.iter().find(|key| {
            let upper = key.to_ascii_uppercase();
            PROXY_ENV_KEYS.contains(&upper.as_str())
        }) {
            return Err(PolicyError::ClientHygieneViolation(format!(
                "forbidden proxy environment variable: {bad_key}"
            )));
        }
        if profile == CaseProfile::HttpsHttp2
            && (!self.https_trust_pinned
                || !self.tls_negative_control_preserved
                || !self.http2_control_preserved)
        {
            return Err(PolicyError::ClientHygieneViolation(
                "HTTPS/HTTP2 case requires pinned trust input and preserved negative/HTTP2 controls"
                    .into(),
            ));
        }
        Ok(())
    }
}

/// Verified enforcement capabilities of the target Linux guest supervisor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuestEnforcement {
    pub isolated_net_ns: bool,
    pub no_external_or_host_route: bool,
    pub kernel_pid_ownership_verified: bool,
    pub resolver_pin_verified: bool,
    pub socket_filter_enforced: bool,
    pub fd_handoff_enforced: bool,
    pub reclamation_probe_available: bool,
}

impl GuestEnforcement {
    /// Honest capability report for hosts (such as macOS) without verified
    /// Linux guest network namespace enforcement.
    pub const fn macos_host_unverified() -> Self {
        Self {
            isolated_net_ns: false,
            no_external_or_host_route: false,
            kernel_pid_ownership_verified: false,
            resolver_pin_verified: false,
            socket_filter_enforced: false,
            fd_handoff_enforced: false,
            reclamation_probe_available: false,
        }
    }

    fn validate(&self) -> Result<(), PolicyError> {
        let missing = [
            (!self.isolated_net_ns, "isolated_net_ns"),
            (!self.no_external_or_host_route, "no_external_or_host_route"),
            (!self.kernel_pid_ownership_verified, "kernel_pid_ownership_verified"),
            (!self.resolver_pin_verified, "resolver_pin_verified"),
            (!self.socket_filter_enforced, "socket_filter_enforced"),
            (!self.fd_handoff_enforced, "fd_handoff_enforced"),
            (!self.reclamation_probe_available, "reclamation_probe_available"),
        ]
        .into_iter()
        .filter_map(|(is_missing, name)| is_missing.then_some(name))
        .collect::<Vec<_>>();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(PolicyError::EnforcementUnavailable(missing.join(", ")))
        }
    }
}

/// Execution phase within the upstream build/test pipeline.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionPhase {
    MetadataParse,
    DependencyBuild,
    Compile,
    CramCaseExecution,
}

/// Transport protocol for a socket operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransportProtocol {
    Tcp,
    Udp,
    Dns,
}

/// Runtime network or socket-handoff event observed by the trusted supervisor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SocketOperation {
    Bind {
        address: IpAddr,
        port: u16,
        family: AddressFamily,
        protocol: TransportProtocol,
    },
    Listen {
        address: IpAddr,
        port: u16,
        family: AddressFamily,
        protocol: TransportProtocol,
    },
    Connect {
        address: IpAddr,
        port: u16,
        family: AddressFamily,
        protocol: TransportProtocol,
    },
    SendDnsQuery {
        destination: IpAddr,
    },
    PassSocketFd {
        target_invocation_id: String,
    },
}

/// Observed event submitted to the sealed session policy guard.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuntimeEvent {
    pub phase: ExecutionPhase,
    pub observed_shell: ShellOwnership,
    pub invocation_id: String,
    pub observed_epoch_ms: u64,
    pub operation: SocketOperation,
}

/// Candidate per-case loopback communication approval prior to validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaseApprovalRequest {
    pub revision: String,
    pub case_relative_path: String,
    pub case_profile: CaseProfile,
    pub attempt_id: String,
    pub shell: ShellOwnership,
    pub authorized_invocations: Vec<AuthorizedInvocation>,
    pub resolver: ResolverPin,
    pub endpoint: LoopbackEndpoint,
    pub client_hygiene: ClientHygiene,
    pub guest_enforcement: GuestEnforcement,
    pub issued_at_epoch_ms: u64,
    pub deadline_epoch_ms: u64,
}

/// Sealed, immutable session approval produced only when all I1–I3 checks pass.
///
/// No method exists to widen the endpoint, port, family, phase, or invocation
/// set after admission; runtime violations are recorded monotonically and
/// block output promotion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovedCaseSession {
    revision: String,
    case_relative_path: String,
    case_profile: CaseProfile,
    shell: ShellOwnership,
    invocations: BTreeMap<String, ProcessRole>,
    resolver_digest_sha256: String,
    endpoint: LoopbackEndpoint,
    deadline_epoch_ms: u64,
    denied_events: Vec<String>,
}

/// Audit snapshot for one attempt (root ADR 0462).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttemptAuditRecord {
    pub case_relative_path: String,
    pub attempt_id: String,
    pub shell_invocation_id: String,
    pub approved_invocations: BTreeSet<String>,
    pub endpoint: LoopbackEndpoint,
    pub resolver_digest_sha256: String,
    pub denied_events: Vec<String>,
    pub promotion_decision: ComparisonDecision,
}

/// Termination path for a case attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompletionOutcome {
    NormalExit { exit_code: i32 },
    TimedOut,
    Cancelled,
    Violation,
}

/// Kernel/supervisor evidence of post-run reclamation (I4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReclamationEvidence {
    pub attempt_id: String,
    pub net_ns_id: String,
    pub children_reaped: bool,
    pub sockets_closed: bool,
    pub net_ns_destroyed: bool,
}

/// Outcome of the I4 comparison promotion gate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComparisonDecision {
    Promote,
    Discard { reason: String },
}

/// Policy rejection error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PolicyError {
    RevisionMismatch { expected: String, actual: String },
    InvalidCaseList(String),
    InvalidCasePath(String),
    UnverifiedCase(String),
    CaseProfileMismatch { expected: CaseProfile, actual: CaseProfile },
    UnverifiedOwnership(String),
    CrossAttempt { expected: String, actual: String },
    NamespaceMismatch,
    ReusedPid { pid: u32 },
    InvalidPid(u32),
    WildcardAddress(IpAddr),
    NonLoopbackAddress(IpAddr),
    AddressFamilyMismatch { expected: AddressFamily, actual: AddressFamily },
    PortMismatch { expected: u16, actual: u16 },
    ProtocolDenied(TransportProtocol),
    DnsDenied,
    PhaseDenied(ExecutionPhase),
    UnauthorizedInvocation(String),
    RoleOperationDenied { role: ProcessRole, operation: &'static str },
    FdHandoffDenied(String),
    InvalidResolverPin(String),
    ClientHygieneViolation(String),
    EnforcementUnavailable(String),
    InvalidDeadline,
    DeadlineExpired,
}

/// Computes the exact Dream cram port from a kernel-verified shell PID inside
/// the shell's PID namespace: `10000 + (shell_pid_in_ns % 20000)`.
pub fn derive_dream_port(shell_pid_in_ns: u32) -> Result<u16, PolicyError> {
    if shell_pid_in_ns == 0 {
        return Err(PolicyError::InvalidPid(0));
    }
    let port = DREAM_PORT_BASE + (shell_pid_in_ns % DREAM_PORT_MODULUS);
    u16::try_from(port).map_err(|_| PolicyError::InvalidPid(shell_pid_in_ns))
}

/// Validates a pre-launch request against I1–I3 and returns a sealed session.
pub fn admit_case_session(
    case_list: &VerifiedCaseList,
    request: CaseApprovalRequest,
) -> Result<ApprovedCaseSession, PolicyError> {
    if request.revision != DREAM_REVISION || case_list.revision() != DREAM_REVISION {
        return Err(PolicyError::RevisionMismatch {
            expected: DREAM_REVISION.into(),
            actual: request.revision,
        });
    }
    let Some(expected_profile) = case_list.profile_for(&request.case_relative_path) else {
        return Err(PolicyError::UnverifiedCase(request.case_relative_path));
    };
    if expected_profile != request.case_profile {
        return Err(PolicyError::CaseProfileMismatch {
            expected: expected_profile,
            actual: request.case_profile,
        });
    }
    if request.deadline_epoch_ms <= request.issued_at_epoch_ms {
        return Err(PolicyError::InvalidDeadline);
    }
    request.guest_enforcement.validate()?;
    request.shell.validate(&request.attempt_id)?;
    let expected_port = derive_dream_port(request.shell.shell_pid_in_ns)?;
    request.endpoint.validate(expected_port)?;
    request.resolver.validate(&request.endpoint)?;
    request.client_hygiene.validate(request.case_profile)?;

    let invocations = validate_invocations(
        &request.attempt_id,
        request.case_profile,
        &request.authorized_invocations,
    )?;

    Ok(ApprovedCaseSession {
        revision: request.revision,
        case_relative_path: request.case_relative_path,
        case_profile: request.case_profile,
        shell: request.shell,
        invocations,
        resolver_digest_sha256: request.resolver.digest_sha256,
        endpoint: request.endpoint,
        deadline_epoch_ms: request.deadline_epoch_ms,
        denied_events: Vec::new(),
    })
}

fn validate_invocations(
    attempt_id: &str,
    profile: CaseProfile,
    entries: &[AuthorizedInvocation],
) -> Result<BTreeMap<String, ProcessRole>, PolicyError> {
    let mut map = BTreeMap::new();
    let mut server_count = 0usize;
    let mut curl_count = 0usize;
    let mut node_count = 0usize;

    for inv in entries {
        if inv.attempt_id != attempt_id {
            return Err(PolicyError::CrossAttempt {
                expected: attempt_id.into(),
                actual: inv.attempt_id.clone(),
            });
        }
        if inv.invocation_id.is_empty() || !is_sha256_hex(&inv.binary_sha256) {
            return Err(PolicyError::UnauthorizedInvocation(format!(
                "invalid invocation id or binary digest for {:?}",
                inv.role
            )));
        }
        match inv.role {
            ProcessRole::ExampleServer => server_count += 1,
            ProcessRole::CurlClient => curl_count += 1,
            ProcessRole::NodeWebSocketClient => {
                if profile != CaseProfile::HttpWebSocket {
                    return Err(PolicyError::UnauthorizedInvocation(
                        "node WebSocket client is only permitted for HttpWebSocket cases".into(),
                    ));
                }
                node_count += 1;
            }
            ProcessRole::Shell => {}
            ProcessRole::UnauthorizedChild => {
                return Err(PolicyError::UnauthorizedInvocation(inv.invocation_id.clone()));
            }
        }
        if map.insert(inv.invocation_id.clone(), inv.role).is_some() {
            return Err(PolicyError::UnauthorizedInvocation(format!(
                "duplicate invocation id: {}",
                inv.invocation_id
            )));
        }
    }

    if server_count != 1 {
        return Err(PolicyError::UnauthorizedInvocation(format!(
            "expected exactly 1 approved example server, found {server_count}"
        )));
    }
    if curl_count == 0 {
        return Err(PolicyError::UnauthorizedInvocation(
            "at least 1 approved curl invocation is required".into(),
        ));
    }
    if profile == CaseProfile::HttpWebSocket && node_count == 0 {
        return Err(PolicyError::UnauthorizedInvocation(
            "HttpWebSocket case requires an approved node WebSocket client".into(),
        ));
    }
    Ok(map)
}

impl ApprovedCaseSession {
    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn endpoint(&self) -> LoopbackEndpoint {
        self.endpoint
    }

    pub fn attempt_id(&self) -> &str {
        &self.shell.attempt_id
    }

    pub fn denied_events(&self) -> &[String] {
        &self.denied_events
    }

    /// Evaluates a runtime network or socket-handoff event without ever
    /// widening approvals. Denied events are recorded monotonically and cause
    /// final output comparison promotion to be discarded.
    pub fn check_event(&mut self, event: &RuntimeEvent) -> Result<(), PolicyError> {
        let result = self.evaluate_event(event);
        if let Err(ref err) = result {
            self.denied_events.push(format!("{err:?}"));
        }
        result
    }

    fn evaluate_event(&self, event: &RuntimeEvent) -> Result<(), PolicyError> {
        if event.phase != ExecutionPhase::CramCaseExecution {
            return Err(PolicyError::PhaseDenied(event.phase));
        }
        if event.observed_epoch_ms > self.deadline_epoch_ms {
            return Err(PolicyError::DeadlineExpired);
        }
        self.shell.matches_observed(&event.observed_shell)?;

        let Some(&role) = self.invocations.get(&event.invocation_id) else {
            return Err(PolicyError::UnauthorizedInvocation(event.invocation_id.clone()));
        };

        match &event.operation {
            SocketOperation::SendDnsQuery { .. } => Err(PolicyError::DnsDenied),
            SocketOperation::PassSocketFd { target_invocation_id } => {
                if !self.invocations.contains_key(target_invocation_id) {
                    Err(PolicyError::FdHandoffDenied(target_invocation_id.clone()))
                } else {
                    Ok(())
                }
            }
            SocketOperation::Bind { address, port, family, protocol } => {
                self.check_tcp_endpoint(*address, *port, *family, *protocol)?;
                if role == ProcessRole::ExampleServer {
                    Ok(())
                } else {
                    Err(PolicyError::RoleOperationDenied { role, operation: "bind" })
                }
            }
            SocketOperation::Listen { address, port, family, protocol } => {
                self.check_tcp_endpoint(*address, *port, *family, *protocol)?;
                if role == ProcessRole::ExampleServer {
                    Ok(())
                } else {
                    Err(PolicyError::RoleOperationDenied { role, operation: "listen" })
                }
            }
            SocketOperation::Connect { address, port, family, protocol } => {
                self.check_tcp_endpoint(*address, *port, *family, *protocol)?;
                match role {
                    ProcessRole::CurlClient => Ok(()),
                    ProcessRole::NodeWebSocketClient
                        if self.case_profile == CaseProfile::HttpWebSocket =>
                    {
                        Ok(())
                    }
                    _ => Err(PolicyError::RoleOperationDenied { role, operation: "connect" }),
                }
            }
        }
    }

    fn check_tcp_endpoint(
        &self,
        address: IpAddr,
        port: u16,
        family: AddressFamily,
        protocol: TransportProtocol,
    ) -> Result<(), PolicyError> {
        if protocol != TransportProtocol::Tcp {
            return Err(PolicyError::ProtocolDenied(protocol));
        }
        if address.is_unspecified() {
            return Err(PolicyError::WildcardAddress(address));
        }
        if !address.is_loopback() {
            return Err(PolicyError::NonLoopbackAddress(address));
        }
        if family != self.endpoint.family || AddressFamily::of_ip(address) != self.endpoint.family {
            return Err(PolicyError::AddressFamilyMismatch {
                expected: self.endpoint.family,
                actual: AddressFamily::of_ip(address),
            });
        }
        if address != self.endpoint.address {
            return Err(PolicyError::NonLoopbackAddress(address));
        }
        if port != self.endpoint.port {
            return Err(PolicyError::PortMismatch {
                expected: self.endpoint.port,
                actual: port,
            });
        }
        Ok(())
    }

    /// Evaluates the I4 gate: output is promoted for comparison only on normal
    /// exit, zero policy violations, and verified reclamation of children,
    /// sockets, and the attempt's own network namespace.
    pub fn decide_promotion(
        &self,
        outcome: CompletionOutcome,
        reclamation: &ReclamationEvidence,
    ) -> ComparisonDecision {
        let discard = |reason: String| ComparisonDecision::Discard { reason };
        if !matches!(outcome, CompletionOutcome::NormalExit { .. }) {
            return discard(format!("non-normal completion outcome: {outcome:?}"));
        }
        if !self.denied_events.is_empty() {
            return discard(format!(
                "attempt recorded {} policy violation(s)",
                self.denied_events.len()
            ));
        }
        if reclamation.attempt_id != self.shell.attempt_id {
            return discard(format!(
                "reclamation attempt mismatch: expected {}, got {}",
                self.shell.attempt_id, reclamation.attempt_id
            ));
        }
        if reclamation.net_ns_id != self.shell.net_ns_id {
            return discard(format!(
                "reclamation net_ns mismatch: expected {}, got {}",
                self.shell.net_ns_id, reclamation.net_ns_id
            ));
        }
        if !reclamation.children_reaped {
            return discard("incomplete reclamation: children not reaped".into());
        }
        if !reclamation.sockets_closed {
            return discard("incomplete reclamation: sockets not closed".into());
        }
        if !reclamation.net_ns_destroyed {
            return discard("incomplete reclamation: network namespace not destroyed".into());
        }
        ComparisonDecision::Promote
    }

    pub fn audit_record(
        &self,
        outcome: CompletionOutcome,
        reclamation: &ReclamationEvidence,
    ) -> AttemptAuditRecord {
        AttemptAuditRecord {
            case_relative_path: self.case_relative_path.clone(),
            attempt_id: self.shell.attempt_id.clone(),
            shell_invocation_id: self.shell.shell_invocation_id.clone(),
            approved_invocations: self.invocations.keys().cloned().collect(),
            endpoint: self.endpoint,
            resolver_digest_sha256: self.resolver_digest_sha256.clone(),
            denied_events: self.denied_events.clone(),
            promotion_decision: self.decide_promotion(outcome, reclamation),
        }
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_valid_case_relative_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("test/cram/") else {
        return false;
    };
    if !rest.ends_with(".t") || rest.len() <= 2 || path.contains('\\') || path.contains('\0') {
        return false;
    }
    rest.split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const DIG_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DIG_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const DIG_C: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    const DIG_RES: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

    fn verified_cases(profile: CaseProfile, path: &str) -> VerifiedCaseList {
        VerifiedCaseList::new(
            DREAM_REVISION,
            vec![VerifiedCase {
                relative_path: path.into(),
                profile,
            }],
        )
        .unwrap()
    }

    fn kernel_shell(attempt: &str, ns: &str, pid: u32, start_token: u64) -> ShellOwnership {
        ShellOwnership {
            attempt_id: attempt.into(),
            shell_invocation_id: format!("shell-{attempt}"),
            net_ns_id: format!("netns-{ns}"),
            pid_ns_id: format!("pidns-{ns}"),
            shell_pid_in_ns: pid,
            shell_start_token: start_token,
            provenance: OwnershipProvenance::KernelVerified,
        }
    }

    fn full_guest_enforcement() -> GuestEnforcement {
        GuestEnforcement {
            isolated_net_ns: true,
            no_external_or_host_route: true,
            kernel_pid_ownership_verified: true,
            resolver_pin_verified: true,
            socket_filter_enforced: true,
            fd_handoff_enforced: true,
            reclamation_probe_available: true,
        }
    }

    fn clean_hygiene(profile: CaseProfile) -> ClientHygiene {
        ClientHygiene {
            inherits_host_config: false,
            inherits_proxy_env: false,
            env_keys: vec!["LC_ALL".into()],
            https_trust_pinned: profile == CaseProfile::HttpsHttp2,
            tls_negative_control_preserved: profile == CaseProfile::HttpsHttp2,
            http2_control_preserved: profile == CaseProfile::HttpsHttp2,
        }
    }

    fn ipv4_resolver() -> ResolverPin {
        ResolverPin {
            digest_sha256: DIG_RES.into(),
            observed_digest_sha256: DIG_RES.into(),
            localhost_entries: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
            external_dns_disabled: true,
        }
    }

    fn base_request(profile: CaseProfile, path: &str, pid: u32) -> CaseApprovalRequest {
        let port = derive_dream_port(pid).unwrap();
        let mut invocations = vec![
            AuthorizedInvocation {
                invocation_id: "srv-1".into(),
                attempt_id: "att-1".into(),
                role: ProcessRole::ExampleServer,
                binary_sha256: DIG_A.into(),
            },
            AuthorizedInvocation {
                invocation_id: "curl-1".into(),
                attempt_id: "att-1".into(),
                role: ProcessRole::CurlClient,
                binary_sha256: DIG_B.into(),
            },
        ];
        if profile == CaseProfile::HttpWebSocket {
            invocations.push(AuthorizedInvocation {
                invocation_id: "node-1".into(),
                attempt_id: "att-1".into(),
                role: ProcessRole::NodeWebSocketClient,
                binary_sha256: DIG_C.into(),
            });
        }
        CaseApprovalRequest {
            revision: DREAM_REVISION.into(),
            case_relative_path: path.into(),
            case_profile: profile,
            attempt_id: "att-1".into(),
            shell: kernel_shell("att-1", "1", pid, 42),
            authorized_invocations: invocations,
            resolver: ipv4_resolver(),
            endpoint: LoopbackEndpoint {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                family: AddressFamily::Ipv4,
            },
            client_hygiene: clean_hygiene(profile),
            guest_enforcement: full_guest_enforcement(),
            issued_at_epoch_ms: 1_000,
            deadline_epoch_ms: 61_000,
        }
    }

    fn event(
        phase: ExecutionPhase,
        shell: ShellOwnership,
        invocation_id: &str,
        operation: SocketOperation,
    ) -> RuntimeEvent {
        RuntimeEvent {
            phase,
            observed_shell: shell,
            invocation_id: invocation_id.into(),
            observed_epoch_ms: 2_000,
            operation,
        }
    }

    fn complete_reclamation(attempt: &str, ns: &str) -> ReclamationEvidence {
        ReclamationEvidence {
            attempt_id: attempt.into(),
            net_ns_id: format!("netns-{ns}"),
            children_reaped: true,
            sockets_closed: true,
            net_ns_destroyed: true,
        }
    }

    #[test]
    fn root_adr0462_i1_derives_exact_port_from_kernel_pid() {
        assert_eq!(derive_dream_port(1), Ok(10_001));
        assert_eq!(derive_dream_port(1234), Ok(11_234));
        assert_eq!(derive_dream_port(19_999), Ok(29_999));
        assert_eq!(derive_dream_port(20_000), Ok(10_000));
        assert_eq!(derive_dream_port(20_001), Ok(10_001));
        assert_eq!(derive_dream_port(0), Err(PolicyError::InvalidPid(0)));
    }

    #[test]
    fn root_adr0462_i1_valid_http_https_and_websocket_sessions_promote() {
        // HTTP
        let http_path = "test/cram/1-hello.t";
        let mut http = admit_case_session(
            &verified_cases(CaseProfile::Http, http_path),
            base_request(CaseProfile::Http, http_path, 4242),
        )
        .unwrap();
        let port = http.endpoint().port;
        assert_eq!(port, 14_242);
        let shell = kernel_shell("att-1", "1", 4242, 42);
        http.check_event(&event(
            ExecutionPhase::CramCaseExecution,
            shell.clone(),
            "srv-1",
            SocketOperation::Bind {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                family: AddressFamily::Ipv4,
                protocol: TransportProtocol::Tcp,
            },
        ))
        .unwrap();
        http.check_event(&event(
            ExecutionPhase::CramCaseExecution,
            shell.clone(),
            "srv-1",
            SocketOperation::Listen {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                family: AddressFamily::Ipv4,
                protocol: TransportProtocol::Tcp,
            },
        ))
        .unwrap();
        http.check_event(&event(
            ExecutionPhase::CramCaseExecution,
            shell,
            "curl-1",
            SocketOperation::Connect {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                family: AddressFamily::Ipv4,
                protocol: TransportProtocol::Tcp,
            },
        ))
        .unwrap();
        let audit = http.audit_record(
            CompletionOutcome::NormalExit { exit_code: 0 },
            &complete_reclamation("att-1", "1"),
        );
        assert_eq!(audit.promotion_decision, ComparisonDecision::Promote);

        // HTTPS / HTTP2 (multiple curl calls, pinned trust + preserved controls)
        let https_path = "test/cram/l-https.t";
        let mut https_req = base_request(CaseProfile::HttpsHttp2, https_path, 5000);
        https_req.authorized_invocations.push(AuthorizedInvocation {
            invocation_id: "curl-2".into(),
            attempt_id: "att-1".into(),
            role: ProcessRole::CurlClient,
            binary_sha256: DIG_B.into(),
        });
        let mut https = admit_case_session(
            &verified_cases(CaseProfile::HttpsHttp2, https_path),
            https_req,
        )
        .unwrap();
        let https_shell = kernel_shell("att-1", "1", 5000, 42);
        for cid in ["curl-1", "curl-2"] {
            https
                .check_event(&event(
                    ExecutionPhase::CramCaseExecution,
                    https_shell.clone(),
                    cid,
                    SocketOperation::Connect {
                        address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                        port: 15_000,
                        family: AddressFamily::Ipv4,
                        protocol: TransportProtocol::Tcp,
                    },
                ))
                .unwrap();
        }
        assert_eq!(
            https.decide_promotion(
                CompletionOutcome::NormalExit { exit_code: 0 },
                &complete_reclamation("att-1", "1"),
            ),
            ComparisonDecision::Promote
        );

        // WebSocket (both curl and node allowed to connect; IPv6 loopback verified)
        let ws_path = "test/cram/k-websocket.t";
        let mut ws_req = base_request(CaseProfile::HttpWebSocket, ws_path, 6001);
        ws_req.endpoint = LoopbackEndpoint {
            address: IpAddr::V6(Ipv6Addr::LOCALHOST),
            port: 16_001,
            family: AddressFamily::Ipv6,
        };
        ws_req.resolver.localhost_entries = vec![IpAddr::V6(Ipv6Addr::LOCALHOST)];
        let mut ws = admit_case_session(
            &verified_cases(CaseProfile::HttpWebSocket, ws_path),
            ws_req,
        )
        .unwrap();
        let ws_shell = kernel_shell("att-1", "1", 6001, 42);
        for cid in ["curl-1", "node-1"] {
            ws.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                ws_shell.clone(),
                cid,
                SocketOperation::Connect {
                    address: IpAddr::V6(Ipv6Addr::LOCALHOST),
                    port: 16_001,
                    family: AddressFamily::Ipv6,
                    protocol: TransportProtocol::Tcp,
                },
            ))
            .unwrap();
        }
        assert_eq!(
            ws.decide_promotion(
                CompletionOutcome::NormalExit { exit_code: 0 },
                &complete_reclamation("att-1", "1"),
            ),
            ComparisonDecision::Promote
        );
    }

    #[test]
    fn root_adr0462_i1_validates_full_suite_composition() {
        let mut entries: Vec<VerifiedCase> = (0..29)
            .map(|i| VerifiedCase {
                relative_path: format!("test/cram/http-{i:02}.t"),
                profile: CaseProfile::Http,
            })
            .collect();
        entries.push(VerifiedCase {
            relative_path: "test/cram/l-https.t".into(),
            profile: CaseProfile::HttpsHttp2,
        });
        entries.push(VerifiedCase {
            relative_path: "test/cram/k-websocket.t".into(),
            profile: CaseProfile::HttpWebSocket,
        });
        let list = VerifiedCaseList::new(DREAM_REVISION, entries).unwrap();
        assert_eq!(list.validate_full_suite_counts(), Ok(()));

        let wrong_rev = VerifiedCaseList::new(
            "0000000000000000000000000000000000000000",
            vec![VerifiedCase {
                relative_path: "test/cram/1-hello.t".into(),
                profile: CaseProfile::Http,
            }],
        );
        assert!(matches!(wrong_rev, Err(PolicyError::RevisionMismatch { .. })));

        let bad_path = VerifiedCaseList::new(
            DREAM_REVISION,
            vec![VerifiedCase {
                relative_path: "test/cram/../outside.t".into(),
                profile: CaseProfile::Http,
            }],
        );
        assert!(matches!(bad_path, Err(PolicyError::InvalidCasePath(_))));

        let short_list = verified_cases(CaseProfile::Http, "test/cram/1-hello.t");
        assert!(matches!(
            short_list.validate_full_suite_counts(),
            Err(PolicyError::InvalidCaseList(_))
        ));
    }

    #[test]
    fn root_adr0462_i1_i2_rejects_boundary_violations_and_never_widens() {
        let path = "test/cram/1-hello.t";
        let mut session = admit_case_session(
            &verified_cases(CaseProfile::Http, path),
            base_request(CaseProfile::Http, path, 4242),
        )
        .unwrap();
        let shell = kernel_shell("att-1", "1", 4242, 42);
        let port = 14_242;

        // Cross-attempt shell
        let cross_shell = kernel_shell("att-2", "1", 4242, 42);
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                cross_shell,
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::CrossAttempt { .. })
        ));

        // Reused PID (different start token)
        let reused_shell = kernel_shell("att-1", "1", 4242, 99);
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                reused_shell,
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::ReusedPid { pid: 4242 })
        ));

        // Unauthorized child
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "rogue-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::UnauthorizedInvocation(_))
        ));

        // Client bind/listen and server outbound connect denied
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::Bind {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::RoleOperationDenied {
                role: ProcessRole::CurlClient,
                operation: "bind",
            })
        ));
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "srv-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::RoleOperationDenied {
                role: ProcessRole::ExampleServer,
                operation: "connect",
            })
        ));

        // Wildcard bind (0.0.0.0 and ::) and non-loopback address denied
        for wildcard in [IpAddr::V4(Ipv4Addr::UNSPECIFIED), IpAddr::V6(Ipv6Addr::UNSPECIFIED)] {
            assert!(matches!(
                session.check_event(&event(
                    ExecutionPhase::CramCaseExecution,
                    shell.clone(),
                    "srv-1",
                    SocketOperation::Bind {
                        address: wildcard,
                        port,
                        family: AddressFamily::of_ip(wildcard),
                        protocol: TransportProtocol::Tcp,
                    },
                )),
                Err(PolicyError::WildcardAddress(_))
            ));
        }
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::NonLoopbackAddress(_))
        ));

        // Wrong port
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port: port + 1,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::PortMismatch { .. })
        ));

        // Wrong address family
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V6(Ipv6Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv6,
                    protocol: TransportProtocol::Tcp,
                },
            )),
            Err(PolicyError::AddressFamilyMismatch { .. })
        ));

        // UDP and DNS denied
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::Connect {
                    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    port,
                    family: AddressFamily::Ipv4,
                    protocol: TransportProtocol::Udp,
                },
            )),
            Err(PolicyError::ProtocolDenied(TransportProtocol::Udp))
        ));
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "curl-1",
                SocketOperation::SendDnsQuery {
                    destination: IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
                },
            )),
            Err(PolicyError::DnsDenied)
        ));

        // Socket handoff to unauthorized child denied
        assert!(matches!(
            session.check_event(&event(
                ExecutionPhase::CramCaseExecution,
                shell.clone(),
                "srv-1",
                SocketOperation::PassSocketFd {
                    target_invocation_id: "rogue-1".into(),
                },
            )),
            Err(PolicyError::FdHandoffDenied(_))
        ));

        // Metadata / dependency build / compile phases deny all network ops
        for phase in [
            ExecutionPhase::MetadataParse,
            ExecutionPhase::DependencyBuild,
            ExecutionPhase::Compile,
        ] {
            assert!(matches!(
                session.check_event(&event(
                    phase,
                    shell.clone(),
                    "curl-1",
                    SocketOperation::Connect {
                        address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                        port,
                        family: AddressFamily::Ipv4,
                        protocol: TransportProtocol::Tcp,
                    },
                )),
                Err(PolicyError::PhaseDenied(denied_phase)) if denied_phase == phase
            ));
        }

        // Expired deadline denied
        let mut expired = event(
            ExecutionPhase::CramCaseExecution,
            shell,
            "curl-1",
            SocketOperation::Connect {
                address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port,
                family: AddressFamily::Ipv4,
                protocol: TransportProtocol::Tcp,
            },
        );
        expired.observed_epoch_ms = 61_001;
        assert!(matches!(
            session.check_event(&expired),
            Err(PolicyError::DeadlineExpired)
        ));

        // Runtime violations monotonically block promotion even after full cleanup
        assert!(!session.denied_events().is_empty());
        assert!(matches!(
            session.decide_promotion(
                CompletionOutcome::NormalExit { exit_code: 0 },
                &complete_reclamation("att-1", "1"),
            ),
            ComparisonDecision::Discard { .. }
        ));
    }

    #[test]
    fn root_adr0462_i3_fails_closed_before_launch() {
        let path = "test/cram/1-hello.t";
        let cases = verified_cases(CaseProfile::Http, path);

        // Caller-declared / env / socket / reused PID provenance
        for bad_prov in [
            OwnershipProvenance::CallerEnv,
            OwnershipProvenance::CallerSocketRequest,
            OwnershipProvenance::LogPid,
            OwnershipProvenance::ReusedPid,
        ] {
            let mut req = base_request(CaseProfile::Http, path, 4242);
            req.shell.provenance = bad_prov;
            assert!(matches!(
                admit_case_session(&cases, req),
                Err(PolicyError::UnverifiedOwnership(_))
            ));
        }

        // Missing or mismatched resolver digest
        let mut bad_res = base_request(CaseProfile::Http, path, 4242);
        bad_res.resolver.digest_sha256 = String::new();
        assert!(matches!(
            admit_case_session(&cases, bad_res),
            Err(PolicyError::InvalidResolverPin(_))
        ));
        let mut mismatch_res = base_request(CaseProfile::Http, path, 4242);
        mismatch_res.resolver.observed_digest_sha256 = DIG_A.into();
        assert!(matches!(
            admit_case_session(&cases, mismatch_res),
            Err(PolicyError::InvalidResolverPin(_))
        ));

        // Host proxy env / config inheritance
        let mut proxy_req = base_request(CaseProfile::Http, path, 4242);
        proxy_req.client_hygiene.env_keys.push("http_proxy".into());
        assert!(matches!(
            admit_case_session(&cases, proxy_req),
            Err(PolicyError::ClientHygieneViolation(_))
        ));

        // Unverified macOS host guest enforcement fails closed
        let mut mac_req = base_request(CaseProfile::Http, path, 4242);
        mac_req.guest_enforcement = GuestEnforcement::macos_host_unverified();
        assert!(matches!(
            admit_case_session(&cases, mac_req),
            Err(PolicyError::EnforcementUnavailable(_))
        ));

        // Node client forbidden in non-WebSocket case
        let mut node_req = base_request(CaseProfile::Http, path, 4242);
        node_req.authorized_invocations.push(AuthorizedInvocation {
            invocation_id: "node-1".into(),
            attempt_id: "att-1".into(),
            role: ProcessRole::NodeWebSocketClient,
            binary_sha256: DIG_C.into(),
        });
        assert!(matches!(
            admit_case_session(&cases, node_req),
            Err(PolicyError::UnauthorizedInvocation(_))
        ));

        // IPv4-mapped IPv6 address is rejected as non-loopback
        let mut mapped_req = base_request(CaseProfile::Http, path, 4242);
        mapped_req.endpoint = LoopbackEndpoint {
            address: IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
            port: 14_242,
            family: AddressFamily::Ipv6,
        };
        assert!(matches!(
            admit_case_session(&cases, mapped_req),
            Err(PolicyError::NonLoopbackAddress(_))
        ));

        // Wrong port on admission
        let mut bad_port_req = base_request(CaseProfile::Http, path, 4242);
        bad_port_req.endpoint.port = 14_243;
        assert!(matches!(
            admit_case_session(&cases, bad_port_req),
            Err(PolicyError::PortMismatch { .. })
        ));

        // External DNS enabled rejected
        let mut dns_req = base_request(CaseProfile::Http, path, 4242);
        dns_req.resolver.external_dns_disabled = false;
        assert!(matches!(
            admit_case_session(&cases, dns_req),
            Err(PolicyError::InvalidResolverPin(_))
        ));

        // HTTPS case missing pinned trust / negative TLS / HTTP2 controls rejected
        let https_path = "test/cram/l-https.t";
        let https_cases = verified_cases(CaseProfile::HttpsHttp2, https_path);
        let mut weak_tls = base_request(CaseProfile::HttpsHttp2, https_path, 5000);
        weak_tls.client_hygiene.tls_negative_control_preserved = false;
        assert!(matches!(
            admit_case_session(&https_cases, weak_tls),
            Err(PolicyError::ClientHygieneViolation(_))
        ));
    }

    #[test]
    fn root_adr0462_i4_discards_timeout_cancel_and_incomplete_cleanup() {
        let path = "test/cram/1-hello.t";
        let session = admit_case_session(
            &verified_cases(CaseProfile::Http, path),
            base_request(CaseProfile::Http, path, 4242),
        )
        .unwrap();
        let clean = complete_reclamation("att-1", "1");

        // Timeout, cancel, violation
        for outcome in [
            CompletionOutcome::TimedOut,
            CompletionOutcome::Cancelled,
            CompletionOutcome::Violation,
        ] {
            assert!(matches!(
                session.decide_promotion(outcome, &clean),
                ComparisonDecision::Discard { .. }
            ));
        }

        // Incomplete cleanup flags
        let mut no_children = clean.clone();
        no_children.children_reaped = false;
        let mut no_sockets = clean.clone();
        no_sockets.sockets_closed = false;
        let mut no_netns = clean.clone();
        no_netns.net_ns_destroyed = false;
        let cross_attempt = complete_reclamation("att-2", "1");
        let cross_ns = complete_reclamation("att-1", "2");

        for bad in [no_children, no_sockets, no_netns, cross_attempt, cross_ns] {
            assert!(matches!(
                session.decide_promotion(CompletionOutcome::NormalExit { exit_code: 0 }, &bad),
                ComparisonDecision::Discard { .. }
            ));
        }
    }
}
