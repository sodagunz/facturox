# Local inventory and orders

The shop's products, their available quantities, and locally committed orders. An order is not a payment record or an authorized fiscal invoice.

## Language

**Product**:
A catalog item with a stable identity, name, optional barcode and current unit price.

**ProductQuantity**:
The nonnegative number of available whole units of a product.
_Avoid_: Stock, stock balance

**Inventory**:
The shop-wide collection of products and their ProductQuantities. It decides whether an order can be committed; committed orders are kept as history.

**Order**:
A collection of product lines with one captured unit price and a positive whole-unit quantity per product. In the planned checkout workflow, a committed order has a positive total and cannot make any ProductQuantity negative.

**Draft order**:
An order being edited before commitment, with no effect on ProductQuantity. Discarding it does not reverse a committed order.
_Avoid_: Basket as a distinct business entity

**Payment method**:
How the customer pays for an order: Cash, Card, or MP (Mercado Pago). A label on the order, not a record or confirmation that funds moved.

**Order line**:
One product's identity, captured name and unit price, and whole-unit quantity within an order. A product appears at most once in an order.

**ProductQuantity adjustment**:
An explicit nonzero signed change to a product's available quantity, optionally accompanied by a reason.
_Avoid_: Absolute count, stock adjustment
