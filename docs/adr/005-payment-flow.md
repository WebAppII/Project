# ADR-005: Payment saga and order fulfilment

## Context

Order creation converts a temporary seat hold into an order before a
payment provider has confirmed a charge. The provider's outcomes and
ticket fulfilment arrive asynchronously and can fail independently. A
timeout or lost message does not establish whether the provider performed
the requested operation, so the system must not release seats or repeat a
charge based only on a missing response.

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

Inventory & Orders calls Payments synchronously to create the payment
attempt, with a timeout and idempotency key. Payments records the attempt,
replies, and then creates the provider's checkout session in the background.
Subsequent capture, void, refund, and verified outcome delivery use
durable broker messages. Services use transactional outboxes for
publishing and inboxes for deduplication. Delivery is at least once;
message IDs, provider event IDs, and operation-specific idempotency keys
are distinct. The originating `X-Request-Id` is propagated and persisted
with work and events for tracing.

### Saga states and transitions

The customer-facing order is initially `PENDING_PAYMENT`. Payment
progress is recorded separately. The last column is the value returned as
`paymentState` by the Inventory & Orders API:

| Payment state | Meaning | Public `paymentState` |
| --- | --- | --- |
| `NOT_STARTED` | No payment session has been requested yet. | `NOT_STARTED` |
| `SESSION_PENDING` | Payment session creation is in progress. | `SESSION_PENDING` |
| `PENDING` | Hosted checkout is open and the provider has not reported a verified outcome. | `PENDING` |
| `AUTHORIZED` | The provider has verified authorisation; the order can be confirmed. | `PENDING` |
| `CAPTURE_PENDING` | The order is confirmed and capture work is outstanding. | `PENDING` |
| `SUCCEEDED` | Capture has been verified; this is the payment pivot. | `SUCCEEDED` |
| `FAILED` | Payment definitively failed before authorisation. | `FAILED` |
| `CAPTURE_FAILED` | Capture definitively failed; the authorisation must be voided or reconciled. | `PENDING` |
| `VOID_PENDING` / `VOIDED` | Authorisation void is unresolved / verified complete. | `PENDING` / `CANCELLED` |
| `CLOSURE_PENDING` / `CLOSED` | Checkout closure is unresolved / verified complete. | `PENDING` / `CANCELLED` |
| `REFUND_PENDING` / `REFUNDED` / `REFUND_FAILED` | Refund is outstanding / verified / definitively failed. | Same value |

`CANCELLED` is not a saga state. In the Inventory & Orders API it means
that the payment ended without a charge; the Payments API keeps it only
for legacy records. `checkoutUrl` is returned only while checkout is
open, so a public `PENDING` does not invite a second payment.

These are the only valid transitions. A fact that matches none of them is
retained for reconciliation and does not change the state.

| From | Verified event or condition | To |
| --- | --- | --- |
| `NOT_STARTED` | Payments accepts `POST /payments` | `SESSION_PENDING` |
| `NOT_STARTED` | Cancellation or saga deadline; `StartPayment` is withdrawn and a lookup by `orderId` finds no payment | `CLOSED` |
| `SESSION_PENDING` | Hosted checkout is available | `PENDING` |
| `SESSION_PENDING`, `PENDING` | Definitive failure without a charge | `FAILED` |
| `SESSION_PENDING`, `PENDING` | Cancellation, or checkout or saga deadline | `CLOSURE_PENDING` |
| `PENDING`, `CLOSURE_PENDING` | Authorisation verified | `AUTHORIZED` |
| `CLOSURE_PENDING` | Checkout closed, no charge and no live authorisation | `CLOSED` |
| `AUTHORIZED` | Order eligible: confirm it and request capture | `CAPTURE_PENDING` |
| `AUTHORIZED` | Order cannot be confirmed: request a void | `VOID_PENDING` |
| `CAPTURE_PENDING` | Capture verified | `SUCCEEDED` |
| `CAPTURE_PENDING` | Capture definitively failed | `CAPTURE_FAILED` |
| `CAPTURE_FAILED` | Void requested | `VOID_PENDING` |
| `VOID_PENDING` | Void or authorisation expiry verified, no capture occurred or in flight | `VOIDED` |
| `CLOSURE_PENDING`, `VOID_PENDING` | Capture found by reconciliation | `SUCCEEDED` |
| `SUCCEEDED` | Customer cancellation, or fulfilment definitively impossible | `REFUND_PENDING` |
| `REFUND_PENDING` | Refund verified / definitively failed | `REFUNDED` / `REFUND_FAILED` |

