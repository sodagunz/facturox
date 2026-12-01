//! One shop-wide aggregate. No persistence or UI dependencies.
use std::{
    collections::{BTreeMap, BTreeSet, btree_map},
    fmt,
};

/// A checked total exceeded the signed 64-bit centavo range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmountOverflow;
impl fmt::Display for AmountOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Order amount overflow")
    }
}
impl std::error::Error for AmountOverflow {}

/// Why a new command is not acceptable. The caller may correct and resubmit it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    InvalidTimestamp,
    InvalidProductId,
    InvalidProductName,
    NegativePriceOrQuantity,
    InvalidBarcode,
    DuplicateProduct,
    ZeroDelta,
    InvalidReason,
    UnknownProduct,
    QuantityOutOfRange,
    InvalidOrderId,
    EmptyOrder,
    DuplicateLine,
    StaleName,
    StalePrice,
    InsufficientQuantity,
    NonPositiveTotal,
    InvalidReturnId,
    InvalidReturnLines,
    NotInOrder,
    ExceedsReturnable,
    AmountOverflow,
}
impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidTimestamp => "Invalid recording timestamp",
            Self::InvalidProductId => "Invalid or duplicate product id",
            Self::InvalidProductName => {
                "Name must be trimmed, contain 1–200 characters, and have no control characters"
            }
            Self::NegativePriceOrQuantity => "Negative price or quantity",
            Self::InvalidBarcode => {
                "Barcode must be trimmed, contain 1–100 characters, and have no control characters"
            }
            Self::DuplicateProduct => "Duplicate name or barcode",
            Self::ZeroDelta => "Delta must be nonzero",
            Self::InvalidReason => {
                "Reason must be trimmed, contain 1–200 characters, and have no control characters"
            }
            Self::UnknownProduct => "Unknown product",
            Self::QuantityOutOfRange => "Quantity overflow or insufficient quantity",
            Self::InvalidOrderId => "Invalid order id",
            Self::EmptyOrder => "Order must contain lines",
            Self::DuplicateLine => "Duplicate product line",
            Self::StaleName => "Captured name does not match catalog",
            Self::StalePrice => "Captured quote does not match catalog",
            Self::InsufficientQuantity => "Insufficient quantity or nonpositive line",
            Self::NonPositiveTotal => "Order total must be greater than zero",
            Self::InvalidReturnId => "Invalid return id",
            Self::InvalidReturnLines => {
                "A return needs at least one product, each listed once with a positive quantity"
            }
            Self::NotInOrder => "A returned product is not in the original order",
            Self::ExceedsReturnable => "More units than the order has left to return",
            Self::AmountOverflow => "Order amount overflow",
        })
    }
}
impl std::error::Error for CommandError {}
impl From<AmountOverflow> for CommandError {
    fn from(_: AmountOverflow) -> Self {
        Self::AmountOverflow
    }
}

