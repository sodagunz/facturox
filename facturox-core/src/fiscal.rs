//! Fiscal facts and status, kept out of Inventory. An intent is the obligation
//! to resolve an order's fiscal handling, not an invoice or a voucher number.
use crate::domain::PaymentMethod;
use std::future::Future;

/// Whether the app may start an invoice request without an operator.
///
/// The cash register is expected to issue and report cash sales, so sending
/// them here as well would invoice them twice. Cash needs an explicit request,
/// for when the register is down. This only decides who starts the request:
/// every order has an intent, and cash stays unresolved until there is proof.
#[must_use]
pub const fn sends_automatically(method: PaymentMethod) -> bool {
    match method {
        PaymentMethod::Cash => false,
        PaymentMethod::Card | PaymentMethod::Mp => true,
    }
}

/// Who issued an authorization. Only test results exist until ticket 13.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorizationSource {
    Fake,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    pub code: String,
    pub source: AuthorizationSource,
}
/// Identity and contents saved before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiscalRequest {
    pub order_id: String,
    /// Fiscal log position of this attempt. Not a voucher number.
    pub attempt: i64,
    pub total: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthorizeOutcome {
    Authorized(Authorization),
    /// Definitive refusal: no document exists.
    Rejected(String),
    /// Reliable evidence that the request never left this computer.
    NotSent(String),
    /// Anything else, including timeouts. A document may exist.
    Unknown(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupOutcome {
    Found(Authorization),
    /// Conclusive: this attempt has no document and never will. Anything less
    /// certain must be `Unavailable`, because this allows another attempt.
    NotFound,
    Unavailable(String),
    /// A document exists but does not match the saved request.
    Mismatch(String),
}
/// The invoice service. Called only outside database transactions.
pub trait FiscalService: Sync {
    fn authorize(&self, request: &FiscalRequest) -> impl Future<Output = AuthorizeOutcome> + Send;
    /// Must never issue a document.
    fn look_up(&self, request: &FiscalRequest) -> impl Future<Output = LookupOutcome> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FiscalStatus {
    /// Nothing is in progress and no document exists from this app.
    Pending {
        reason: Option<String>,
    },
    /// Saved before sending. After a restart, look it up before doing more.
    Dispatching {
        attempt: i64,
    },
    Uncertain {
        attempt: i64,
        reason: String,
    },
    NeedsAttention {
        attempt: i64,
        reason: String,
    },
    Rejected {
        reason: String,
    },
    Authorized(Authorization),
}
impl FiscalStatus {
    /// The attempt that may have produced a document and must be looked up.
    pub(crate) const fn open_attempt(&self) -> Option<i64> {
        match self {
            Self::Dispatching { attempt }
            | Self::Uncertain { attempt, .. }
            | Self::NeedsAttention { attempt, .. } => Some(*attempt),
            Self::Pending { .. } | Self::Rejected { .. } | Self::Authorized(_) => None,
        }
    }
    /// Whether an operator may start a request: cash that has no open attempt,
    /// or any order whose last request was definitively rejected.
    #[must_use]
    pub const fn can_send_manually(&self, method: PaymentMethod) -> bool {
        match self {
            Self::Pending { .. } => !sends_automatically(method),
            Self::Rejected { .. } => true,
            _ => false,
        }
    }
    pub(crate) const fn stage(&self, method: PaymentMethod) -> &'static str {
        match self {
            Self::Pending { .. } if !sends_automatically(method) => "cash_unconfirmed",
            // Open attempts are looked up automatically for every method.
            Self::Pending { .. }
            | Self::Dispatching { .. }
            | Self::Uncertain { .. }
            | Self::NeedsAttention { .. } => "queued",
            Self::Rejected { .. } => "rejected",
            Self::Authorized(_) => "authorized",
        }
    }
}

/// What must happen before a return's fiscal correction can be resolved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrectionStep {
    /// The original invoice has not been issued yet.
    WaitForInvoice,
    /// Cash: find out which document, if any, the register issued.
    ConfirmReceipt,
    /// The original result is unclear, conflicting or rejected.
    ResolveInvoice,
    /// This app has an approval for the original. Issuing is not available yet.
    CreditNote,
}
impl CorrectionStep {
    /// Choose the step from the original order. Only an authorized original can
    /// lead to a credit note; every other status must be resolved first.
    #[must_use]
    pub const fn next(original: &FiscalStatus, method: PaymentMethod) -> Self {
        match original {
            FiscalStatus::Pending { .. } if !sends_automatically(method) => Self::ConfirmReceipt,
            FiscalStatus::Pending { .. } => Self::WaitForInvoice,
            FiscalStatus::Dispatching { .. }
            | FiscalStatus::Uncertain { .. }
            | FiscalStatus::NeedsAttention { .. }
            | FiscalStatus::Rejected { .. } => Self::ResolveInvoice,
            FiscalStatus::Authorized(_) => Self::CreditNote,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FiscalEvent {
    /// A step for an order's own invoice. The order ID identifies its intent.
    Invoice { order_id: String, fact: FiscalFact },
    /// The obligation to resolve a return's fiscal correction. It is not a
    /// credit note, and it never changes the original invoice's status.
    FakeCreditNoteIssued {
        return_id: String,
        order_id: String,
        invoice_code: String,
    },
    CorrectionRecorded {
        return_id: String,
        order_id: String,
        /// Returned goods at the original prices. Zero if they were all free.
        value: i64,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FiscalFact {
    /// Recorded once for every committed order, whatever its payment method.
    IntentRecorded,
    /// The saved request. Its own log position is the attempt number.
    DispatchStarted {
        total: i64,
    },
    /// Never sent, or conclusively looked up as never issued.
    NotSent {
        attempt: i64,
        reason: String,
    },
    Uncertain {
        attempt: i64,
        reason: String,
    },
    NeedsAttention {
        attempt: i64,
        reason: String,
    },
    Rejected {
        attempt: i64,
        reason: String,
    },
    Authorized {
        attempt: i64,
        authorization: Authorization,
    },
}
impl FiscalFact {
    /// Whether this fact may follow the order's current status.
    pub(crate) fn follows(&self, previous: Option<&FiscalStatus>) -> bool {
        use FiscalStatus as Status;
        let Some(previous) = previous else {
            return *self == Self::IntentRecorded;
        };
        match self {
            Self::IntentRecorded => false,
            Self::DispatchStarted { .. } => {
                matches!(previous, Status::Pending { .. } | Status::Rejected { .. })
            }
            // Only the original response can reject or first become uncertain.
            Self::Rejected { attempt, .. } | Self::Uncertain { attempt, .. } => {
                matches!(previous, Status::Dispatching { attempt: open } if open == attempt)
            }
            // Conflicting evidence never becomes permission to send again.
            Self::NotSent { attempt, .. } | Self::NeedsAttention { attempt, .. } => {
                !matches!(previous, Status::NeedsAttention { .. })
                    && previous.open_attempt() == Some(*attempt)
            }
            Self::Authorized { attempt, .. } => previous.open_attempt() == Some(*attempt),
        }
    }
    /// The order's status once this fact is its latest one.
    pub(crate) fn status(&self, sequence: i64) -> FiscalStatus {
        match self {
            Self::IntentRecorded => FiscalStatus::Pending { reason: None },
            Self::DispatchStarted { .. } => FiscalStatus::Dispatching { attempt: sequence },
            Self::NotSent { reason, .. } => FiscalStatus::Pending {
                reason: Some(reason.clone()),
            },
            Self::Uncertain { attempt, reason } => FiscalStatus::Uncertain {
                attempt: *attempt,
                reason: reason.clone(),
            },
            Self::NeedsAttention { attempt, reason } => FiscalStatus::NeedsAttention {
                attempt: *attempt,
                reason: reason.clone(),
            },
            Self::Rejected { reason, .. } => FiscalStatus::Rejected {
                reason: reason.clone(),
            },
            Self::Authorized { authorization, .. } => {
                FiscalStatus::Authorized(authorization.clone())
            }
        }
    }
}