Every waiting state has a persisted deadline. Durations are configuration
values to be set in M4b. An expired deadline triggers the action below; it
never proves an outcome or releases seats by itself.

| Waiting state | Deadline | On expiry |
| --- | --- | --- |
| `NOT_STARTED` | Saga | Withdraw `StartPayment` and look up the payment by `orderId`. |
| `SESSION_PENDING`, `PENDING` | Checkout or saga, whichever is first | Request checkout closure and reconcile. |
| `AUTHORIZED` | Saga | Confirm and capture if the order is eligible; otherwise void. |
| `CAPTURE_PENDING`, `CLOSURE_PENDING`, `VOID_PENDING`, `REFUND_PENDING` | One per operation | Query the provider, then retry with the same key if the operation is still outstanding. Escalate to an operator after bounded recovery. |

`CAPTURE_FAILED` and `SUCCEEDED` are not waiting states. The first moves to
`VOID_PENDING` in the transaction that records the failure; the second ends
the payment, and Ticketing retries issuance from `OrderPaid`.

The states of the reference orchestrator (L30) correspond to:

| Reference state | M4a state |
| --- | --- |
| `created` | `NOT_STARTED` |
| `pending-payment` | `SESSION_PENDING`, `PENDING`, `AUTHORIZED` |
| `confirmed` | `CAPTURE_PENDING` |
| `compensating` | `CLOSURE_PENDING`, `CAPTURE_FAILED`, `VOID_PENDING`, `REFUND_PENDING`, `REFUND_FAILED` (awaiting an operator) |
| `completed` | `SUCCEEDED`, with the order `PAID` and `OrderPaid` in the outbox; Ticketing then issues the tickets |
| `failed` | `FAILED`, `CLOSED`, `VOIDED`, `REFUNDED` |

### Public order state

The public order state exposes the business outcome of the purchase:

| Saga condition | Public order state |
| --- | --- |
| Awaiting payment or authorisation | `PENDING_PAYMENT` |
| Capture pending after order confirmation | `PENDING_PAYMENT` |
| Closure or void pending without a customer cancellation | `PENDING_PAYMENT` |
| Customer cancellation accepted and awaiting payment resolution | `CANCELLATION_PENDING` |
| Capture verified for an eligible confirmed order | `PAID` |
| Definitive payment failure without a customer cancellation or charge | `PAYMENT_FAILED` |
| Checkout expired and verified closed, without a customer cancellation or charge | `PAYMENT_FAILED` |
| Customer cancellation completed without a charge | `CANCELLED` |
| Charge verified and full refund required or in progress | `REFUND_PENDING` |
| Full refund verified | `REFUNDED` |
| Refund definitively failed; an operator must resolve it | `REFUND_FAILED` |

A pending customer cancellation takes precedence over `PENDING_PAYMENT`.
Once a charge is verified, the refund states take precedence over
`CANCELLATION_PENDING`. `REFUNDED` does not imply that the seats are free:
any issued tickets must be revoked first.

Before a capture, seat claims are released only when the provider has
verified that no charge occurred, no authorisation is live and no capture
is in flight. The order transition, seat release, inbox processing and
outbox records are then committed atomically. An unknown payment outcome
keeps the seats reserved and triggers reconciliation.

Voluntary cancellation has its own progress and deadline. It closes
checkout and resolves payment before releasing seats.

### Pivot and compensation

Verified successful capture is the pivot. Before the pivot, compensation
is to close checkout and void any live authorisation. An unknown outcome
is not a failure: retain seat claims, query the provider, and reconcile
before choosing a compensation. After the pivot, never void the payment.

