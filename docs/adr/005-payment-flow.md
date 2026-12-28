# ADR-005: Payment saga and order fulfilment

## Context

Order creation converts a temporary seat hold into a `PENDING_PAYMENT`
order before the payment provider has confirmed a charge.
Payment-session creation, authorisation, capture, and ticket fulfilment
are asynchronous and can fail independently. A timeout or lost message
does not establish whether the provider performed the requested
operation, so the system must not release seats or repeat a charge
based only on a missing response.

## Decision

Inventory & Orders orchestrates the saga from persisted order state.
It owns orders, seat claims, saga progress, and the work required to
advance or recover an order. Payments owns payment attempts, provider
references, refunds, and provider-facing work. Ticketing owns ticket
issuance. No database transaction spans services or an external provider.

Creating an order converts the hold, retains its seat claims, stores the
immutable total in EUR cents, initial response, saga deadline, and a
`StartPayment` outbox record in one Inventory & Orders transaction.
A worker claims the durable work with a recoverable lease, commits the
claim, and calls `POST /payments` outside the transaction. It reuses the
operation's idempotency key on retries. If the response is lost, it
recovers the payment by `orderId` or retries the same request without
creating a second attempt with a new key.

Inventory & Orders initiates payment through a synchronous
`POST /payments` request to Payments, with a timeout and an
idempotency key. On successful creation, Payments returns
`201 Created` with the initial `SESSION_PENDING` state and
creates the provider checkout session asynchronously.

Subsequent capture, void, refund, and verified outcome delivery use
durable broker messages. Services use transactional outboxes for
publishing and inboxes for deduplication. Delivery is at least once.
Message IDs, provider event IDs, and operation-specific idempotency keys
are distinct. The originating `X-Request-Id` is propagated and persisted
with work and events for tracing.

### Saga states and transitions

The customer-facing order is initially `PENDING_PAYMENT`.
Payment progress is recorded separately. The following table maps
internal payment saga states to the public `paymentState` values
exposed by the Inventory & Orders API.

| Internal payment state                          | Meaning                                                                       | Public `paymentState`   |
| ----------------------------------------------- | ----------------------------------------------------------------------------- | ----------------------- |
| `NOT_STARTED`                                   | No payment session has been requested yet.                                    | `NOT_STARTED`           |
| `SESSION_PENDING`                               | Payment session creation is in progress.                                      | `SESSION_PENDING`       |
| `PENDING`                                       | Hosted checkout is open and the provider has not reported a verified outcome. | `PENDING`               |
| `AUTHORIZED`                                    | The provider has verified authorisation; the order can be confirmed.          | `PENDING`               |
| `CAPTURE_PENDING`                               | The order is confirmed and capture work is outstanding.                       | `PENDING`               |
| `SUCCEEDED`                                     | Capture has been verified; this is the payment pivot.                         | `SUCCEEDED`             |
| `FAILED`                                        | Payment definitively failed before authorisation.                             | `FAILED`                |
| `CAPTURE_FAILED`                                | Capture definitively failed; the authorisation must be voided or reconciled.  | `PENDING`               |
| `VOID_PENDING` / `VOIDED`                       | Authorisation void is unresolved / verified complete.                         | `PENDING` / `CANCELLED` |
| `CLOSURE_PENDING` / `CLOSED`                    | Checkout closure is unresolved / verified complete.                           | `PENDING` / `CANCELLED` |
| `REFUND_PENDING` / `REFUNDED` / `REFUND_FAILED` | Refund is outstanding / verified / definitively failed.                       | Same value              |

`CANCELLED` is not an internal payment saga state. In the Inventory
& Orders API, the public `paymentState` value `CANCELLED` represents
a verified void or checkout closure without a charge.

`checkoutUrl` is returned only while checkout is open, so a public
`PENDING` does not invite a second payment.

The following table defines the only valid payment state transitions.
A fact that matches none of them is retained for reconciliation
and does not change the current state.

