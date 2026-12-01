# Electronic duplicates: what each sale must be able to archive

Checked 2026-12-01 against ARCA's online library. This is design research, not legal advice, and **not approval to launch**. Each section says whether it is verified text, interpretation or pending. Recheck it before [ticket 11](../.agents/plans/backlog/11-durable-recovery-and-fiscal-intent.md) and again before launch.

**Working assumption:** the shop must produce these duplicates. Design for that until the operator has written confirmation that it does not.

## Verified text

| Source | What it says |
|---|---|
| [RG 4290][4290] art. 10 | Those who choose web-service electronic originals (RG 4291 art. 6 b) **and** sell to final consumers in an activity listed in the annex are "automáticamente obligados a la emisión y almacenamiento de duplicados electrónicos". They must follow Title II, Chapters II–IV of RG 3685, except the enrolment procedure. |
| RG 4290 art. 11 | If noncompliance is detected, the agency may exclude the taxpayer from that method and require a new-technology fiscal controller. |
| RG 4290 art. 29 e) | The obligation applies from 2020-03-01. |
| [RG 4290 annex][4290a] (RG 4444 version) | Lists "Venta de productos alimentarios en general. Almacenes." and "Venta de fiambres y comidas preparadas. Rotiserías y fiambrerías." It has no activity codes. |
| [RG 3685][3685] art. 13 | *Responsables inscriptos* and VAT-exempt sellers "podrán optar" for the regime. It does not mention Monotributo. |
| RG 3685 art. 20 | Duplicate data may not be entered manually, apart from listed exceptions. |
| RG 3685 art. 26 | Store files as Annexes III and V require, by calendar month, on write-once, read-many media ("única grabación y múltiples lecturas"). A file cannot mix periods. |
| RG 3685 art. 27 | Keep two copies on separate media: one at the fiscal address, the other in a building more than 200 m away. Both must be available to inspectors. |
| RG 3685 art. 28 | Save the copies within the first 15 days of the month after issue. The VAT-return deadline applies only to *responsables inscriptos*. |
| [Annex III][a3] (RG 4597 version) | Files are generated daily and stored by calendar month, with names like `XXXXXX_<CUIT>_AAAAMMDD`. Sort by date, point of sale, voucher type and number. Use ASCII, CRLF line endings, spaces to the right of text and zeros to the left of numbers. Write them as a copy, not a backup, and not as multisession media. |
| [Annex V][a5] (RG 4444 version) | Defines the header and item-detail fields, summarised below. |

[RG 5893/2026][5893] repealed RG 4290 Title II Chapter B (arts. 12–13). Articles 10–11 are in Chapter A, and the consolidated page shows no amendment or repeal of either.

Research agents read the rest of the consolidated RG 3685, [RG 5785/2025][5785] and [RG 5852/2026][5852]. They reported no changes to this obligation in the last two. They also reported the points below, which **must be reread at the source** before implementation:
- Art. 16 covers invoices, credit notes and debit notes, without limiting them by letter.
- Annex II requires equipment that gives access to the last 3 months of copies, with the 9 months before those also available. It refers to art. 48 of the regulations for Law 11.683 for the retention period.

## Interpretation

- The activity matches on its face: the annex names *almacenes* and *fiambrerías*. The shop's registered activity still has to be checked.
- **Whether Monotributo is covered is unresolved.** Art. 10 applies automatically, and RG 4290 includes Monotributo sellers in its scope. But it applies RG 3685 Chapter II, which contains art. 13, and that article names only VAT-registered and exempt sellers. Art. 10 waives enrolment, not expressly art. 13. Neither text excludes Factura C by name. Do not treat this as an exemption.
- Art. 10 refers to web-service issuance. On its wording, sales issued through Comprobantes en Línea may fall outside it. If they must be included, art. 20 may prevent typing them in. Do not design manual duplicate entry until this is answered.
- The December 2025 government announcement about RG 5801/2025 says sellers no longer have to *submit* ("presentar") duplicates for types A, A with legend, and M. It is about fiscal controllers and does not mention type C. **It is not evidence that this obligation ended.**
- An encrypted cloud backup does not by itself meet arts. 26–27. Backup and archive are separate requirements. An event log, JSON or PDFs are not the archive either.

## What to save with each sale

Annex V needs these values. They must be saved before the sale is sent to ARCA, or with its response. **Never reconstruct them later from current product or company data.**