After capture the saga runs forward: ticket issuance is retried until it
succeeds, or escalated to an operator. A full refund is the exception,
requested through the outbox as a separate operation. Apart from a
customer cancellation, it is allowed only when fulfilment is definitively
impossible, that is when:

- reconciliation verifies a capture for an order that is already closed
  or can no longer be confirmed; or
- after bounded retries, an operator establishes that the tickets cannot
  be issued.

A timeout, a broker delay, or an unavailable Ticketing service never
qualifies. Keep seats unavailable until the refund is verified and, if
tickets were issued, their revocation is confirmed. Notifications are
downstream and their failure does not undo a paid order.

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

The reference design is the purchase saga of lecture L30: orchestrator, pivot, purchase flow and compensation,
monitoring, and the capture policy. The M4a design is
illustrated in [seat selection and hold management](../diagrams/m4a/01-seat-selection-and-hold-management.pdf),
[payment session](../diagrams/m4a/02-order-creation-and-payment-session.pdf),
[payment processing and fulfilment](../diagrams/m4a/03-payment-processing-and-order-fullfillment.pdf),
and [failure handling and compensation](../diagrams/m4a/04-failure-handling-and-compensation.pdf).

| Reference step | Reference compensation | M4a decision | Assessment |
| --- | --- | --- | --- |
| 1. Hold seat, with a TTL | Hold expires by itself | Hold expires after 600 seconds. Checkout transfers its claims to the order, which the TTL no longer releases. | Aligned until checkout; then the saga releases the seats, because a charge may exist. |
| 2. Create order, guarded by the seat arbiter | Cancel order | Order, claims and `StartPayment` commit together; seat claims are unique per session and seat. The order ends as `PAYMENT_FAILED` or `CANCELLED` and is kept. | Aligned. |
| 3. Authorise, with an idempotency key | Void | Hosted checkout authorises only. A live authorisation is voided and an open checkout is closed. | Aligned; checkout closure is an addition required by the hosted page. |
| 4. Confirm order | Cancel order | Confirmation commits `CAPTURE_PENDING` and `CaptureRequested` together. If capture fails, void and then close the order. | Aligned; confirmation is not a separate public state. |
| 5. Capture (pivot) | None: retry forward | Capture is retried with the same key and must be verified before the order becomes `PAID`. | Aligned. |
| 6. Issue ticket, through the outbox | None: retry until done, or escalate | Retry, then escalate. A full refund is allowed only in the cases defined under "Pivot and compensation". | **Extension:** the reference flow has no refund branch. It is needed for late captures and for tickets that cannot be issued. |

| Reference rule | M4a decision | Assessment |
| --- | --- | --- |
| The orchestrator persists saga state with the order | Inventory & Orders owns both and resumes through recoverable leases. | Aligned; more detailed states, mapped above. |
| Every waiting state has a deadline, then retries or compensates | Same, but the provider is queried before either action. | Aligned; stricter, because a timeout does not prove an outcome. |
| Every arrow carries the correlation ID, every provider call an idempotency key, every transition an outbox row | `X-Request-Id` is persisted with work and events; each operation has its own key; commands and outcomes use outboxes and inboxes. | Aligned. Session creation uses REST, started from a durable outbox task. |
| Capture at issuance, so that earlier failures need only a void | Capture after confirmation and before issuance, as in the reference flow. | Aligned with the flow; a failure between capture and issuance cannot be voided. |
| Saga-state metric and alert on the oldest non-terminal saga | Unresolved work is visible to operators; no metric or alert is defined. | **Open:** to be defined with the M4b implementation. |

## Rejected

- **A choreographed saga.** Saga state, deadlines and compensations would
  be spread across services, making a purchase hard to follow and recover.
  Choreography is used only after `OrderPaid`, for ticket issuance and
  notifications.
- **Immediate capture at checkout.** Money would move before the order is
  confirmed, so every later failure would need a refund instead of a void.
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
