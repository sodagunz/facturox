//! The persisted JSON contract, kept apart from domain types so that renaming a
//! domain field cannot change stored data. Decoding rejects unknown fields and
//! requires nullable keys to be present, so no recorded value is dropped.
use crate::{
    domain::{Command, Event, Order, OrderLine, PaymentMethod, Product, Return, ReturnLine},
    error::StorageError,
    fiscal::{Authorization, AuthorizationSource, FiscalEvent, FiscalFact},
};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};

/// `deserialize_with` disables Serde's "missing means None" default.
fn required_nullable<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredProduct {
    id: String,
    name: String,
    #[serde(deserialize_with = "required_nullable")]
    barcode: Option<String>,
    price: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredLine {
    product_id: String,
    name: String,
    unit_price: i64,
    quantity: i64,
}
#[derive(Serialize, Deserialize)]
enum StoredPaymentMethod {
    Cash,
    Card,
    Mp,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredOrder {
    id: String,
    lines: Vec<StoredLine>,
    payment_method: StoredPaymentMethod,
    created_at: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredReturnLine {
    product_id: String,
    resaleable: i64,
    damaged: i64,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredReturn {
    id: String,
    order_id: String,
    lines: Vec<StoredReturnLine>,
    reason: String,
    created_at: i64,
}
impl From<ReturnLine> for StoredReturnLine {
    fn from(line: ReturnLine) -> Self {
        let ReturnLine {
            product_id,
            resaleable,
            damaged,
        } = line;
        Self {
            product_id,
            resaleable,
            damaged,
        }
    }
}
impl From<StoredReturnLine> for ReturnLine {
    fn from(line: StoredReturnLine) -> Self {
        let StoredReturnLine {
            product_id,
            resaleable,
            damaged,
        } = line;
        Self {
            product_id,
            resaleable,
            damaged,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum StoredEvent {
    ProductCreated(StoredProduct),
    ProductQuantityAdjusted {
        product_id: String,
        delta: i64,
        #[serde(deserialize_with = "required_nullable")]
        reason: Option<String>,
    },
    OrderCommitted(StoredOrder),
    ReturnRecorded(StoredReturn),
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum StoredCommand {
    CreateProduct {
        product: StoredProduct,
        opening_quantity: i64,
    },
    AdjustProductQuantity {
        product_id: String,
        delta: i64,
        #[serde(deserialize_with = "required_nullable")]
        reason: Option<String>,
    },
    CommitOrder {
        id: String,
        lines: Vec<StoredLine>,
        payment_method: StoredPaymentMethod,
    },
    RecordReturn {
        id: String,
        order_id: String,
        lines: Vec<StoredReturnLine>,
        reason: String,
    },
}

#[derive(Serialize, Deserialize)]
enum StoredAuthorizationSource {
    Fake,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum StoredFiscalFact {
    IntentRecorded,
    DispatchStarted {
        total: i64,
    },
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
        code: String,
        source: StoredAuthorizationSource,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum StoredFiscalEvent {
    Invoice {
        order_id: String,
        fact: StoredFiscalFact,
    },
    FakeCreditNoteIssued {
        return_id: String,
        order_id: String,
        invoice_code: String,
    },
    CorrectionRecorded {
        return_id: String,
        order_id: String,
        value: i64,
    },
}

impl From<FiscalEvent> for StoredFiscalEvent {
    fn from(event: FiscalEvent) -> Self {
        let (order_id, fact) = match event {
            FiscalEvent::Invoice { order_id, fact } => (order_id, fact),
            FiscalEvent::FakeCreditNoteIssued {
                return_id,
                order_id,
                invoice_code,
            } => {
                return Self::FakeCreditNoteIssued {
                    return_id,
                    order_id,
                    invoice_code,
                };
            }
            FiscalEvent::CorrectionRecorded {
                return_id,
                order_id,
                value,
            } => {
                return Self::CorrectionRecorded {
                    return_id,
                    order_id,
                    value,
                };
            }
        };
        let fact = match fact {
            FiscalFact::IntentRecorded => StoredFiscalFact::IntentRecorded,
            FiscalFact::DispatchStarted { total } => StoredFiscalFact::DispatchStarted { total },
            FiscalFact::NotSent { attempt, reason } => {
                StoredFiscalFact::NotSent { attempt, reason }
            }
            FiscalFact::Uncertain { attempt, reason } => {
                StoredFiscalFact::Uncertain { attempt, reason }
            }
            FiscalFact::NeedsAttention { attempt, reason } => {
                StoredFiscalFact::NeedsAttention { attempt, reason }
            }
            FiscalFact::Rejected { attempt, reason } => {
                StoredFiscalFact::Rejected { attempt, reason }
            }
            FiscalFact::Authorized {
                attempt,
                authorization: Authorization { code, source },
            } => StoredFiscalFact::Authorized {
                attempt,
                code,
                source: match source {
                    AuthorizationSource::Fake => StoredAuthorizationSource::Fake,
                },
            },
        };
        Self::Invoice { order_id, fact }
    }
}
impl From<StoredFiscalEvent> for FiscalEvent {
    fn from(event: StoredFiscalEvent) -> Self {
        let (order_id, fact) = match event {
            StoredFiscalEvent::Invoice { order_id, fact } => (order_id, fact),
            StoredFiscalEvent::FakeCreditNoteIssued {
                return_id,
                order_id,
                invoice_code,
            } => {
                return Self::FakeCreditNoteIssued {
                    return_id,
                    order_id,
                    invoice_code,
                };
            }
            StoredFiscalEvent::CorrectionRecorded {
                return_id,
                order_id,
                value,
            } => {
                return Self::CorrectionRecorded {
                    return_id,
                    order_id,
                    value,
                };
            }
        };
        let fact = match fact {
            StoredFiscalFact::IntentRecorded => FiscalFact::IntentRecorded,
            StoredFiscalFact::DispatchStarted { total } => FiscalFact::DispatchStarted { total },
            StoredFiscalFact::NotSent { attempt, reason } => {
                FiscalFact::NotSent { attempt, reason }
            }
            StoredFiscalFact::Uncertain { attempt, reason } => {
                FiscalFact::Uncertain { attempt, reason }
            }
            StoredFiscalFact::NeedsAttention { attempt, reason } => {
                FiscalFact::NeedsAttention { attempt, reason }
            }
            StoredFiscalFact::Rejected { attempt, reason } => {
                FiscalFact::Rejected { attempt, reason }
            }
            StoredFiscalFact::Authorized {
                attempt,
                code,
                source,
            } => FiscalFact::Authorized {
                attempt,
                authorization: Authorization {
                    code,
                    source: match source {
                        StoredAuthorizationSource::Fake => AuthorizationSource::Fake,
                    },
                },
            },
        };
        Self::Invoice { order_id, fact }
    }
}
impl From<Product> for StoredProduct {
    fn from(product: Product) -> Self {
        let Product {
            id,
            name,
            barcode,
            price,
        } = product;
        Self {
            id,
            name,
            barcode,
            price,
        }
    }
}
impl From<StoredProduct> for Product {
    fn from(product: StoredProduct) -> Self {
        let StoredProduct {
            id,
            name,
            barcode,
            price,
        } = product;
        Self {
            id,
            name,
            barcode,
            price,
        }
    }
}
impl From<PaymentMethod> for StoredPaymentMethod {
    fn from(method: PaymentMethod) -> Self {
        match method {
            PaymentMethod::Cash => Self::Cash,
            PaymentMethod::Card => Self::Card,
            PaymentMethod::Mp => Self::Mp,
        }
    }
}
impl From<StoredPaymentMethod> for PaymentMethod {
    fn from(method: StoredPaymentMethod) -> Self {
        match method {
            StoredPaymentMethod::Cash => Self::Cash,
            StoredPaymentMethod::Card => Self::Card,
            StoredPaymentMethod::Mp => Self::Mp,
        }
    }
}
impl From<OrderLine> for StoredLine {
    fn from(line: OrderLine) -> Self {
        let OrderLine {
            product_id,
            name,
            unit_price,
            quantity,
        } = line;
        Self {
            product_id,
            name,
            unit_price,
            quantity,
        }
    }
}
impl From<StoredLine> for OrderLine {
    fn from(line: StoredLine) -> Self {
        let StoredLine {
            product_id,
            name,
            unit_price,
            quantity,
        } = line;
        Self {
            product_id,
            name,
            unit_price,
            quantity,
        }
    }
}
fn convert_lines<A, B: From<A>>(lines: Vec<A>) -> Vec<B> {
    lines.into_iter().map(B::from).collect()
}
impl From<Event> for StoredEvent {
    fn from(event: Event) -> Self {
        match event {
            Event::ProductCreated(product) => Self::ProductCreated(product.into()),
            Event::ProductQuantityAdjusted {
                product_id,
                delta,
                reason,
            } => Self::ProductQuantityAdjusted {
                product_id,
                delta,
                reason,
            },
            Event::OrderCommitted(Order {
                id,
                lines,
                payment_method,
                created_at,
            }) => Self::OrderCommitted(StoredOrder {
                id,
                lines: convert_lines(lines),
                payment_method: payment_method.into(),
                created_at,
            }),
            Event::ReturnRecorded(Return {
                id,
                order_id,
                lines,
                reason,
                created_at,
            }) => Self::ReturnRecorded(StoredReturn {
                id,
                order_id,
                lines: convert_lines(lines),
                reason,
                created_at,
            }),
        }
    }
}
impl From<StoredEvent> for Event {
    fn from(event: StoredEvent) -> Self {
        match event {
            StoredEvent::ProductCreated(product) => Self::ProductCreated(product.into()),
            StoredEvent::ProductQuantityAdjusted {
                product_id,
                delta,
                reason,
            } => Self::ProductQuantityAdjusted {
                product_id,
                delta,
                reason,
            },
            StoredEvent::OrderCommitted(StoredOrder {
                id,
                lines,
                payment_method,
                created_at,
            }) => Self::OrderCommitted(Order {
                id,
                lines: convert_lines(lines),
                payment_method: payment_method.into(),
                created_at,
            }),
            StoredEvent::ReturnRecorded(StoredReturn {
                id,
                order_id,
                lines,
                reason,
                created_at,
            }) => Self::ReturnRecorded(Return {
                id,
                order_id,
                lines: convert_lines(lines),
                reason,
                created_at,
            }),
        }
    }
}
impl From<Command> for StoredCommand {
    fn from(command: Command) -> Self {
        match command {
            Command::CreateProduct {
                product,
                opening_quantity,
            } => Self::CreateProduct {
                product: product.into(),
                opening_quantity,
            },
            Command::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            } => Self::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            },
            Command::CommitOrder {
                id,
                lines,
                payment_method,
            } => Self::CommitOrder {
                id,
                lines: convert_lines(lines),
                payment_method: payment_method.into(),
            },
            Command::RecordReturn {
                id,
                order_id,
                lines,
                reason,
            } => Self::RecordReturn {
                id,
                order_id,
                lines: convert_lines(lines),
                reason,
            },
        }
    }
}
impl From<StoredCommand> for Command {
    fn from(command: StoredCommand) -> Self {
        match command {
            StoredCommand::CreateProduct {
                product,
                opening_quantity,
            } => Self::CreateProduct {
                product: product.into(),
                opening_quantity,
            },
            StoredCommand::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            } => Self::AdjustProductQuantity {
                product_id,
                delta,
                reason,
            },
            StoredCommand::CommitOrder {
                id,
                lines,
                payment_method,
            } => Self::CommitOrder {
                id,
                lines: convert_lines(lines),
                payment_method: payment_method.into(),
            },
            StoredCommand::RecordReturn {
                id,
                order_id,
                lines,
                reason,
            } => Self::RecordReturn {
                id,
                order_id,
                lines: convert_lines(lines),
                reason,
            },
        }
    }
}

fn encode(value: &impl Serialize) -> Result<String, StorageError> {
    serde_json::to_string(value).map_err(|error| StorageError::Unavailable(error.to_string()))
}
fn decode<T: DeserializeOwned>(json: &str) -> Result<T, StorageError> {
    serde_json::from_str(json).map_err(|error| StorageError::Corrupt(error.to_string()))
}
pub fn encode_event(event: &Event) -> Result<String, StorageError> {
    encode(&StoredEvent::from(event.clone()))
}
pub fn decode_event(json: &str) -> Result<Event, StorageError> {
    decode::<StoredEvent>(json).map(Event::from)
}
pub fn encode_fiscal_event(event: &FiscalEvent) -> Result<String, StorageError> {
    encode(&StoredFiscalEvent::from(event.clone()))
}
pub fn decode_fiscal_event(json: &str) -> Result<FiscalEvent, StorageError> {
    decode::<StoredFiscalEvent>(json).map(FiscalEvent::from)
}
pub fn encode_command(command: &Command) -> Result<String, StorageError> {
    encode(&StoredCommand::from(command.clone()))
}
pub fn decode_command(json: &str) -> Result<Command, StorageError> {
    decode::<StoredCommand>(json).map(Command::from)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    reason = "Test failures should identify the failing setup operation."
)]
mod tests {
    use super::*;

    // Saved examples of the persisted contract. Changing one changes stored data.
    const EVENTS: [&str; 5] = [
        r#"{"ProductCreated":{"id":"p","name":"Tea","barcode":null,"price":100}}"#,
        r#"{"ProductCreated":{"id":"q","name":"Yerba","barcode":"779","price":250}}"#,
        r#"{"ProductQuantityAdjusted":{"product_id":"p","delta":-2,"reason":"Damaged"}}"#,
        r#"{"OrderCommitted":{"id":"o","lines":[{"product_id":"p","name":"Tea","unit_price":100,"quantity":2}],"payment_method":"Cash","created_at":1234}}"#,
        r#"{"ReturnRecorded":{"id":"r","order_id":"o","lines":[{"product_id":"p","resaleable":1,"damaged":0}],"reason":"Wrong item","created_at":1234}}"#,
    ];
    const COMMANDS: [&str; 4] = [
        r#"{"CreateProduct":{"product":{"id":"p","name":"Tea","barcode":null,"price":100},"opening_quantity":3}}"#,
        r#"{"AdjustProductQuantity":{"product_id":"p","delta":5,"reason":null}}"#,
        r#"{"CommitOrder":{"id":"o","lines":[{"product_id":"p","name":"Tea","unit_price":100,"quantity":2}],"payment_method":"Mp"}}"#,
        r#"{"RecordReturn":{"id":"r","order_id":"o","lines":[{"product_id":"p","resaleable":0,"damaged":2}],"reason":"Broken"}}"#,
    ];

    const FISCAL_EVENTS: [&str; 8] = [
        r#"{"Invoice":{"order_id":"o","fact":"IntentRecorded"}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"DispatchStarted":{"total":200}}}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"NotSent":{"attempt":2,"reason":"r"}}}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"Uncertain":{"attempt":2,"reason":"r"}}}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"NeedsAttention":{"attempt":2,"reason":"r"}}}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"Rejected":{"attempt":2,"reason":"r"}}}}"#,
        r#"{"Invoice":{"order_id":"o","fact":{"Authorized":{"attempt":2,"code":"FAKE-2","source":"Fake"}}}}"#,
        r#"{"CorrectionRecorded":{"return_id":"r","order_id":"o","value":100}}"#,
    ];

    #[test]
    fn saved_examples_decode_to_expected_values_and_encode_unchanged() {
        for json in EVENTS {
            assert_eq!(encode_event(&decode_event(json).unwrap()).unwrap(), json);
        }
        for json in COMMANDS {
            assert_eq!(
                encode_command(&decode_command(json).unwrap()).unwrap(),
                json
            );
        }
        assert_eq!(
            decode_event(EVENTS[3]).unwrap(),
            Event::OrderCommitted(Order {
                id: "o".into(),
                lines: vec![OrderLine {
                    product_id: "p".into(),
                    name: "Tea".into(),
                    unit_price: 100,
                    quantity: 2,
                }],
                payment_method: PaymentMethod::Cash,
                created_at: 1234,
            })
        );
    }

    /// Visit every JSON object, reporting its path.
    fn object_paths(value: &serde_json::Value, path: &str, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(map) => {
                found.push(path.to_owned());
                for (key, child) in map {
                    object_paths(child, &format!("{path}/{key}"), found);
                }
            }
            serde_json::Value::Array(items) => {
                for (index, child) in items.iter().enumerate() {
                    object_paths(child, &format!("{path}/{index}"), found);
                }
            }
            _ => {}
        }
    }
    fn assert_strict(json: &str, decodes: impl Fn(&str) -> bool) {
        let original: serde_json::Value = serde_json::from_str(json).unwrap();
        let mut paths = Vec::new();
        object_paths(&original, "", &mut paths);
        for path in paths {
            let object = |value: &mut serde_json::Value| {
                value
                    .pointer_mut(&path)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .clone()
            };
            let mut extra = original.clone();
            let fields = object(&mut extra);
            extra
                .pointer_mut(&path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("unexpected".into(), "value".into());
            assert!(!decodes(&extra.to_string()), "accepted {extra}");
            for key in fields.keys() {
                let mut missing = original.clone();
                missing
                    .pointer_mut(&path)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove(key);
                assert!(!decodes(&missing.to_string()), "accepted {missing}");
            }
        }
    }
    #[test]
    fn saved_fiscal_examples_are_stable_and_strict() {
        for json in FISCAL_EVENTS {
            let event = decode_fiscal_event(json).unwrap();
            assert_eq!(encode_fiscal_event(&event).unwrap(), json);
            assert_strict(json, |json| decode_fiscal_event(json).is_ok());
        }
        assert!(decode_fiscal_event(&FISCAL_EVENTS[6].replace("\"Fake\"", "\"Real\"")).is_err());
    }
    #[test]
    fn payment_methods_have_fixed_names_and_unknown_ones_are_rejected() {
        for (name, method) in [
            ("Cash", PaymentMethod::Cash),
            ("Card", PaymentMethod::Card),
            ("Mp", PaymentMethod::Mp),
        ] {
            let json = EVENTS[3].replace("Cash", name);
            let event = decode_event(&json).unwrap();
            assert!(
                matches!(&event, Event::OrderCommitted(order) if order.payment_method == method)
            );
            assert_eq!(encode_event(&event).unwrap(), json);
        }
        for invalid in [r#""Cheque""#, r#""cash""#, r#""""#, "null"] {
            assert!(decode_event(&EVENTS[3].replace(r#""Cash""#, invalid)).is_err());
            assert!(decode_command(&COMMANDS[2].replace(r#""Mp""#, invalid)).is_err());
        }
    }
    #[test]
    fn unknown_and_missing_fields_are_rejected_at_every_level() {
        for json in EVENTS {
            assert_strict(json, |json| decode_event(json).is_ok());
        }
        for json in COMMANDS {
            assert_strict(json, |json| decode_command(json).is_ok());
        }
    }
}