| Annex V data | Today | Where it belongs |
|---|---|---|
| Item description and any code (detail 16) | Order line has the name and product ID, but not the barcode | Already captured. If the barcode becomes the archive code, save it on the order line. Keep the layout chosen for field 16 with the files |
| Quantity, 5 decimals (detail 7) | Whole units | Enough; convert exactly |
| **Unit of measure** (detail 8) | Not saved | Ticket 11: save the ARCA code in the fiscal snapshot. Whole-unit products do not need an order field yet |
| **Unit price, 3 decimals** (detail 9) | Centavos | Enough; convert exactly. **See zero prices below** |
| Discount, adjustment and line subtotal (detail 10–12) | Not supported | Zero, zero, and price × quantity |
| VAT rate and E/N/G code (detail 13–14); taxable, exempt and other totals (header 13–17) | Not saved | Values for Factura C are pending. Save the values used, not just a rule |
| **Buyer document type, number and name** (header 9–11) | Not saved | Ticket 11: buyer snapshot in the fiscal request. "CONSUMIDOR FINAL" is only for buyers who need no identification |
| Buyer type, currency and exchange rate (header 23–25) | Not saved | Ticket 11 fiscal snapshot |
| Voucher type, point of sale, number and date (header 2–6) | Not saved | Prepared request, tickets 11 and 13. Use the voucher date, not the time the order was recorded |
| CAE and expiry (header 28–29) | Not saved | Authorized response. The expiry is mandatory only for *responsables inscriptos*; save it anyway |
| Seller CUIT (control record 6) | Editable company settings | Immutable seller snapshot, never current settings |

### Zero-priced lines conflict with Annex V

Detail field 9 says the unit price "deberá ser mayor a cero, salvo que el campo 7 sea igual a cero". A normal sold item has a quantity above zero, so **a zero-priced line cannot be archived as it stands**. Checkout allows one in an order with a positive total.

**Owner decision (2026-12-01):** keep free items for now, and check later what ARCA accepts. A full-price item with a 100% discount may be the answer, but that needs discount support and confirmation. Do not invent a one-centavo price. It is also unverified whether zero-priced lines can be invoiced. **Settle both before real sales.** Replay must keep accepting recorded zero-priced lines, even if new ones are rejected later.

## Pending

**Before ticket 11 fixes what a fiscal record stores:**
- [ ] Get written confirmation from ARCA or a qualified professional on whether art. 10 covers this Monotributo seller and activity. Keep taxpayer details out of this repository.
- [ ] Find ARCA's current record layouts. Annex V describes the fields but not every position and length. Get the code tables it cites: voucher, document, buyer type, unit, VAT rate and currency.
- [ ] Confirm the Factura C values for the VAT fields, and how Annex V applies to credit notes.
- [ ] Find the current rule and amount for identifying buyers. Annex V's $5,000/$10,000 figures depend on RG 1415 and may be out of date. **Do not hard-code them.**

**Before building the archive (ticket 14):**
- [ ] Read the official text of RG 5801/2025, and recheck every amendment listed for RG 4290 and RG 3685.
- [ ] Verify how to invoice and archive free items. **If there is no accepted way before launch, reject zero-priced lines.**
- [ ] Clarify the header record count. Annex V says there is one type 1 record per "ítem de las operaciones", although the fields describe whole vouchers.
- [ ] Clarify how daily files are grouped into each month's media, and what to do on days with no sales.
- [ ] Decide how to write accented names in ASCII without losing information.
- [ ] Confirm acceptable media, the retention period, who stores the second copy, and whether anything must be submitted.
- [ ] Resolve the different references in RG 4290: art. 10 cites Title II, Chapters II–IV of RG 3685, but art. 29 e) cites "Capítulo II del Título III".
- [ ] Confirm how to handle Comprobantes en Línea sales, voided vouchers and delayed invoices.

[4290]: https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:4290%7Co:3%7Ca:2018%7Cf:02/08/2018
[4290a]: https://biblioteca.arca.gob.ar/search/query/adjunto.aspx?p=t:RAG%7Cn:4290%7Co:3%7Ca:2018%7Cd:RG4290_A1_V4444.pdf
[3685]: https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:3685%7Co:3%7Ca:2014%7Cf:21/10/2014
[a3]: https://biblioteca.arca.gob.ar/search/query/adjunto.aspx?p=t:RAG%7Cn:3685%7Co:3%7Ca:2014%7Cd:RG_4597_AFIP_A1.pdf
[a5]: https://biblioteca.arca.gob.ar/search/query/adjunto.aspx?p=t:RAG%7Cn:3685%7Co:3%7Ca:2014%7Cd:ANEXO5_rg444.pdf
[5893]: https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:5893%7Co:9%7Ca:2026%7Cf:27/08/2026
[5785]: https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:5785%7Co:9%7Ca:2025%7Cf:30/10/2025
[5852]: https://biblioteca.arca.gob.ar/search/query/norma.aspx?p=t:RAG%7Cn:5852%7Co:9%7Ca:2026%7Cf:28/05/2026