| From                              | Verified event or condition                                                                                                                                           | To                           |
| --------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------- |
| `NOT_STARTED`                     | Payments accepts `POST /payments`                                                                                                                                     | `SESSION_PENDING`            |
| `NOT_STARTED`                     | Cancellation or saga deadline. `StartPayment` is withdrawn, no payment creation request remains in flight, and a lookup by `orderId` confirms that no payment exists. | `CLOSED`                     |
| `SESSION_PENDING`                 | Hosted checkout is available                                                                                                                                          | `PENDING`                    |
| `SESSION_PENDING`, `PENDING`      | Definitive failure without a charge                                                                                                                                   | `FAILED`                     |
| `SESSION_PENDING`, `PENDING`      | Cancellation, or checkout or saga deadline                                                                                                                            | `CLOSURE_PENDING`            |
| `PENDING`, `CLOSURE_PENDING`      | Authorisation verified                                                                                                                                                | `AUTHORIZED`                 |
| `CLOSURE_PENDING`                 | Checkout closed, no charge and no live authorisation                                                                                                                  | `CLOSED`                     |
| `AUTHORIZED`                      | Order eligible: confirm it and request capture                                                                                                                        | `CAPTURE_PENDING`            |
| `AUTHORIZED`                      | Order cannot be confirmed: request a void                                                                                                                             | `VOID_PENDING`               |
| `CAPTURE_PENDING`                 | Capture verified                                                                                                                                                      | `SUCCEEDED`                  |
| `CAPTURE_PENDING`                 | Capture definitively failed                                                                                                                                           | `CAPTURE_FAILED`             |
| `CAPTURE_FAILED`                  | Void requested                                                                                                                                                        | `VOID_PENDING`               |
| `VOID_PENDING`                    | Void or authorisation expiry verified, no capture occurred or in flight                                                                                               | `VOIDED`                     |
| `CLOSURE_PENDING`, `VOID_PENDING` | Capture found by reconciliation                                                                                                                                       | `SUCCEEDED`                  |
| `SUCCEEDED`                       | Eligible customer cancellation or definitively impossible fulfilment                                                                                                  | `REFUND_PENDING`             |
| `REFUND_PENDING`                  | Refund verified / definitively failed                                                                                                                                 | `REFUNDED` / `REFUND_FAILED` |
| `REFUND_FAILED`                   | Operator intervention followed by verification of a successful full refund                                                                                            | `REFUNDED`                   |

Every waiting state has a persisted deadline. Durations are configuration
values to be set in M4b. An expired deadline triggers the action below; it
never proves an outcome or releases seats by itself.

| Waiting state                                                          | Deadline                             | On expiry                                                                                                                                        |
| ---------------------------------------------------------------------- | ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `NOT_STARTED`                                                          | Saga                                 | Withdraw `StartPayment`, resolve any in-flight payment creation request and look up the payment by `orderId`. Reconcile any uncertain outcome.   |
| `SESSION_PENDING`, `PENDING`                                           | Checkout or saga, whichever is first | Request checkout closure and reconcile.                                                                                                          |
| `AUTHORIZED`                                                           | Saga                                 | Reconcile the authorisation and request a void if the saga deadline has expired before order confirmation and the authorisation is still active. |
| `CAPTURE_PENDING`, `CLOSURE_PENDING`, `VOID_PENDING`, `REFUND_PENDING` | One per operation                    | Query the provider, then retry with the same key if the operation is still outstanding. Escalate to an operator after bounded recovery.          |

`CAPTURE_FAILED` and `SUCCEEDED` are not waiting states. The first moves to
`VOID_PENDING` in the transaction that records the failure; the second ends
the payment, and Ticketing retries issuance from `OrderPaid`.

The states of the reference orchestrator (L30) correspond to:

| Reference state   | M4a state                                                                                                                                                                                   |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `created`         | `NOT_STARTED`                                                                                                                                                                               |
| `pending-payment` | `SESSION_PENDING`, `PENDING`, `AUTHORIZED`                                                                                                                                                  |
| `confirmed`       | `CAPTURE_PENDING`                                                                                                                                                                           |
| `compensating`    | `CLOSURE_PENDING`, `CAPTURE_FAILED`, `VOID_PENDING`, `REFUND_PENDING`, `REFUND_FAILED` (awaiting an operator)                                                                               |
| `completed`       | `SUCCEEDED`, with the order `PAID` and `OrderPaid` committed to the outbox. This completes the payment orchestration. Ticketing completes fulfilment asynchronously by issuing the tickets. |
| `failed`          | `FAILED`, `CLOSED`, `VOIDED`, `REFUNDED`                                                                                                                                                    |

