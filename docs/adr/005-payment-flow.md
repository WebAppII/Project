# ADR-005: Payment saga and order fulfilment

## Context

Order creation converts a temporary seat hold into an order before a
payment provider has confirmed a charge. Payment-session creation,
authorisation, capture, and ticket fulfilment are asynchronous and can
fail independently. A timeout or lost message does not establish whether
the provider performed the requested operation, so the system must not
release seats or repeat a charge based only on a missing response.

## Decision

Inventory & Orders orchestrates the saga from persisted order state.
It owns orders, seat claims, saga progress, and the work required to
advance or recover an order. Payments owns payment attempts, provider
references, refunds, and provider-facing work. Ticketing owns ticket
issuance. No database transaction spans services or an external provider.

Creating an order converts the hold, retains its seat claims, stores the
immutable EUR total, initial response, saga deadline, and a `StartPayment`
outbox record in one Inventory & Orders transaction. A worker claims the
durable work with a recoverable lease, commits the claim, and calls
`POST /payments` outside the transaction. It reuses the operation's
idempotency key on retries. If the response is lost, it recovers the
payment by `orderId` or retries the same request; it does not create a
second attempt with a new key.

Payment-session creation is synchronous request/response between
Inventory & Orders and Payments, with a timeout and idempotency key.
Subsequent capture, void, refund, and verified outcome delivery use
durable broker messages. Services use transactional outboxes for
publishing and inboxes for deduplication. Delivery is at least once;
message IDs, provider event IDs, and operation-specific idempotency keys
are distinct. The originating `X-Request-Id` is propagated and persisted
with work and events for tracing.

### Saga states and transitions

The customer-facing order is initially `PENDING_PAYMENT`. Payment
progress is recorded separately:

| Payment state | Meaning |
| --- | --- |
| `NOT_STARTED` | No payment-session work has been started. |
| `SESSION_PENDING` | Payment session creation is in progress. |
| `PENDING` | Hosted checkout is open and the provider has not reported a verified outcome. |
| `AUTHORIZED` | The provider has verified authorisation; the order can be confirmed. |
| `CAPTURE_PENDING` | The order is confirmed and capture work is outstanding. |
| `SUCCEEDED` | Capture has been verified; this is the payment pivot. |
| `FAILED` | Payment definitively failed before authorisation. |
| `CAPTURE_FAILED` | Capture definitively failed; the authorisation must be voided or reconciled. |
| `VOID_PENDING` / `VOIDED` | Authorisation void is unresolved / verified complete. |
| `CLOSURE_PENDING` / `CLOSED` | Checkout closure is unresolved / verified complete. |
| `REFUND_PENDING` / `REFUNDED` / `REFUND_FAILED` | Refund is outstanding / verified / definitively failed. |

### Internal saga states and public order representation

Inventory & Orders tracks payment progress internally to coordinate
authorisation, capture and compensation. The public order representation
exposes the business outcome of the purchase.

`CAPTURE_PENDING` and `VOID_PENDING` are internal coordination states.
They are part of the Payments contract and the saga workflow. The
Inventory & Orders API maps them to its existing public order states.

| Saga condition | Public order state |
| --- | --- |
| Awaiting payment or authorisation | `PENDING_PAYMENT` |
| Capture pending after order confirmation | `PENDING_PAYMENT` |
| Void pending without a customer cancellation | `PENDING_PAYMENT` |
| Customer cancellation accepted and awaiting payment resolution | `CANCELLATION_PENDING` |
| Capture verified for an eligible confirmed order | `PAID` |
| Definitive payment failure without a customer cancellation or charge | `PAYMENT_FAILED` |
| Customer cancellation completed without a charge | `CANCELLED` |

A pending customer cancellation takes precedence over the public
`PENDING_PAYMENT` state while the payment outcome is being resolved.

If capture cannot proceed and a live authorisation exists, the saga
enters `VOID_PENDING`. Seat claims remain held until the provider
verifies that the authorisation has been voided or has expired,
no capture occurred and no capture remains in flight.

Once these conditions are verified, Inventory & Orders marks the order
as `PAYMENT_FAILED` if payment processing failed, or `CANCELLED` if a
customer cancellation is pending. The order transition, seat release,
inbox processing and outbox records are committed atomically.

An unknown payment outcome keeps the seats reserved and triggers
reconciliation. A verified capture follows the fulfilment or refund
flow as appropriate.

Voluntary cancellation has its own progress and deadline. It closes
checkout and resolves payment before releasing seats.

### Pivot and compensation

