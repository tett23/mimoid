//! Pure-Rust broker wait, cancel, and ownership state machine for root ADR 0458.
//!
//! This module models the contract between fixed Dune 3.21.1 preprocessing and
//! the guest broker without launching processes or talking to a live guest.
//! Live Linux guest, SELinux enforcing, cgroup v2 reclaim, and Dune 3.21.1
//! end-to-end checks remain unrun in this environment.
//!
//! Invariants modeled:
//! - I1: Ownership is keyed by `(attempt_id, approval_digest, invocation_id)`,
//!   never by raw PID or PGID alone.
//! - I2: Pre-launch validation rejects mismatched invocation fields, non-new
//!   process groups, non-standard signal masks, and unenforced stdio actions
//!   before marking an invocation launched.
//! - I3: Each invocation emits at most one terminal notification to Dune, and
//!   normal-exit output is promoted to comparison at most once, only after both
//!   complete wait observation and verified cleanup succeed.
//! - I4: Cancel, timeout, disconnect, incomplete wait, non-zero exit, and
//!   cleanup failure discard output and mark `GuestStopRequired` when
//!   descendants may remain uncollected.

use crate::graph::is_sha256;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct InvocationKey {
    pub(crate) attempt_id: String,
    pub(crate) approval_digest: String,
    pub(crate) invocation_id: String,
}

impl InvocationKey {
    pub(crate) fn validate(&self) -> Result<(), RejectReason> {
        let valid_id =
            |value: &str| !value.is_empty() && !value.chars().any(char::is_control);
        if !valid_id(&self.attempt_id) {
            return Err(RejectReason::InvalidKey("attempt_id"));
        }
        if !is_sha256(&self.approval_digest) {
            return Err(RejectReason::InvalidKey("approval_digest"));
        }
        if !valid_id(&self.invocation_id) {
            return Err(RejectReason::InvalidKey("invocation_id"));
        }
        Ok(())
    }
}

/// Kernel process and process-group identifiers recorded inside an
/// `InvocationKey` entry. They never grant lookup, wait, or cancel authority
/// on their own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KernelOwnership {
    pub(crate) pid: u32,
    pub(crate) pgid: u32,
}