### Public order state

The public order state exposes the business outcome of the purchase:

| Saga condition                                                                  | Public order state     |
| ------------------------------------------------------------------------------- | ---------------------- |
| Awaiting payment or authorisation                                               | `PENDING_PAYMENT`      |
| Capture pending after order confirmation                                        | `PENDING_PAYMENT`      |
| Closure or void pending without a customer cancellation                         | `PENDING_PAYMENT`      |
| Customer cancellation accepted and awaiting payment resolution                  | `CANCELLATION_PENDING` |
| Capture verified for an eligible confirmed order                                | `PAID`                 |
| Definitive payment failure without a customer cancellation or charge            | `PAYMENT_FAILED`       |
| Checkout expired and verified closed, without a customer cancellation or charge | `PAYMENT_FAILED`       |
| Customer cancellation completed without a charge                                | `CANCELLED`            |
| Charge verified and full refund required or in progress                         | `REFUND_PENDING`       |
| Full refund verified                                                            | `REFUNDED`             |
| Refund definitively failed; an operator must resolve it                         | `REFUND_FAILED`        |

A pending customer cancellation takes precedence over `PENDING_PAYMENT`.
Once a charge is verified, the refund states take precedence over
`CANCELLATION_PENDING`. `REFUNDED` does not imply that the seats are free:
any issued tickets must be revoked first.

Before capture, seat claims are released only when the system has
verified that no charge occurred, no authorisation is live and no capture
or payment creation request is in flight. If a payment attempt exists,
its outcome must be verified with Payments and, when necessary, the
provider. The order transition, seat release, inbox processing and
outbox records are then committed atomically. An unknown payment outcome
keeps the seats reserved and triggers reconciliation.

Voluntary cancellation has its own progress and deadline. It closes
checkout when applicable and resolves the payment outcome before
releasing seats. If a charge occurred, a full refund must be verified
and any issued tickets must be revoked before the seats are released.

### Pivot and compensation

Verified successful capture is the pivot. Before the pivot, compensation
consists of closing checkout when applicable and voiding any live
authorisation, provided no capture is in flight. An unknown outcome
requires retaining seat claims, querying the provider and reconciling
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

Client requests for hold creation, order creation and order
cancellation use their respective idempotency-key contracts.
Every external operation (session creation, capture, void, closure, and refund)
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
At checkout or saga deadlines, recovery follows the current saga
state. It may involve checkout closure, authorisation void or
reconciliation with the provider. A deadline alone never releases
seats.
After bounded automatic recovery, unresolved work remains visible for
operator intervention; it is not silently converted into success or
failure.

### Reconciliation

Payments periodically reconciles pending payment, capture, void,
closure, and refund operations against the provider's authoritative
status. Reconciliation runs independently of webhook delivery.
Webhooks are durable hints that accelerate processing, not the only
source of truth.

Inventory & Orders reconciles orders whose payment result or outbox
delivery remains unresolved, including late captures and events that
arrive out of order. Reconciliation applies only verified transitions
and emits an outbox fact atomically with each new state change.

## Reference-design comparison

The M4a payment saga is reviewed against the reference purchase saga
in L30, covering the orchestrator (slide 16), pivot (slide 17),
purchase flow and compensations (slides 18–19), saga monitoring
(slide 20) and capture policy (slide 24).

The M4a design is
illustrated in [seat selection and hold management](../diagrams/m4a/01-seat-selection-and-hold-management.pdf),
[payment session](../diagrams/m4a/02-order-creation-and-payment-session.pdf),
[payment processing and fulfilment](../diagrams/m4a/03-payment-processing-and-order-fullfillment.pdf),
and [failure handling and compensation](../diagrams/m4a/04-failure-handling-and-compensation.pdf).