/// Why a recorded fact cannot follow the current state: the history is corrupt
/// or incompatible, which is never a correctable business rejection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventError {
    SequenceOverflow,
    InvalidProduct,
    DuplicateProduct,
    UnknownProduct,
    InvalidQuantity,
    InvalidOrder,
    InvalidOrderLine,
    InvalidReturn,
    AmountOverflow,
}
impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::SequenceOverflow => "Event sequence overflow",
            Self::InvalidProduct => "Invalid product fact",
            Self::DuplicateProduct => "Duplicate product identity",
            Self::UnknownProduct => "Unknown product",
            Self::InvalidQuantity => "Invalid quantity fact",
            Self::InvalidOrder => "Invalid order identity or timestamp",
            Self::InvalidOrderLine => "Invalid order line fact",
            Self::InvalidReturn => "Invalid return fact",
            Self::AmountOverflow => "Order amount overflow",
        })
    }
}
impl std::error::Error for EventError {}
impl From<AmountOverflow> for EventError {
    fn from(_: AmountOverflow) -> Self {
        Self::AmountOverflow
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub barcode: Option<String>,
    pub price: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderLine {
    pub product_id: String,
    pub name: String,
    pub unit_price: i64,
    pub quantity: i64,
}
/// How the customer pays. A label on the order, not proof that funds moved.
/// There is deliberately no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentMethod {
    Cash,
    Card,
    /// Mercado Pago.
    Mp,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub id: String,
    pub lines: Vec<OrderLine>,
    pub payment_method: PaymentMethod,
    /// Backend-recorded Unix epoch milliseconds; replay never reads a clock.
    pub created_at: i64,
}
/// Returned units of one product. Only resaleable units go back into stock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReturnLine {
    pub product_id: String,
    pub resaleable: i64,
    pub damaged: i64,
}
impl ReturnLine {
    /// Total returned units, or `None` unless they are valid and positive.
    #[must_use]
    pub fn quantity(&self) -> Option<i64> {
        if self.resaleable < 0 || self.damaged < 0 {
            return None;
        }
        self.resaleable
            .checked_add(self.damaged)
            .filter(|quantity| *quantity > 0)
    }
}
/// Goods returned from an order. It never changes the order, and it is neither
/// a refund nor a credit note. Prices always come from the original order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Return {
    pub id: String,
    pub order_id: String,
    pub lines: Vec<ReturnLine>,
    pub reason: String,
    /// Backend-recorded Unix epoch milliseconds; replay never reads a clock.
    pub created_at: i64,
}
fn are_valid_return_lines(lines: &[ReturnLine]) -> bool {
    let mut seen = BTreeSet::new();
    !lines.is_empty()
        && lines
            .iter()
            .all(|line| line.quantity().is_some() && seen.insert(&line.product_id))
}
/// How much of one order can still be returned. Commands and replay share it,
/// so both enforce the same limits.
#[derive(Debug, Clone)]
pub struct ReturnBalance<'a> {
    order: &'a Order,
    returned: BTreeMap<String, i64>,
}
impl<'a> ReturnBalance<'a> {
    #[must_use]
    pub const fn new(order: &'a Order) -> Self {
        Self {
            order,
            returned: BTreeMap::new(),
        }
    }
    /// Units left to return, or `None` if the product is not in the order.
    #[must_use]
    pub fn remaining(&self, product_id: &str) -> Option<i64> {
        let line = self
            .order
            .lines
            .iter()
            .find(|line| line.product_id == product_id)?;
        let returned = self.returned.get(product_id).copied().unwrap_or(0);
        line.quantity.checked_sub(returned)
    }
    /// Check a return against the order and its earlier returns.
    /// # Errors
    /// Rejects invalid lines, products not in the order and excess quantities.
    pub fn check(&self, lines: &[ReturnLine]) -> Result<(), CommandError> {
        require(
            are_valid_return_lines(lines),
            CommandError::InvalidReturnLines,
        )?;
        for line in lines {
            let remaining = self
                .remaining(&line.product_id)
                .ok_or(CommandError::NotInOrder)?;
            require(
                line.quantity()
                    .is_some_and(|quantity| quantity <= remaining),
                CommandError::ExceedsReturnable,
            )?;
        }
        Ok(())
    }
    /// Count a recorded return.
    /// # Errors
    /// Returns an error without changes if it does not belong to this order or
    /// exceeds what was left.
    pub fn record(&mut self, returned: &Return) -> Result<(), EventError> {
        require(
            returned.order_id == self.order.id && self.check(&returned.lines).is_ok(),
            EventError::InvalidReturn,
        )?;
        for line in &returned.lines {
            // `check` limits the sum to the quantity sold, so it cannot overflow.
            let total = self.returned.entry(line.product_id.clone()).or_default();
            *total = total.saturating_add(line.quantity().unwrap_or(0));
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Limits also depend on the original order and its earlier returns, which
    /// the application checks with [`ReturnBalance`].
    RecordReturn {
        id: String,
        order_id: String,
        lines: Vec<ReturnLine>,
        reason: String,
    },
    CreateProduct {
        product: Product,
        opening_quantity: i64,
    },
    AdjustProductQuantity {
        product_id: String,
        delta: i64,
        reason: Option<String>,
    },
    CommitOrder {
        id: String,
        lines: Vec<OrderLine>,
        payment_method: PaymentMethod,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    ProductCreated(Product),
    ProductQuantityAdjusted {
        product_id: String,
        delta: i64,
        reason: Option<String>,
    },
    OrderCommitted(Order),
    ReturnRecorded(Return),
}
/// Ordered historical fact and its application-assigned recording context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventEnvelope {
    /// Position in the event log, not a schema version.
    pub sequence: i64,
    pub operation_id: String,
    /// Unix epoch milliseconds, captured once per committed command batch.
    pub occurred_at: i64,
    pub event: Event,
}
/// State needed to decide commands. It changes only through [`Inventory::apply`].
/// Past orders are not held here: the application checks order ID uniqueness
/// against recorded history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    sequence: i64,
    products: BTreeMap<String, Product>,
    /// Available whole units (`ProductQuantity`) by product ID.
    quantities: BTreeMap<String, i64>,
}
fn require<E>(ok: bool, error: E) -> Result<(), E> {
    if ok { Ok(()) } else { Err(error) }
}
fn is_clean_text(value: &str, max_chars: usize) -> bool {
    !value.is_empty()
        && value.chars().count() <= max_chars
        && value.trim() == value
        && !value.chars().any(char::is_control)
}
fn order_total(lines: &[OrderLine]) -> Result<i64, AmountOverflow> {
    lines.iter().try_fold(0_i64, |total, line| {
        line.unit_price
            .checked_mul(line.quantity)
            .and_then(|amount| total.checked_add(amount))
            .ok_or(AmountOverflow)
    })
}
impl Order {
    /// Compute the total from the captured lines.
    /// # Errors
    /// Returns an error if a line amount or their sum overflows.
    pub fn total(&self) -> Result<i64, AmountOverflow> {
        order_total(&self.lines)
    }
    /// Value returned lines at this order's own prices. `None` if a product is
    /// not in the order, a quantity is invalid or the amount overflows.
    #[must_use]
    pub fn return_value(&self, lines: &[ReturnLine]) -> Option<i64> {
        lines.iter().try_fold(0_i64, |total, returned| {
            let line = self
                .lines
                .iter()
                .find(|line| line.product_id == returned.product_id)?;
            let amount = line.unit_price.checked_mul(returned.quantity()?)?;
            total.checked_add(amount)
        })
    }
}
impl Command {
    /// Validate acceptance against the current inventory without mutation.
    /// # Errors
    /// Rejects invalid identity, quantity, price, duplicate lines or arithmetic overflow.
    pub fn validate(&self, inventory: &Inventory) -> Result<(), CommandError> {
        match self {
            Self::CreateProduct {
                product,
                opening_quantity,
            } => {
                require(
                    !product.id.trim().is_empty() && !inventory.products.contains_key(&product.id),
                    CommandError::InvalidProductId,
                )?;
                require(
                    is_clean_text(&product.name, 200),
                    CommandError::InvalidProductName,
                )?;
                require(
                    product.price >= 0 && *opening_quantity >= 0,
                    CommandError::NegativePriceOrQuantity,
                )?;
                require(
                    product
                        .barcode
                        .as_ref()
                        .is_none_or(|b| is_clean_text(b, 100)),
                    CommandError::InvalidBarcode,
                )?;
                require(
                    !inventory.products.values().any(|p| {
                        p.name == product.name
                            || product.barcode.is_some() && p.barcode == product.barcode
                    }),
                    CommandError::DuplicateProduct,
                )?;
            }
            Self::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            } => {
                require(*delta != 0, CommandError::ZeroDelta)?;
                require(
                    reason
                        .as_ref()
                        .is_none_or(|reason| is_clean_text(reason, 200)),
                    CommandError::InvalidReason,
                )?;
                let quantity = inventory
                    .quantities
                    .get(product_id)
                    .ok_or(CommandError::UnknownProduct)?;
                require(
                    quantity.checked_add(*delta).is_some_and(|q| q >= 0),
                    CommandError::QuantityOutOfRange,
                )?;
            }
            Self::CommitOrder { id, lines, .. } => {
                require(!id.trim().is_empty(), CommandError::InvalidOrderId)?;
                require(!lines.is_empty(), CommandError::EmptyOrder)?;
                let mut seen = BTreeSet::new();
                for line in lines {
                    require(seen.insert(&line.product_id), CommandError::DuplicateLine)?;
                    let product = inventory
                        .products
                        .get(&line.product_id)
                        .ok_or(CommandError::UnknownProduct)?;
                    require(line.name == product.name, CommandError::StaleName)?;
                    require(line.unit_price == product.price, CommandError::StalePrice)?;
                    require(
                        line.quantity > 0
                            && inventory
                                .quantities
                                .get(&line.product_id)
                                .is_some_and(|q| *q >= line.quantity),
                        CommandError::InsufficientQuantity,
                    )?;
                }
                require(order_total(lines)? > 0, CommandError::NonPositiveTotal)?;
            }
            Self::RecordReturn {
                id,
                order_id,
                lines,
                reason,
            } => {
                validate_return(inventory, id, order_id, lines, reason)?;
            }
        }
        Ok(())
    }
}
fn validate_return(
    inventory: &Inventory,
    id: &str,
    order_id: &str,
    lines: &[ReturnLine],
    reason: &str,
) -> Result<(), CommandError> {
    require(!id.trim().is_empty(), CommandError::InvalidReturnId)?;
    require(!order_id.trim().is_empty(), CommandError::InvalidOrderId)?;
    require(is_clean_text(reason, 200), CommandError::InvalidReason)?;
    require(
        are_valid_return_lines(lines),
        CommandError::InvalidReturnLines,
    )?;
    for line in lines {
        let quantity = inventory
            .quantities
            .get(&line.product_id)
            .ok_or(CommandError::UnknownProduct)?;
        require(
            quantity.checked_add(line.resaleable).is_some(),
            CommandError::QuantityOutOfRange,
        )?;
    }
    Ok(())
}
impl Inventory {
    /// Position of the last applied event, or zero before the first.
    #[must_use]
    pub const fn sequence(&self) -> i64 {
        self.sequence
    }
    #[must_use]
    pub fn product(&self, id: &str) -> Option<&Product> {
        self.products.get(id)
    }
    pub fn products(&self) -> btree_map::Values<'_, String, Product> {
        self.products.values()
    }
    /// Available whole units, or `None` for an unknown product.
    #[must_use]
    pub fn quantity(&self, product_id: &str) -> Option<i64> {
        self.quantities.get(product_id).copied()
    }
    /// Decide without mutation using an explicit recording timestamp (Unix epoch milliseconds).
    /// # Errors
    /// Rejects invalid commands or negative timestamps without mutation.
    pub fn decide(&self, command: &Command, occurred_at: i64) -> Result<Vec<Event>, CommandError> {
        require(occurred_at >= 0, CommandError::InvalidTimestamp)?;
        command.validate(self)?;
        Ok(match command {
            Command::CreateProduct {
                product,
                opening_quantity,
            } => {
                let mut events = vec![Event::ProductCreated(product.clone())];
                if *opening_quantity != 0 {
                    events.push(Event::ProductQuantityAdjusted {
                        product_id: product.id.clone(),
                        delta: *opening_quantity,
                        reason: Some("Opening quantity".into()),
                    });
                }
                events
            }
            Command::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            } => {
                vec![Event::ProductQuantityAdjusted {
                    product_id: product_id.clone(),
                    delta: *delta,
                    reason: reason.clone(),
                }]
            }
            Command::CommitOrder {
                id,
                lines,
                payment_method,
            } => vec![Event::OrderCommitted(Order {
                id: id.clone(),
                lines: lines.clone(),
                payment_method: *payment_method,
                created_at: occurred_at,
            })],
            Command::RecordReturn {
                id,
                order_id,
                lines,
                reason,
            } => vec![Event::ReturnRecorded(Return {
                id: id.clone(),
                order_id: order_id.clone(),
                lines: lines.clone(),
                reason: reason.clone(),
                created_at: occurred_at,
            })],
        })
    }
    // Replay validates facts, not today's command admission or quote policy.
    fn validate_event(&self, event: &Event) -> Result<(), EventError> {
        match event {
            Event::ProductCreated(p) => {
                require(
                    !p.id.is_empty() && !self.products.contains_key(&p.id),
                    EventError::DuplicateProduct,
                )?;
                require(
                    !p.name.is_empty() && p.price >= 0,
                    EventError::InvalidProduct,
                )?;
                require(
                    !self.products.values().any(|existing| {
                        existing.name == p.name
                            || p.barcode.is_some() && existing.barcode == p.barcode
                    }),
                    EventError::DuplicateProduct,
                )?;
            }
            Event::ProductQuantityAdjusted {
                product_id, delta, ..
            } => {
                let q = self
                    .quantities
                    .get(product_id)
                    .ok_or(EventError::UnknownProduct)?;
                require(
                    *delta != 0 && q.checked_add(*delta).is_some_and(|value| value >= 0),
                    EventError::InvalidQuantity,
                )?;
            }
            Event::OrderCommitted(order) => {
                require(
                    !order.id.is_empty() && !order.lines.is_empty() && order.created_at >= 0,
                    EventError::InvalidOrder,
                )?;
                let mut seen = BTreeSet::new();
                for line in &order.lines {
                    require(
                        seen.insert(&line.product_id)
                            && self.products.contains_key(&line.product_id),
                        EventError::InvalidOrderLine,
                    )?;
                    require(
                        !line.name.is_empty() && line.unit_price >= 0 && line.quantity > 0,
                        EventError::InvalidOrderLine,
                    )?;
                    let q = self
                        .quantities
                        .get(&line.product_id)
                        .ok_or(EventError::UnknownProduct)?;
                    require(
                        q.checked_sub(line.quantity).is_some_and(|value| value >= 0),
                        EventError::InvalidQuantity,
                    )?;
                }
                order.total()?;
            }
            // The order's limits are checked separately with `ReturnBalance`.
            Event::ReturnRecorded(returned) => {
                require(
                    !returned.id.is_empty()
                        && !returned.order_id.is_empty()
                        && !returned.reason.is_empty()
                        && returned.created_at >= 0
                        && are_valid_return_lines(&returned.lines),
                    EventError::InvalidReturn,
                )?;
                for line in &returned.lines {
                    let quantity = self
                        .quantities
                        .get(&line.product_id)
                        .ok_or(EventError::UnknownProduct)?;
                    require(
                        quantity.checked_add(line.resaleable).is_some(),
                        EventError::InvalidQuantity,
                    )?;
                }
            }
        }
        Ok(())
    }
    /// Apply a validated event atomically, also checking replay invariants.
    /// # Errors
    /// Returns an error for corrupt or incompatible event contents.
    pub fn apply(&mut self, event: &Event) -> Result<(), EventError> {
        self.validate_event(event)?;
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(EventError::SequenceOverflow)?;
        match event {
            Event::ProductCreated(p) => {
                self.products.insert(p.id.clone(), p.clone());
                self.quantities.insert(p.id.clone(), 0);
            }
            Event::ProductQuantityAdjusted {
                product_id, delta, ..
            } => {
                let q = self
                    .quantities
                    .get_mut(product_id)
                    .ok_or(EventError::UnknownProduct)?;
                *q = q.checked_add(*delta).ok_or(EventError::InvalidQuantity)?;
            }
            Event::OrderCommitted(order) => {
                for line in &order.lines {
                    let q = self
                        .quantities
                        .get_mut(&line.product_id)
                        .ok_or(EventError::UnknownProduct)?;
                    *q = q
                        .checked_sub(line.quantity)
                        .ok_or(EventError::InvalidQuantity)?;
                }
            }
            Event::ReturnRecorded(returned) => {
                for line in &returned.lines {
                    let q = self
                        .quantities
                        .get_mut(&line.product_id)
                        .ok_or(EventError::UnknownProduct)?;
                    *q = q
                        .checked_add(line.resaleable)
                        .ok_or(EventError::InvalidQuantity)?;
                }
            }
        }
        self.sequence = sequence;
        Ok(())
    }
}