impl KernelOwnership {
    fn is_new_group_leader(self) -> bool {
        self.pid > 0 && self.pgid == self.pid
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum FdAction {
    DevNull,
    Pipe,
    ReadFile(String),
    WriteFile(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StdioPolicy {
    pub(crate) stdin: FdAction,
    pub(crate) stdout: FdAction,
    pub(crate) stderr: FdAction,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StdioAction {
    pub(crate) stdin: FdAction,
    pub(crate) stdout: FdAction,
    pub(crate) stderr: FdAction,
    pub(crate) enforced_before_exec: bool,
}

impl StdioAction {
    fn matches_policy(&self, policy: &StdioPolicy) -> bool {
        self.stdin == policy.stdin
            && self.stdout == policy.stdout
            && self.stderr == policy.stderr
    }
}

/// ADR 0458 permits only creation of a new process group for the fixed Dune
/// preprocessing entrypoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessGroupPolicy {
    NewGroup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ProcessGroupAction {
    NewGroup,
    JoinExisting(u32),
    Inherit,
}

/// ADR 0458 permits only the standard default signal mask before exec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SignalMaskPolicy {
    StandardDefault,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SignalMaskAction {
    StandardDefault,
    Custom(Vec<String>),
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ApprovedInvocation {
    pub(crate) key: InvocationKey,
    pub(crate) executable: String,
    pub(crate) argv0: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) cwd: String,
    pub(crate) stdio: StdioPolicy,
    pub(crate) process_group: ProcessGroupPolicy,
    pub(crate) signal_mask: SignalMaskPolicy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LaunchRequest {
    pub(crate) key: InvocationKey,
    pub(crate) executable: String,
    pub(crate) argv0: String,
    pub(crate) args: Vec<String>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) cwd: String,
    pub(crate) stdio: StdioAction,
    pub(crate) process_group: ProcessGroupAction,
    pub(crate) signal_mask: SignalMaskAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ExitObservation {
    pub(crate) exit_code: i32,
    pub(crate) wall_time_ns: u64,
    pub(crate) user_time_ns: u64,
    pub(crate) sys_time_ns: u64,
    pub(crate) complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CleanupReport {
    pub(crate) group_empty: bool,
    pub(crate) cgroup_empty: bool,
    pub(crate) descendants_remaining: usize,
    pub(crate) error: Option<String>,
}

impl CleanupReport {
    fn is_verified_clean(&self) -> bool {
        self.group_empty
            && self.cgroup_empty
            && self.descendants_remaining == 0
            && self.error.is_none()
    }

    fn summary(&self) -> String {
        match &self.error {
            Some(err) => err.clone(),
            None => format!(
                "group_empty={}, cgroup_empty={}, descendants_remaining={}",
                self.group_empty, self.cgroup_empty, self.descendants_remaining
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StopReason {
    Cancelled,
    TimedOut,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum FailureReason {
    CleanupFailed(String),
    IncompleteWait,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DiscardReason {
    Cancelled,
    TimedOut,
    Disconnected,
    CleanupFailed,
    IncompleteWait,
    NonZeroExit,
}

impl From<StopReason> for DiscardReason {
    fn from(reason: StopReason) -> Self {
        match reason {
            StopReason::Cancelled => Self::Cancelled,
            StopReason::TimedOut => Self::TimedOut,
        }
    }
}

impl From<&FailureReason> for DiscardReason {
    fn from(reason: &FailureReason) -> Self {
        match reason {
            FailureReason::CleanupFailed(_) => Self::CleanupFailed,
            FailureReason::IncompleteWait => Self::IncompleteWait,
            FailureReason::Disconnected => Self::Disconnected,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TrialHealth {
    Ok,
    Failed,
    GuestStopRequired,
}

impl TrialHealth {
    fn escalate(self, next: Self) -> Self {
        match (self, next) {
            (Self::GuestStopRequired, _) | (_, Self::GuestStopRequired) => Self::GuestStopRequired,
            (Self::Failed, _) | (_, Self::Failed) => Self::Failed,
            (Self::Ok, Self::Ok) => Self::Ok,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StopDirective {
    pub(crate) key: InvocationKey,
    pub(crate) pgid: u32,
    pub(crate) cgroup_reclaim: bool,
}

/// Terminal notification delivered to Dune.
///
/// Raw broker PID and PGID are intentionally omitted so Dune cannot register
/// the broker's child as its own child process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DuneNotification {
    NormalExit {
        key: InvocationKey,
        exit: ExitObservation,
    },
    NonZeroExit {
        key: InvocationKey,
        exit: ExitObservation,
    },
    Stopped {
        key: InvocationKey,
        reason: StopReason,
    },
    Failed {
        key: InvocationKey,
        reason: FailureReason,
        guest_stop_required: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RejectReason {
    InvalidKey(&'static str),
    AttemptMismatch,
    ApprovalMismatch,
    ExecutableMismatch,
    Argv0Mismatch,
    ArgsMismatch,
    EnvMismatch,
    CwdMismatch,
    StdioMismatch,
    StdioNotEnforced,
    ProcessGroupNotNew,
    SignalMaskNotStandard,
    InvalidKernelOwnership,
    DuplicateInvocation,
    UnknownOrStaleInvocation,
    DuplicateNotification,
    OutOfOrderNotification,
    OutputNotReady,
    OutputDiscarded(DiscardReason),
    AlreadyPromoted,
    TrialNotHealthy(TrialHealth),
    AttemptDisconnected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum OutputSlot {
    Ready(Vec<u8>),
    Promoted,
    Discarded(DiscardReason),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum InvocationState {
    Running {
        ownership: KernelOwnership,
        buffered_output: Option<Vec<u8>>,
    },
    AwaitingCleanup {
        ownership: KernelOwnership,
        exit: ExitObservation,
        buffered_output: Option<Vec<u8>>,
    },
    AwaitingStopCleanup {
        ownership: KernelOwnership,
        reason: StopReason,
    },
    AwaitingFailureCleanup {
        ownership: KernelOwnership,
        reason: FailureReason,
    },
    Completed {
        exit: ExitObservation,
        output: OutputSlot,
    },
    Failed {
        discard_reason: DiscardReason,
        guest_stop_required: bool,
    },
}

impl InvocationState {
    fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed { .. } | Self::Failed { .. })
    }
}

/// Pure, immutable broker lifecycle ledger. Every method returns a new ledger
/// on success and leaves the caller's prior ledger intact on rejection.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct BrokerLedger {
    invocations: BTreeMap<InvocationKey, InvocationState>,
    disconnected_attempts: BTreeSet<String>,
    attempt_health: BTreeMap<String, TrialHealth>,
    launch_count: usize,
    notifications: Vec<DuneNotification>,
}

impl BrokerLedger {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn launch_count(&self) -> usize {
        self.launch_count
    }

    pub(crate) fn notifications(&self) -> &[DuneNotification] {
        &self.notifications
    }

    pub(crate) fn trial_health(&self, attempt_id: &str) -> TrialHealth {
        self.attempt_health
            .get(attempt_id)
            .copied()
            .unwrap_or(TrialHealth::Ok)
    }

    pub(crate) fn is_running(&self, key: &InvocationKey) -> bool {
        matches!(
            self.invocations.get(key),
            Some(InvocationState::Running { .. })
        )
    }

    pub(crate) fn is_awaiting_cleanup(&self, key: &InvocationKey) -> bool {
        matches!(
            self.invocations.get(key),
            Some(
                InvocationState::AwaitingCleanup { .. }
                    | InvocationState::AwaitingStopCleanup { .. }
                    | InvocationState::AwaitingFailureCleanup { .. }
            )
        )
    }

    pub(crate) fn is_terminal(&self, key: &InvocationKey) -> bool {
        self.invocations
            .get(key)
            .is_some_and(InvocationState::is_terminal)
    }

    /// Validate I1 and I2 completely before recording an invocation as launched.
    pub(crate) fn authorize_and_launch(
        &self,
        authenticated_attempt_id: &str,
        approved: &ApprovedInvocation,
        request: &LaunchRequest,
        ownership: KernelOwnership,
    ) -> Result<Self, RejectReason> {
        approved.key.validate()?;
        request.key.validate()?;
        if authenticated_attempt_id != request.key.attempt_id
            || authenticated_attempt_id != approved.key.attempt_id
        {
            return Err(RejectReason::AttemptMismatch);
        }
        if self.disconnected_attempts.contains(authenticated_attempt_id) {
            return Err(RejectReason::AttemptDisconnected);
        }
        if request.key.approval_digest != approved.key.approval_digest {
            return Err(RejectReason::ApprovalMismatch);
        }
        if request.key.invocation_id != approved.key.invocation_id {
            return Err(RejectReason::UnknownOrStaleInvocation);
        }
        if self.invocations.keys().any(|existing| {
            existing.attempt_id == request.key.attempt_id
                && existing.invocation_id == request.key.invocation_id
        }) {
            return Err(RejectReason::DuplicateInvocation);
        }
        validate_launch_fields(approved, request)?;
        if !ownership.is_new_group_leader() {
            return Err(RejectReason::InvalidKernelOwnership);
        }

        let mut next = self.clone();
        next.invocations.insert(
            request.key.clone(),
            InvocationState::Running {
                ownership,
                buffered_output: None,
            },
        );
        next.attempt_health
            .entry(authenticated_attempt_id.to_owned())
            .or_insert(TrialHealth::Ok);
        next.launch_count += 1;
        Ok(next)
    }

    /// Stage stdout/artifact bytes emitted while the invocation is running.
    /// Staging never notifies Dune or promotes the bytes to comparison.
    pub(crate) fn buffer_output(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
        output: Vec<u8>,
    ) -> Result<Self, RejectReason> {
        self.verify_key_authority(authenticated_attempt_id, key)?;
        let Some(InvocationState::Running {
            ownership,
            buffered_output: _,
        }) = self.invocations.get(key)
        else {
            return Err(RejectReason::OutOfOrderNotification);
        };
        let mut next = self.clone();
        next.invocations.insert(
            key.clone(),
            InvocationState::Running {
                ownership: *ownership,
                buffered_output: Some(output),
            },
        );
        Ok(next)
    }

    /// Record a wait result for the owning invocation. Normal exit waits for
    /// cleanup verification before notifying Dune or exposing output.
    pub(crate) fn record_exit(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
        exit: ExitObservation,
    ) -> Result<(Self, Option<StopDirective>), RejectReason> {
        self.verify_key_authority(authenticated_attempt_id, key)?;
        let state = self
            .invocations
            .get(key)
            .ok_or(RejectReason::UnknownOrStaleInvocation)?;
        match state {
            InvocationState::Running {
                ownership,
                buffered_output,
            } => {
                let mut next = self.clone();
                if exit.complete {
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::AwaitingCleanup {
                            ownership: *ownership,
                            exit,
                            buffered_output: buffered_output.clone(),
                        },
                    );
                    Ok((next, None))
                } else {
                    // Incomplete wait is treated as a trial failure; output is
                    // discarded and descendants must be reclaimed.
                    let directive = StopDirective {
                        key: key.clone(),
                        pgid: ownership.pgid,
                        cgroup_reclaim: true,
                    };
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::AwaitingFailureCleanup {
                            ownership: *ownership,
                            reason: FailureReason::IncompleteWait,
                        },
                    );
                    next.escalate_health(&key.attempt_id, TrialHealth::Failed);
                    Ok((next, Some(directive)))
                }
            }
            InvocationState::AwaitingCleanup { .. }
            | InvocationState::AwaitingStopCleanup { .. }
            | InvocationState::AwaitingFailureCleanup { .. }
            | InvocationState::Completed { .. }
            | InvocationState::Failed { .. } => Err(RejectReason::DuplicateNotification),
        }
    }

    /// Request cancellation of an active invocation bound to the same attempt,
    /// approval digest, and invocation ID. Discards buffered output even if a
    /// normal exit was already observed before cleanup completed.
    pub(crate) fn request_cancel(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
    ) -> Result<(Self, StopDirective), RejectReason> {
        self.request_stop(authenticated_attempt_id, key, StopReason::Cancelled)
    }

    /// Handle timeout of an active invocation under the same ownership rules as
    /// cancellation.
    pub(crate) fn on_timeout(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
    ) -> Result<(Self, StopDirective), RejectReason> {
        self.request_stop(authenticated_attempt_id, key, StopReason::TimedOut)
    }

    fn request_stop(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
        reason: StopReason,
    ) -> Result<(Self, StopDirective), RejectReason> {
        self.verify_key_authority(authenticated_attempt_id, key)?;
        let state = self
            .invocations
            .get(key)
            .ok_or(RejectReason::UnknownOrStaleInvocation)?;
        let ownership = match state {
            InvocationState::Running { ownership, .. }
            | InvocationState::AwaitingCleanup { ownership, .. } => *ownership,
            InvocationState::AwaitingStopCleanup { .. }
            | InvocationState::AwaitingFailureCleanup { .. }
            | InvocationState::Completed { .. }
            | InvocationState::Failed { .. } => return Err(RejectReason::DuplicateNotification),
        };
        let directive = StopDirective {
            key: key.clone(),
            pgid: ownership.pgid,
            cgroup_reclaim: true,
        };
        let mut next = self.clone();
        next.invocations.insert(
            key.clone(),
            InvocationState::AwaitingStopCleanup { ownership, reason },
        );
        next.escalate_health(&key.attempt_id, TrialHealth::Failed);
        Ok((next, directive))
    }

    /// Handle broker transport disconnect for a single attempt. Non-terminal
    /// invocations in that attempt fail with `GuestStopRequired` and discard
    /// all output; other attempts remain untouched.
    pub(crate) fn on_disconnect(
        &self,
        authenticated_attempt_id: &str,
    ) -> Result<(Self, Vec<DuneNotification>), RejectReason> {
        if authenticated_attempt_id.is_empty()
            || authenticated_attempt_id.chars().any(char::is_control)
        {
            return Err(RejectReason::InvalidKey("attempt_id"));
        }
        if self.disconnected_attempts.contains(authenticated_attempt_id) {
            return Err(RejectReason::DuplicateNotification);
        }
        let mut next = self.clone();
        next.disconnected_attempts
            .insert(authenticated_attempt_id.to_owned());
        let keys_to_fail: Vec<InvocationKey> = self
            .invocations
            .iter()
            .filter(|(key, state)| {
                key.attempt_id == authenticated_attempt_id && !state.is_terminal()
            })
            .map(|(key, _)| key.clone())
            .collect();
        let mut emitted = Vec::with_capacity(keys_to_fail.len());
        if keys_to_fail.is_empty() {
            next.escalate_health(authenticated_attempt_id, TrialHealth::Failed);
        } else {
            next.escalate_health(authenticated_attempt_id, TrialHealth::GuestStopRequired);
        }
        for key in keys_to_fail {
            next.invocations.insert(
                key.clone(),
                InvocationState::Failed {
                    discard_reason: DiscardReason::Disconnected,
                    guest_stop_required: true,
                },
            );
            let notification = DuneNotification::Failed {
                key,
                reason: FailureReason::Disconnected,
                guest_stop_required: true,
            };
            next.notifications.push(notification.clone());
            emitted.push(notification);
        }
        Ok((next, emitted))
    }

    /// Verify group and cgroup cleanup and emit the single terminal notification
    /// for the invocation.
    pub(crate) fn verify_cleanup(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
        report: &CleanupReport,
    ) -> Result<(Self, DuneNotification), RejectReason> {
        self.verify_key_authority(authenticated_attempt_id, key)?;
        let state = self
            .invocations
            .get(key)
            .ok_or(RejectReason::UnknownOrStaleInvocation)?;
        let mut next = self.clone();
        match state {
            InvocationState::Running { .. } => Err(RejectReason::OutOfOrderNotification),
            InvocationState::Completed { .. } | InvocationState::Failed { .. } => {
                Err(RejectReason::DuplicateNotification)
            }
            InvocationState::AwaitingCleanup {
                exit,
                buffered_output,
                ..
            } => {
                if !report.is_verified_clean() {
                    let guest_stop_required = true;
                    let reason = FailureReason::CleanupFailed(report.summary());
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Failed {
                            discard_reason: DiscardReason::CleanupFailed,
                            guest_stop_required,
                        },
                    );
                    next.escalate_health(&key.attempt_id, TrialHealth::GuestStopRequired);
                    let notification = DuneNotification::Failed {
                        key: key.clone(),
                        reason,
                        guest_stop_required,
                    };
                    next.notifications.push(notification.clone());
                    Ok((next, notification))
                } else if exit.exit_code == 0 {
                    let output = match buffered_output {
                        Some(bytes) => OutputSlot::Ready(bytes.clone()),
                        None => OutputSlot::Ready(Vec::new()),
                    };
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Completed {
                            exit: *exit,
                            output,
                        },
                    );
                    let notification = DuneNotification::NormalExit {
                        key: key.clone(),
                        exit: *exit,
                    };
                    next.notifications.push(notification.clone());
                    Ok((next, notification))
                } else {
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Completed {
                            exit: *exit,
                            output: OutputSlot::Discarded(DiscardReason::NonZeroExit),
                        },
                    );
                    next.escalate_health(&key.attempt_id, TrialHealth::Failed);
                    let notification = DuneNotification::NonZeroExit {
                        key: key.clone(),
                        exit: *exit,
                    };
                    next.notifications.push(notification.clone());
                    Ok((next, notification))
                }
            }
            InvocationState::AwaitingStopCleanup { reason, .. } => {
                if report.is_verified_clean() {
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Failed {
                            discard_reason: (*reason).into(),
                            guest_stop_required: false,
                        },
                    );
                    let notification = DuneNotification::Stopped {
                        key: key.clone(),
                        reason: *reason,
                    };
                    next.notifications.push(notification.clone());
                    Ok((next, notification))
                } else {
                    let failure = FailureReason::CleanupFailed(report.summary());
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Failed {
                            discard_reason: DiscardReason::CleanupFailed,
                            guest_stop_required: true,
                        },
                    );
                    next.escalate_health(&key.attempt_id, TrialHealth::GuestStopRequired);
                    let notification = DuneNotification::Failed {
                        key: key.clone(),
                        reason: failure,
                        guest_stop_required: true,
                    };
                    next.notifications.push(notification.clone());
                    Ok((next, notification))
                }
            }
            InvocationState::AwaitingFailureCleanup { reason, .. } => {
                let guest_stop_required = !report.is_verified_clean();
                let terminal_reason = if guest_stop_required {
                    next.escalate_health(&key.attempt_id, TrialHealth::GuestStopRequired);
                    FailureReason::CleanupFailed(report.summary())
                } else {
                    reason.clone()
                };
                let discard_reason = (&terminal_reason).into();
                next.invocations.insert(
                    key.clone(),
                    InvocationState::Failed {
                        discard_reason,
                        guest_stop_required,
                    },
                );
                let notification = DuneNotification::Failed {
                    key: key.clone(),
                    reason: terminal_reason,
                    guest_stop_required,
                };
                next.notifications.push(notification.clone());
                Ok((next, notification))
            }
        }
    }

    /// Promote an invocation's normal-exit output to comparison exactly once,
    /// provided both cleanup verification and trial-level health passed.
    pub(crate) fn take_output_for_comparison(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
    ) -> Result<(Self, Vec<u8>), RejectReason> {
        self.verify_key_authority(authenticated_attempt_id, key)?;
        let health = self.trial_health(authenticated_attempt_id);
        if health != TrialHealth::Ok {
            return Err(RejectReason::TrialNotHealthy(health));
        }
        let state = self
            .invocations
            .get(key)
            .ok_or(RejectReason::UnknownOrStaleInvocation)?;
        match state {
            InvocationState::Running { .. } | InvocationState::AwaitingCleanup { .. } => {
                Err(RejectReason::OutputNotReady)
            }
            InvocationState::AwaitingStopCleanup { reason, .. } => {
                Err(RejectReason::OutputDiscarded((*reason).into()))
            }
            InvocationState::AwaitingFailureCleanup { reason, .. } => {
                Err(RejectReason::OutputDiscarded(reason.into()))
            }
            InvocationState::Failed { discard_reason, .. } => {
                Err(RejectReason::OutputDiscarded(*discard_reason))
            }
            InvocationState::Completed { exit, output } => match output {
                OutputSlot::Ready(bytes) => {
                    let mut next = self.clone();
                    next.invocations.insert(
                        key.clone(),
                        InvocationState::Completed {
                            exit: *exit,
                            output: OutputSlot::Promoted,
                        },
                    );
                    Ok((next, bytes.clone()))
                }
                OutputSlot::Promoted => Err(RejectReason::AlreadyPromoted),
                OutputSlot::Discarded(reason) => Err(RejectReason::OutputDiscarded(*reason)),
            },
        }
    }

    fn verify_key_authority(
        &self,
        authenticated_attempt_id: &str,
        key: &InvocationKey,
    ) -> Result<(), RejectReason> {
        key.validate()?;
        if authenticated_attempt_id != key.attempt_id {
            return Err(RejectReason::AttemptMismatch);
        }
        if self.invocations.contains_key(key) {
            return Ok(());
        }
        if self.invocations.keys().any(|existing| {
            existing.attempt_id == key.attempt_id && existing.invocation_id == key.invocation_id
        }) {
            return Err(RejectReason::ApprovalMismatch);
        }
        if self.invocations.keys().any(|existing| {
            existing.approval_digest == key.approval_digest
                && existing.invocation_id == key.invocation_id
        }) {
            return Err(RejectReason::AttemptMismatch);
        }
        Err(RejectReason::UnknownOrStaleInvocation)
    }

    fn escalate_health(&mut self, attempt_id: &str, next: TrialHealth) {
        let current = self.trial_health(attempt_id);
        self.attempt_health
            .insert(attempt_id.to_owned(), current.escalate(next));
    }
}

fn validate_launch_fields(
    approved: &ApprovedInvocation,
    request: &LaunchRequest,
) -> Result<(), RejectReason> {
    if request.executable != approved.executable {
        return Err(RejectReason::ExecutableMismatch);
    }
    if request.argv0 != approved.argv0 {
        return Err(RejectReason::Argv0Mismatch);
    }
    if request.args != approved.args {
        return Err(RejectReason::ArgsMismatch);
    }
    if request.env != approved.env {
        return Err(RejectReason::EnvMismatch);
    }
    if request.cwd != approved.cwd {
        return Err(RejectReason::CwdMismatch);
    }
    if !matches!(approved.process_group, ProcessGroupPolicy::NewGroup)
        || !matches!(request.process_group, ProcessGroupAction::NewGroup)
    {
        return Err(RejectReason::ProcessGroupNotNew);
    }
    if !matches!(approved.signal_mask, SignalMaskPolicy::StandardDefault)
        || !matches!(request.signal_mask, SignalMaskAction::StandardDefault)
    {
        return Err(RejectReason::SignalMaskNotStandard);
    }
    if !request.stdio.enforced_before_exec {
        return Err(RejectReason::StdioNotEnforced);
    }
    if !request.stdio.matches_policy(&approved.stdio) {
        return Err(RejectReason::StdioMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPROVAL_A: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const APPROVAL_B: &str = "2222222222222222222222222222222222222222222222222222222222222222";

    fn key(attempt_id: &str, approval_digest: &str, invocation_id: &str) -> InvocationKey {
        InvocationKey {
            attempt_id: attempt_id.into(),
            approval_digest: approval_digest.into(),
            invocation_id: invocation_id.into(),
        }
    }

    fn approved_for(key: &InvocationKey) -> ApprovedInvocation {
        ApprovedInvocation {
            key: key.clone(),
            executable: "/nix/store/dune-3.21.1/bin/cpp".into(),
            argv0: "cpp".into(),
            args: vec!["-P".into(), "containers.pp.ml".into()],
            env: BTreeMap::from([("LC_ALL".into(), "C".into())]),
            cwd: "/work/containers".into(),
            stdio: StdioPolicy {
                stdin: FdAction::DevNull,
                stdout: FdAction::Pipe,
                stderr: FdAction::Pipe,
            },
            process_group: ProcessGroupPolicy::NewGroup,
            signal_mask: SignalMaskPolicy::StandardDefault,
        }
    }

    fn request_from(approved: &ApprovedInvocation) -> LaunchRequest {
        LaunchRequest {
            key: approved.key.clone(),
            executable: approved.executable.clone(),
            argv0: approved.argv0.clone(),
            args: approved.args.clone(),
            env: approved.env.clone(),
            cwd: approved.cwd.clone(),
            stdio: StdioAction {
                stdin: approved.stdio.stdin.clone(),
                stdout: approved.stdio.stdout.clone(),
                stderr: approved.stdio.stderr.clone(),
                enforced_before_exec: true,
            },
            process_group: ProcessGroupAction::NewGroup,
            signal_mask: SignalMaskAction::StandardDefault,
        }
    }

    fn complete_exit(code: i32) -> ExitObservation {
        ExitObservation {
            exit_code: code,
            wall_time_ns: 1_500_000,
            user_time_ns: 900_000,
            sys_time_ns: 200_000,
            complete: true,
        }
    }

    fn clean_cleanup() -> CleanupReport {
        CleanupReport {
            group_empty: true,
            cgroup_empty: true,
            descendants_remaining: 0,
            error: None,
        }
    }

    #[test]
    fn root_adr0458_a1_waits_for_the_authorized_preprocessor() {
        // Pure-Rust state-machine contract test; live Linux guest, Dune 3.21.1,
        // SELinux enforcing, and cgroup v2 reclaim E2E remain unrun.
        let k = key("attempt-1", APPROVAL_A, "inv-preprocess-1");
        let approved = approved_for(&k);
        let request = request_from(&approved);
        let ownership = KernelOwnership { pid: 410, pgid: 410 };
        let reference = b"(* preprocessed containers output *)\n".to_vec();

        let ledger = BrokerLedger::new()
            .authorize_and_launch("attempt-1", &approved, &request, ownership)
            .unwrap();
        assert_eq!(ledger.launch_count(), 1);
        assert!(ledger.is_running(&k));

        let ledger = ledger
            .buffer_output("attempt-1", &k, reference.clone())
            .unwrap();
        assert_eq!(
            ledger.take_output_for_comparison("attempt-1", &k),
            Err(RejectReason::OutputNotReady)
        );
        assert!(ledger.notifications().is_empty());

        let (ledger, directive) = ledger
            .record_exit("attempt-1", &k, complete_exit(0))
            .unwrap();
        assert!(directive.is_none());
        assert!(ledger.is_awaiting_cleanup(&k));
        // Dune is not notified and output is not promoted until cleanup passes.
        assert!(ledger.notifications().is_empty());
        assert_eq!(
            ledger.take_output_for_comparison("attempt-1", &k),
            Err(RejectReason::OutputNotReady)
        );

        let (ledger, notification) = ledger
            .verify_cleanup("attempt-1", &k, &clean_cleanup())
            .unwrap();
        assert_eq!(
            notification,
            DuneNotification::NormalExit {
                key: k.clone(),
                exit: complete_exit(0),
            }
        );
        assert_eq!(ledger.notifications().len(), 1);
        assert!(ledger.is_terminal(&k));
        assert_eq!(ledger.trial_health("attempt-1"), TrialHealth::Ok);

        let (ledger, promoted) = ledger.take_output_for_comparison("attempt-1", &k).unwrap();
        assert_eq!(promoted, reference);
        assert_eq!(
            ledger.take_output_for_comparison("attempt-1", &k),
            Err(RejectReason::AlreadyPromoted)
        );
    }

    #[test]
    fn root_adr0458_a2_rejects_wrong_invocations_before_launch() {
        // Pure-Rust state-machine contract test; live Linux guest, Dune 3.21.1,
        // SELinux enforcing, and cgroup v2 reclaim E2E remain unrun.
        let k = key("attempt-1", APPROVAL_A, "inv-1");
        let approved = approved_for(&k);
        let ownership = KernelOwnership { pid: 500, pgid: 500 };
        let empty = BrokerLedger::new();

        // One extra argument rejected before launch.
        let mut extra_arg = request_from(&approved);
        extra_arg.args.push("--extra".into());
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &extra_arg, ownership),
            Err(RejectReason::ArgsMismatch)
        );

        // Non-new process group rejected before launch.
        let mut join_existing = request_from(&approved);
        join_existing.process_group = ProcessGroupAction::JoinExisting(123);
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &join_existing, ownership),
            Err(RejectReason::ProcessGroupNotNew)
        );
        let mut inherit_group = request_from(&approved);
        inherit_group.process_group = ProcessGroupAction::Inherit;
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &inherit_group, ownership),
            Err(RejectReason::ProcessGroupNotNew)
        );

        // Non-standard or unsupported signal mask rejected before launch.
        let mut custom_mask = request_from(&approved);
        custom_mask.signal_mask = SignalMaskAction::Custom(vec!["SIGTERM".into()]);
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &custom_mask, ownership),
            Err(RejectReason::SignalMaskNotStandard)
        );
        let mut unsupported_mask = request_from(&approved);
        unsupported_mask.signal_mask = SignalMaskAction::Unsupported;
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &unsupported_mask, ownership),
            Err(RejectReason::SignalMaskNotStandard)
        );

        // Unenforced or mismatched stdio rejected before launch.
        let mut unenforced_stdio = request_from(&approved);
        unenforced_stdio.stdio.enforced_before_exec = false;
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &unenforced_stdio, ownership),
            Err(RejectReason::StdioNotEnforced)
        );
        let mut bad_stdio = request_from(&approved);
        bad_stdio.stdio.stderr = FdAction::DevNull;
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_stdio, ownership),
            Err(RejectReason::StdioMismatch)
        );

        // Mismatched executable, argv0, env, cwd, approval, and attempt.
        let mut bad_exec = request_from(&approved);
        bad_exec.executable = "/bin/sh".into();
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_exec, ownership),
            Err(RejectReason::ExecutableMismatch)
        );
        let mut bad_argv0 = request_from(&approved);
        bad_argv0.argv0 = "sh".into();
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_argv0, ownership),
            Err(RejectReason::Argv0Mismatch)
        );
        let mut bad_env = request_from(&approved);
        bad_env.env.insert("EXTRA".into(), "1".into());
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_env, ownership),
            Err(RejectReason::EnvMismatch)
        );
        let mut bad_cwd = request_from(&approved);
        bad_cwd.cwd = "/tmp".into();
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_cwd, ownership),
            Err(RejectReason::CwdMismatch)
        );
        let mut bad_approval = request_from(&approved);
        bad_approval.key.approval_digest = APPROVAL_B.into();
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &bad_approval, ownership),
            Err(RejectReason::ApprovalMismatch)
        );
        let mut invalid_digest = request_from(&approved);
        invalid_digest.key.approval_digest = "not-a-sha256".into();
        assert_eq!(
            empty.authorize_and_launch("attempt-1", &approved, &invalid_digest, ownership),
            Err(RejectReason::InvalidKey("approval_digest"))
        );
        assert_eq!(
            empty.authorize_and_launch("attempt-2", &approved, &request_from(&approved), ownership),
            Err(RejectReason::AttemptMismatch)
        );
        assert_eq!(
            empty.authorize_and_launch(
                "attempt-1",
                &approved,
                &request_from(&approved),
                KernelOwnership { pid: 500, pgid: 499 }
            ),
            Err(RejectReason::InvalidKernelOwnership)
        );
        assert_eq!(
            empty.authorize_and_launch(
                "attempt-1",
                &approved,
                &request_from(&approved),
                KernelOwnership { pid: 0, pgid: 0 }
            ),
            Err(RejectReason::InvalidKernelOwnership)
        );
        assert_eq!(empty.launch_count(), 0);

        // Two distinct attempts may observe identical raw PID/PGID values;
        // cross-attempt, stale, wrong-approval, out-of-order, and duplicate
        // notifications must not complete or cancel the authorized invocation.
        let k2 = key("attempt-2", APPROVAL_A, "inv-1");
        let approved2 = approved_for(&k2);
        let ledger = empty
            .authorize_and_launch("attempt-1", &approved, &request_from(&approved), ownership)
            .unwrap()
            .authorize_and_launch("attempt-2", &approved2, &request_from(&approved2), ownership)
            .unwrap();
        assert_eq!(ledger.launch_count(), 2);

        // Reusing invocation_id within the same attempt is rejected.
        let mut dup_approved = approved_for(&key("attempt-1", APPROVAL_B, "inv-1"));
        dup_approved.executable = approved.executable.clone();
        assert_eq!(
            ledger.authorize_and_launch(
                "attempt-1",
                &dup_approved,
                &request_from(&dup_approved),
                KernelOwnership { pid: 501, pgid: 501 }
            ),
            Err(RejectReason::DuplicateInvocation)
        );

        assert_eq!(
            ledger.record_exit("attempt-2", &k, complete_exit(0)),
            Err(RejectReason::AttemptMismatch)
        );
        assert_eq!(
            ledger.request_cancel("attempt-2", &k),
            Err(RejectReason::AttemptMismatch)
        );
        assert_eq!(
            ledger.record_exit(
                "attempt-1",
                &key("attempt-1", APPROVAL_B, "inv-1"),
                complete_exit(0)
            ),
            Err(RejectReason::ApprovalMismatch)
        );
        assert_eq!(
            ledger.record_exit(
                "attempt-1",
                &key("attempt-1", APPROVAL_A, "stale-inv"),
                complete_exit(0)
            ),
            Err(RejectReason::UnknownOrStaleInvocation)
        );
        assert_eq!(
            ledger.verify_cleanup("attempt-1", &k, &clean_cleanup()),
            Err(RejectReason::OutOfOrderNotification)
        );
        assert!(ledger.is_running(&k));
        assert!(ledger.is_running(&k2));
        assert!(ledger.notifications().is_empty());

        // Cancel attempt-2; attempt-1 stays running even with matching PID/PGID.
        let (ledger, directive) = ledger.request_cancel("attempt-2", &k2).unwrap();
        assert_eq!(directive.key, k2);
        assert_eq!(directive.pgid, ownership.pgid);
        assert!(ledger.is_running(&k));

        // Duplicate exit and cleanup notifications are rejected.
        let (ledger, _) = ledger
            .record_exit("attempt-1", &k, complete_exit(0))
            .unwrap();
        assert_eq!(
            ledger.record_exit("attempt-1", &k, complete_exit(0)),
            Err(RejectReason::DuplicateNotification)
        );
        let (ledger, _) = ledger
            .verify_cleanup("attempt-1", &k, &clean_cleanup())
            .unwrap();
        assert_eq!(
            ledger.record_exit("attempt-1", &k, complete_exit(0)),
            Err(RejectReason::DuplicateNotification)
        );
        assert_eq!(
            ledger.verify_cleanup("attempt-1", &k, &clean_cleanup()),
            Err(RejectReason::DuplicateNotification)
        );
        assert_eq!(ledger.notifications().len(), 1);
    }

    #[test]
    fn root_adr0458_a3_discards_output_on_cancel_or_failed_cleanup() {
        // Pure-Rust state-machine contract test; live Linux guest, Dune 3.21.1,
        // SELinux enforcing, and cgroup v2 reclaim E2E remain unrun.
        let payload = b"partial output that must not be adopted\n".to_vec();
        let leaked_cleanup = CleanupReport {
            group_empty: true,
            cgroup_empty: false,
            descendants_remaining: 1,
            error: None,
        };

        // 1. Valid cancel with verified empty cleanup discards output without
        // requiring guest stop.
        let k_cancel = key("attempt-cancel", APPROVAL_A, "inv-1");
        let a_cancel = approved_for(&k_cancel);
        let ledger = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-cancel",
                &a_cancel,
                &request_from(&a_cancel),
                KernelOwnership { pid: 601, pgid: 601 },
            )
            .unwrap()
            .buffer_output("attempt-cancel", &k_cancel, payload.clone())
            .unwrap();
        let (ledger, directive) = ledger.request_cancel("attempt-cancel", &k_cancel).unwrap();
        assert_eq!(directive.pgid, 601);
        assert!(directive.cgroup_reclaim);
        let (ledger, note) = ledger
            .verify_cleanup("attempt-cancel", &k_cancel, &clean_cleanup())
            .unwrap();
        assert_eq!(
            note,
            DuneNotification::Stopped {
                key: k_cancel.clone(),
                reason: StopReason::Cancelled,
            }
        );
        assert_eq!(ledger.trial_health("attempt-cancel"), TrialHealth::Failed);
        assert!(matches!(
            ledger.take_output_for_comparison("attempt-cancel", &k_cancel),
            Err(RejectReason::TrialNotHealthy(TrialHealth::Failed))
        ));

        // 2. Cancel arriving after normal exit observed but before cleanup
        // verified prevents output promotion.
        let k_race = key("attempt-race", APPROVAL_A, "inv-1");
        let a_race = approved_for(&k_race);
        let (ledger, _) = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-race",
                &a_race,
                &request_from(&a_race),
                KernelOwnership { pid: 602, pgid: 602 },
            )
            .unwrap()
            .buffer_output("attempt-race", &k_race, payload.clone())
            .unwrap()
            .record_exit("attempt-race", &k_race, complete_exit(0))
            .unwrap();
        let (ledger, _) = ledger.request_cancel("attempt-race", &k_race).unwrap();
        let (ledger, note) = ledger
            .verify_cleanup("attempt-race", &k_race, &clean_cleanup())
            .unwrap();
        assert_eq!(
            note,
            DuneNotification::Stopped {
                key: k_race.clone(),
                reason: StopReason::Cancelled,
            }
        );
        assert!(
            ledger
                .take_output_for_comparison("attempt-race", &k_race)
                .is_err()
        );

        // 3. Timeout with verified empty cleanup discards output.
        let k_timeout = key("attempt-timeout", APPROVAL_A, "inv-1");
        let a_timeout = approved_for(&k_timeout);
        let ledger = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-timeout",
                &a_timeout,
                &request_from(&a_timeout),
                KernelOwnership { pid: 603, pgid: 603 },
            )
            .unwrap()
            .buffer_output("attempt-timeout", &k_timeout, payload.clone())
            .unwrap();
        let (ledger, _) = ledger.on_timeout("attempt-timeout", &k_timeout).unwrap();
        let (ledger, note) = ledger
            .verify_cleanup("attempt-timeout", &k_timeout, &clean_cleanup())
            .unwrap();
        assert_eq!(
            note,
            DuneNotification::Stopped {
                key: k_timeout.clone(),
                reason: StopReason::TimedOut,
            }
        );
        assert_eq!(ledger.trial_health("attempt-timeout"), TrialHealth::Failed);

        // 4. Normal exit followed by failed cleanup (remaining descendants)
        // discards output and marks GuestStopRequired.
        let k_leak = key("attempt-leak", APPROVAL_A, "inv-1");
        let a_leak = approved_for(&k_leak);
        let (ledger, _) = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-leak",
                &a_leak,
                &request_from(&a_leak),
                KernelOwnership { pid: 604, pgid: 604 },
            )
            .unwrap()
            .buffer_output("attempt-leak", &k_leak, payload.clone())
            .unwrap()
            .record_exit("attempt-leak", &k_leak, complete_exit(0))
            .unwrap();
        let (ledger, note) = ledger
            .verify_cleanup("attempt-leak", &k_leak, &leaked_cleanup)
            .unwrap();
        assert!(matches!(
            note,
            DuneNotification::Failed {
                guest_stop_required: true,
                reason: FailureReason::CleanupFailed(_),
                ..
            }
        ));
        assert_eq!(
            ledger.trial_health("attempt-leak"),
            TrialHealth::GuestStopRequired
        );
        assert_eq!(
            ledger.take_output_for_comparison("attempt-leak", &k_leak),
            Err(RejectReason::TrialNotHealthy(TrialHealth::GuestStopRequired))
        );

        // 5. Disconnect marks only the disconnected attempt GuestStopRequired
        // and leaves other attempts untouched.
        let k_ok = key("attempt-healthy", APPROVAL_A, "inv-1");
        let a_ok = approved_for(&k_ok);
        let k_disc = key("attempt-disc", APPROVAL_A, "inv-1");
        let a_disc = approved_for(&k_disc);
        let ledger = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-healthy",
                &a_ok,
                &request_from(&a_ok),
                KernelOwnership { pid: 605, pgid: 605 },
            )
            .unwrap()
            .buffer_output("attempt-healthy", &k_ok, b"good\n".to_vec())
            .unwrap()
            .authorize_and_launch(
                "attempt-disc",
                &a_disc,
                &request_from(&a_disc),
                KernelOwnership { pid: 606, pgid: 606 },
            )
            .unwrap()
            .buffer_output("attempt-disc", &k_disc, payload.clone())
            .unwrap();
        let (ledger, emitted) = ledger.on_disconnect("attempt-disc").unwrap();
        assert_eq!(emitted.len(), 1);
        assert!(matches!(
            &emitted[0],
            DuneNotification::Failed {
                key,
                reason: FailureReason::Disconnected,
                guest_stop_required: true,
            } if key == &k_disc
        ));
        assert_eq!(
            ledger.trial_health("attempt-disc"),
            TrialHealth::GuestStopRequired
        );
        assert_eq!(ledger.trial_health("attempt-healthy"), TrialHealth::Ok);
        assert_eq!(
            ledger.authorize_and_launch(
                "attempt-disc",
                &approved_for(&key("attempt-disc", APPROVAL_A, "inv-2")),
                &request_from(&approved_for(&key("attempt-disc", APPROVAL_A, "inv-2"))),
                KernelOwnership { pid: 607, pgid: 607 },
            ),
            Err(RejectReason::AttemptDisconnected)
        );
        assert!(ledger.is_running(&k_ok));

        // 6. Incomplete wait result triggers stop/cleanup and discards output.
        let k_inc = key("attempt-incomplete", APPROVAL_A, "inv-1");
        let a_inc = approved_for(&k_inc);
        let incomplete = ExitObservation {
            complete: false,
            ..complete_exit(0)
        };
        let (ledger, directive) = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-incomplete",
                &a_inc,
                &request_from(&a_inc),
                KernelOwnership { pid: 608, pgid: 608 },
            )
            .unwrap()
            .buffer_output("attempt-incomplete", &k_inc, payload.clone())
            .unwrap()
            .record_exit("attempt-incomplete", &k_inc, incomplete)
            .unwrap();
        assert!(directive.is_some());
        let (ledger, note) = ledger
            .verify_cleanup("attempt-incomplete", &k_inc, &clean_cleanup())
            .unwrap();
        assert!(matches!(
            note,
            DuneNotification::Failed {
                reason: FailureReason::IncompleteWait,
                guest_stop_required: false,
                ..
            }
        ));
        assert_eq!(
            ledger.trial_health("attempt-incomplete"),
            TrialHealth::Failed
        );

        // 7. Non-zero exit notifies Dune once and discards output.
        let k_nz = key("attempt-nonzero", APPROVAL_A, "inv-1");
        let a_nz = approved_for(&k_nz);
        let (ledger, _) = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-nonzero",
                &a_nz,
                &request_from(&a_nz),
                KernelOwnership { pid: 609, pgid: 609 },
            )
            .unwrap()
            .buffer_output("attempt-nonzero", &k_nz, payload)
            .unwrap()
            .record_exit("attempt-nonzero", &k_nz, complete_exit(2))
            .unwrap();
        let (ledger, note) = ledger
            .verify_cleanup("attempt-nonzero", &k_nz, &clean_cleanup())
            .unwrap();
        assert!(matches!(note, DuneNotification::NonZeroExit { .. }));
        assert_eq!(ledger.trial_health("attempt-nonzero"), TrialHealth::Failed);

        // 8. A later failure in the same attempt blocks adoption of an earlier
        // clean invocation's buffered output (trial-end gate).
        let k_first = key("attempt-mixed", APPROVAL_A, "inv-1");
        let a_first = approved_for(&k_first);
        let k_second = key("attempt-mixed", APPROVAL_A, "inv-2");
        let a_second = approved_for(&k_second);
        let (ledger, _) = BrokerLedger::new()
            .authorize_and_launch(
                "attempt-mixed",
                &a_first,
                &request_from(&a_first),
                KernelOwnership { pid: 610, pgid: 610 },
            )
            .unwrap()
            .buffer_output("attempt-mixed", &k_first, b"ok\n".to_vec())
            .unwrap()
            .record_exit("attempt-mixed", &k_first, complete_exit(0))
            .unwrap();
        let (ledger, _) = ledger
            .verify_cleanup("attempt-mixed", &k_first, &clean_cleanup())
            .unwrap();
        let (ledger, _) = ledger
            .authorize_and_launch(
                "attempt-mixed",
                &a_second,
                &request_from(&a_second),
                KernelOwnership { pid: 611, pgid: 611 },
            )
            .unwrap()
            .request_cancel("attempt-mixed", &k_second)
            .unwrap();
        let (ledger, _) = ledger
            .verify_cleanup("attempt-mixed", &k_second, &leaked_cleanup)
            .unwrap();
        assert_eq!(
            ledger.trial_health("attempt-mixed"),
            TrialHealth::GuestStopRequired
        );
        assert_eq!(
            ledger.take_output_for_comparison("attempt-mixed", &k_first),
            Err(RejectReason::TrialNotHealthy(TrialHealth::GuestStopRequired))
        );
    }
}