Verified successful capture is the pivot. Before the pivot, compensation
is to close checkout and void any live authorisation. An unknown outcome
is not a failure: retain seat claims, query the provider, and reconcile
before choosing a compensation. After the pivot, never void the payment.
Retry ticket issuance after capture; if fulfilment is definitively
impossible, record a separate refund request in the outbox and compensate
with a full refund. Keep seats unavailable until the refund is verified
and, if tickets were issued, their revocation is confirmed. Notifications
are downstream and their failure does not undo a paid order.

### Idempotency, retries, and timeouts

Client order creation uses the existing idempotency-key contract. Every
external operation (session creation, capture, void, closure, and refund)
has its own stable key, reused only for retries of that same operation.
Provider webhooks are signature- and timestamp-verified over the raw
request bytes. The durable inbox is keyed by provider and event ID; a
duplicate is acknowledged without repeating state changes. Out-of-order
or unmatched facts are retained for reconciliation rather than applied
as if they were current.

All network calls have bounded timeouts and occur outside local
transactions. Transient failures retry with bounded backoff and durable
work; expired worker leases can be reclaimed after a crash. A timeout
leaves the operation unresolved and does not change the financial state.
At checkout or saga deadlines, the service requests checkout closure and
reconciles with the provider. A deadline alone never releases seats.
After bounded automatic recovery, unresolved work remains visible for
operator intervention; it is not silently converted into success or
failure.

### Reconciliation

Payments reconciles pending payment, capture, void, closure, and refund
operations against the provider's authoritative status. Webhooks are
durable hints that accelerate processing, not the only source of truth.
Inventory & Orders reconciles orders whose payment result or outbox
delivery remains unresolved, including late captures and events that
arrive out of order. Reconciliation applies only verified transitions
and emits an outbox fact atomically with each new state change.

## Reference-design comparison

The comparison below uses the L30 choices explicitly identified in the
M4a diagram proposals: Inventory & Orders owns orchestration, checkout
uses authorisation before manual capture, and successful capture is the
pivot. Those choices are retained; no change of saga owner or pivot is
proposed.

The design is illustrated in [seat selection and hold management](../diagrams/m4a/01-seat-selection-and-hold-management.puml),
[payment session](../diagrams/m4a/02-order-creation-and-payment-session.puml),
[payment processing and fulfilment](../diagrams/m4a/03-payment-processing-and-order-fullfillment.puml),
and [failure handling and compensation](../diagrams/m4a/04-failure-handling-and-compensation.puml).

| Concern | L30 reference as cited by the proposals | M4a decision | Assessment |
| --- | --- | --- | --- |
| Orchestration | Inventory & Orders advances the saga from persisted order state. | Same owner; durable work and recoverable leases make progress crash-safe. | Aligned; persistence is an operational refinement. |
| Provider payment | Authorise first; capture manually after order confirmation. | Hosted checkout authorises only; capture follows confirmation. | Aligned. |
| Pivot | Successful capture. | Verified provider capture. | Aligned; verification is required before marking the order paid. |
| Post-capture failure | Refund rather than void. | Retry fulfilment; if it cannot be completed, request a refund through the broker. | Aligned; refund and ticket-revocation completion gate seat release. |
| Service coordination | Saga progression is durable. | Use REST for session creation/status lookup and broker messages for capture, void, refund, and outcomes; outbox/inbox make at-least-once delivery safe. | A local transport and recovery detail, not a change to ownership or compensation semantics. |

The slide deck itself is not stored in this repository. This comparison
is therefore limited to the L30 decisions explicitly referenced in the
provided diagrams; it does not infer additional reference-design
requirements.

## Rejected

- **A distributed transaction across Inventory & Orders, Payments, and
  the provider.** The provider cannot participate in a database commit,
  and holding local locks across network calls would reduce availability
  without removing uncertain outcomes.
- **Treating timeouts as failures and immediately releasing seats.** The
  provider may have completed an operation even though its response was
  lost, which could permit a second customer to buy a charged seat.
- **Voiding after capture.** Capture is the pivot; post-capture recovery
  must use a refund.
- **Synchronous ticket issuance in the payment request.** A customer
  request must not be held open for payment callbacks and downstream
  fulfilment.

## Consequences

Payment progress is eventually consistent across services. Orders can
remain pending while work is retried or reconciled, and seats stay
reserved whenever the financial outcome is unknown. Payments and
Inventory & Orders need durable operation records, outboxes, inboxes,
provider idempotency keys, and reconciliation workers. The M4b
implementation must align these contracts with the selected payment
sandbox and broker, including webhook verification and terminal-state
handling.