| Reference step                               | Reference compensation              | M4a decision                                                                                                                                                                                                      | Assessment                                                                                                                    |
| -------------------------------------------- | ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| 1. Hold seat, with a TTL                     | Hold expires by itself              | Hold expires after 600 seconds. Checkout transfers its claims to the order, which the TTL no longer releases.                                                                                                     | Aligned until checkout; then the saga releases the seats, because a charge may exist.                                         |
| 2. Create order, guarded by the seat arbiter | Cancel order                        | Order, claims and `StartPayment` commit together; seat claims are unique per session and seat. On compensation before capture, the order is retained as `PAYMENT_FAILED` or `CANCELLED`, depending on the cause.  | Aligned.                                                                                                                      |
| 3. Authorise, with an idempotency key        | Void                                | Hosted checkout authorises only. A live authorisation is voided and an open checkout is closed.                                                                                                                   | Aligned; checkout closure is an addition required by the hosted page.                                                         |
| 4. Confirm order                             | Cancel order                        | Confirmation commits `CAPTURE_PENDING` and `CaptureRequested` together. If capture definitively fails, reconcile the payment and void any live authorisation before closing the order.                            | Aligned; confirmation is not a separate public state.                                                                         |
| 5. Capture (pivot)                           | None: retry forward                 | Reconcile uncertain capture outcomes and retry with the same key when appropriate. Verified capture is the pivot. Only then can the order become `PAID`. Subsequent fulfilment failures trigger forward recovery. | Aligned.                                                                                                                      |
| 6. Issue ticket, through the outbox          | None: retry until done, or escalate | Retry, then escalate. A full refund is allowed only in the cases defined under [Pivot and compensation](#pivot-and-compensation).                                                                                 | **Extension:** the reference flow has no refund branch. It is needed for late captures and for tickets that cannot be issued. |

| Reference rule                                                                                                 | M4a decision                                                                                                                      | Assessment                                                                                                                                                                                 |
| -------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| The orchestrator persists saga state with the order                                                            | Inventory & Orders owns both and resumes through recoverable leases.                                                              | Aligned; more detailed states, mapped above.                                                                                                                                               |
| Every waiting state has a deadline, then retries or compensates                                                | Recovery depends on the current saga state. Reconcile unknown financial outcomes before retrying or compensating.                 | Aligned. A timeout alone does not establish the outcome.                                                                                                                                   |
| Every arrow carries the correlation ID, every provider call an idempotency key, every transition an outbox row | `X-Request-Id` is persisted with work and events; each operation has its own key; commands and outcomes use outboxes and inboxes. | Aligned. Session creation uses REST, started from a durable outbox task.                                                                                                                   |
| Capture at issuance, so that earlier failures need only a void                                                 | Capture after confirmation and before issuance, as in the reference flow.                                                         | Aligned with the sequence in slides 18–19. Asynchronous issuance leaves a gap after capture. Forward recovery covers this gap, with refunds only in the exceptional cases described above. |
| Saga-state metric and alert on the oldest non-terminal saga                                                    | Correlation IDs and persisted saga state support tracing and recovery.                                                            | The team has excluded dedicated saga metrics and alerts from the M4a scope.                                                                                                                |

## Rejected

- **A choreographed saga.** Saga state, deadlines and compensations would
  be spread across services, making a purchase hard to follow and recover.
  Choreography is used only after `OrderPaid`, for ticket issuance and
  notifications.
- **Immediate capture at checkout.** Money would move before the order is
  confirmed. If confirmation subsequently failed, a refund would be
  required instead of a void.
- **A distributed transaction across Inventory & Orders, Payments, and
  the provider.** The provider cannot participate in a database commit,
  and holding local locks across network calls would reduce availability
  without removing uncertain outcomes.
- **Treating timeouts as failures and immediately releasing seats.** The
  provider may have completed an operation even though its response was
  lost, which could permit a second customer to buy a charged seat.
- **Voiding after capture.** Capture is the pivot. Subsequent failures
  require forward recovery through retries or operator intervention.
  Returning captured funds requires a separate refund operation.
- **Synchronous ticket issuance in the payment request.** A customer
  request must not be held open for payment callbacks and downstream
  fulfilment.

## Consequences

Payment progress is eventually consistent across services. Orders can
remain pending while work is retried or reconciled, and seats stay
reserved whenever the financial outcome is unknown.

Payments and Inventory & Orders require durable operation records,
transactional outboxes, inboxes, operation-specific idempotency keys
and reconciliation workers. Payments additionally manages provider
idempotency keys and external payment references. Ticketing requires
idempotent ticket issuance and durable event processing.

The M4b implementation must align these contracts with the selected
payment sandbox and broker, including webhook verification and
terminal-state handling.
