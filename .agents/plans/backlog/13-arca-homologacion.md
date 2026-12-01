# 13 — Integrate WSAA / WSFEv1 in homologación

Status: proposed. Depends on 11; use 12's correction cases before finishing returns integration. Never use production credentials to complete this ticket.

## Checkpoint A — Verify the contract and choose dependencies

Review and record official document versions, URLs and access dates. The brief's research date is 2026-11-04; this plan does not reverify its regulatory claims.

- [WSAA](https://www.arca.gob.ar/ws/documentacion/wsaa.asp), [certificates](https://www.arca.gob.ar/ws/documentacion/certificados.asp), [WSFEv1 downloads](https://www.arca.gob.ar/ws/documentacion/ws-factura-electronica.asp) and the [official developer manual](https://www.arca.gob.ar/fe/ayuda/documentos/wsfev1-RG-4291.pdf).
- Confirm homologación endpoints/WSDLs, service identifiers, certificate provisioning, signed authentication request format, ticket lifetime/clock requirements and error taxonomy.
- Confirm Factura C fields, consumer identification rules, monetary/rounding representation, dates, voucher identities, credit-note associations and response semantics. Cash/Card/MP labels are local business data, not invented WSFE codes.
- Specify FECompConsultar and FECompUltimoAutorizado behavior and evidence needed after an ambiguous dispatch. Last-authorized alone does not prove our exact intended invoice exists; compare consulted identity and relevant amounts/recipient/request data. Unexpected numbering or mismatched records block issuance for that series pending resolution.
- Use the [electronic duplicates review](../../../docs/electronic-duplicates.md), and recheck its sources. Its open questions affect what must be saved before sending. Verify how to invoice free items, which checkout allows.
- Compare existing Rust ARCA crates with a small adapter using maintained HTTPS/XML/CMS dependencies. Evaluate supported methods, current SOAP contract, secret handling, timeout/lookup control, licensing, maintenance, platform builds and testability. Adopt a crate only if it preserves 11's orchestration. Never build custom crypto or accept invalid TLS certificates. Record a short dependency decision; do not build a general SOAP framework.

- **Before any real request:** stop two app processes from invoicing from one database. The current lock covers only one process, so a second could look up a request that the first is still sending, find nothing and send it again.
- `LookupOutcome::NotFound` allows another request. Return it only if ARCA's contract makes the result conclusive, including for requests that are still in progress or arrive late. Otherwise return `Unavailable`. An attempt number is not a voucher number; add voucher numbering and one-at-a-time issuing for each series here.

### Moved from ticket 11

Build these once the "before ticket 11" questions in [electronic duplicates](../../../docs/electronic-duplicates.md#pending) are answered, and **before any real or homologación invoice request**:
- Optional buyer details at checkout, with "Consumidor final" when blank. Save them with the sale. They are personal data: keep them out of logs and fixtures.
- Immutable snapshots of the seller, buyer, unit of measure, tax values, currency and voucher identity, saved before dispatch. The current request holds only the order ID, attempt and total. Do not hard-code the buyer-identification threshold.

## Checkpoint B — WSAA and read-only service calls

Keep signing/authentication/TLS/XML in an adapter, not Inventory or Iced. Secrets live in host-protected storage outside the repo; distinguish test/production configuration and prevent accidental environment crossover. Handle clock skew, ticket expiry, renewal concurrency and certificate-expiry warnings. Bound network duration and XML parsing/resource use. Redact tickets, keys and identifying payloads from logs.

Prove authentication plus harmless parameter/read-only calls in homologación, using locally supplied test credentials. Fixture tests need no credentials or Internet. Missing credentials skip only explicit external tests, not unit tests. Do not store identifying requests in checked-in fixtures.

## Checkpoint C — Issue, reconcile and correct

- Prepare and journal exact Factura C requests before dispatch. Serialize issuance per taxpayer/point/type; reconcile any unresolved document before assigning/sending the next number. Check numbering on first use and recovery; never guess or overwrite an external invoice.
- Persist authorization identity, CAE/expiry, issue date, issuer/customer snapshots, exact request/response evidence and required archive inputs. Immutable authorized records cannot be changed by company-settings edits.
- Implement authoritative reconciliation through the existing durable work lifecycle. Timeout, malformed response, expired auth, service rejection and local failure after remote authorization are distinct cases. Do not auto-retry ambiguous authorization under a new identity.
- Cover externally issued Comprobantes en Línea records through an explicit linked manual reconciliation workflow. Separate registered point-of-sale configuration must be verified; do not fabricate WS evidence or authorize the same sale twice.
- Integrate credit-note authorization/read-back for 12 after verifying required original-document associations and amount limits.

## Acceptance

Deterministic mock/fixture tests cover XML namespaces/escaping, decimal precision, multiple error/observation responses, missing/mismatched authorization, timeout after accepted request, failed lookup, conflicting remote content, expired ticket, certificate error and crash before local outcome commit. All remain runnable offline.

Separately record redacted homologación evidence for Factura C authorization and consultation, last-authorized lookup, controlled rejection and credit-note linkage. Demonstrate a lost-response recovery with no second authorization. Run dependency checks and all three target builds; test credential/signing behavior on the actual deployment OS.

If credentials or taxpayer provisioning are unavailable, finish the local adapter tests and mark homologación blocked with exact human steps—never claim success. No CAEA, payment-provider API, hosted proxy or production enablement. Archive, invoice delivery and launch approval remain 14's gates.
