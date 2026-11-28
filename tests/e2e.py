"""End-to-end tests across Catalogue (Spring Boot), Inventory & Orders (Axum),
and Keycloak (OIDC).

Covers:
1. Single-customer happy path: venue -> seating plan -> published event ->
   draft session -> session publication (cross-service provisioning) ->
   seat availability -> seat hold -> order creation (PENDING_PAYMENT).
2. 50-customer concurrency test: 50 concurrent attempts on the SAME seat ->
   exactly 1 hold succeeds (201), 49 fail (409), and 1 order is created.
"""

from __future__ import annotations

import concurrent.futures
import os
import time
import uuid
from datetime import datetime, timedelta, timezone
from typing import Any

import httpx
import jwt
import pytest

CATALOGUE_URL = os.getenv("CATALOGUE_URL", "http://localhost:8081").rstrip("/")
INVENTORY_URL = os.getenv("INVENTORY_URL", "http://localhost:8082").rstrip("/")
API_VERSION = os.getenv("API_VERSION", "1.0")

KEYCLOAK_URL = os.getenv("KEYCLOAK_URL", "http://localhost:8080").rstrip("/")
KEYCLOAK_REALM = os.getenv("KEYCLOAK_REALM", "ticketing")
KEYCLOAK_CLIENT_ID = os.getenv("KEYCLOAK_CLIENT_ID", "ticketing-cli")
KEYCLOAK_CLIENT_SECRET = os.getenv("KEYCLOAK_CLIENT_SECRET", "")

ORGANISER_USERNAME = os.getenv("ORGANISER_USERNAME", "organiser")
ORGANISER_PASSWORD = os.getenv("ORGANISER_PASSWORD", "organiser")
CUSTOMER_USERNAME = os.getenv("CUSTOMER_USERNAME", "customer")
CUSTOMER_PASSWORD = os.getenv("CUSTOMER_PASSWORD", "customer")

USE_MOCK_JWT = os.getenv("USE_MOCK_JWT", "0") == "1"
JWT_SECRET = os.getenv("TEST_JWT_SECRET", "dev-e2e-secret-key-change-in-prod-32bytes")
JWT_ALGORITHM = os.getenv("TEST_JWT_ALGORITHM", "HS256")

POLL_TIMEOUT_SECONDS = float(os.getenv("E2E_POLL_TIMEOUT", "15.0"))
POLL_INTERVAL_SECONDS = float(os.getenv("E2E_POLL_INTERVAL", "0.25"))


def make_mock_jwt(subject: str, roles: list[str]) -> str:
    """Build a local HS256 JWT only when USE_MOCK_JWT=1."""
    now = datetime.now(timezone.utc)
    payload = {
        "sub": subject,
        "roles": roles,
        "realm_access": {"roles": roles},
        "iat": int(now.timestamp()),
        "exp": int((now + timedelta(hours=1)).timestamp()),
    }
    return jwt.encode(payload, JWT_SECRET, algorithm=JWT_ALGORITHM)


def fetch_keycloak_token(username: str, password: str) -> str:
    """Obtain an OIDC access token from Keycloak via Resource Owner Password grant."""
    token_url = f"{KEYCLOAK_URL}/realms/{KEYCLOAK_REALM}/protocol/openid-connect/token"
    data = {
        "grant_type": "password",
        "client_id": KEYCLOAK_CLIENT_ID,
        "username": username,
        "password": password,
    }
    if KEYCLOAK_CLIENT_SECRET:
        data["client_secret"] = KEYCLOAK_CLIENT_SECRET

    resp = httpx.post(token_url, data=data, timeout=10.0)
    assert resp.status_code == 200, f"Keycloak token request failed ({resp.status_code}): {resp.text}"
    return resp.json()["access_token"]


def get_organiser_token() -> str:
    if env_token := os.getenv("ORGANISER_TOKEN"):
        return env_token
    if USE_MOCK_JWT:
        return make_mock_jwt("usr_org_e2e", ["organiser"])
    return fetch_keycloak_token(ORGANISER_USERNAME, ORGANISER_PASSWORD)


def get_customer_token(subject_suffix: str = "single") -> str:
    if env_token := os.getenv("CUSTOMER_TOKEN"):
        return env_token
    if USE_MOCK_JWT:
        return make_mock_jwt(f"usr_cust_{subject_suffix}", ["customer"])
    return fetch_keycloak_token(CUSTOMER_USERNAME, CUSTOMER_PASSWORD)


def auth_headers(
    token: str,
    *,
    idempotency_key: str | None = None,
    if_match: str | None = None,
) -> dict[str, str]:
    """Construct standard OpenAPI headers for protected requests."""
    headers = {
        "Authorization": f"Bearer {token}",
        "X-API-Version": API_VERSION,
        "Content-Type": "application/json",
        "Accept": "application/json",
    }
    if idempotency_key is not None:
        headers["Idempotency-Key"] = idempotency_key
    if if_match is not None:
        headers["If-Match"] = if_match
    return headers


@pytest.fixture(scope="session")
def organiser_token() -> str:
    return get_organiser_token()


@pytest.fixture(scope="session")
def customer_token() -> str:
    return get_customer_token("shared")


@pytest.fixture(scope="session")
def http_client() -> httpx.Client:
    with httpx.Client(timeout=10.0) as client:
        yield client


def test_keycloak_user_tokens_include_subject_and_roles(
    organiser_token: str,
    customer_token: str,
) -> None:
    if USE_MOCK_JWT:
        pytest.skip("Keycloak token claims are not exercised with mock JWTs")

    organiser_claims = jwt.decode(organiser_token, options={"verify_signature": False})
    customer_claims = jwt.decode(customer_token, options={"verify_signature": False})

    assert organiser_claims.get("sub"), "organiser token is missing its subject"
    assert customer_claims.get("sub"), "customer token is missing its subject"
    assert "ORGANIZER" in organiser_claims.get("realm_access", {}).get("roles", [])
    assert "CUSTOMER" in customer_claims.get("realm_access", {}).get("roles", [])


def _create_and_publish_session(
    client: httpx.Client,
    organiser_token: str,
    seat_ids: list[str],
) -> tuple[str, list[dict[str, str]]]:
    """Create venue, seating plan, published event, and READY session."""
    run_id = uuid.uuid4().hex[:8]

    # 1. Create Venue
    venue_resp = client.post(
        f"{CATALOGUE_URL}/venues",
        headers=auth_headers(organiser_token, idempotency_key=str(uuid.uuid4())),
        json={
            "name": f"E2E Cinema {run_id}",
            "address": "1 Via Roma, Turin",
            "timeZone": "Europe/Rome",
        },
    )
    assert venue_resp.status_code == 201, venue_resp.text
    venue_id = venue_resp.json()["venueId"]

    # 2. Create Seating Plan
    seats_payload = [
        {"seatId": sid, "sector": "Main", "row": "A", "number": str(idx + 1)}
        for idx, sid in enumerate(seat_ids)
    ]
    plan_resp = client.post(
        f"{CATALOGUE_URL}/venues/{venue_id}/seating-plans",
        headers=auth_headers(organiser_token, idempotency_key=str(uuid.uuid4())),
        json={"name": f"Screen {run_id}", "seats": seats_payload},
    )
    assert plan_resp.status_code == 201, plan_resp.text
    plan_id = plan_resp.json()["planId"]

    # 3. Create Published Event
    event_resp = client.post(
        f"{CATALOGUE_URL}/events",
        headers=auth_headers(organiser_token, idempotency_key=str(uuid.uuid4())),
        json={
            "title": f"E2E Film Festival {run_id}",
            "description": "End-to-end integration test event",
            "publicationState": "PUBLISHED",
        },
    )
    assert event_resp.status_code == 201, event_resp.text
    event_id = event_resp.json()["eventId"]

    # 4. Create Draft Session (sales window open now, event in summer 2027 CEST +02:00)
    session_resp = client.post(
        f"{CATALOGUE_URL}/events/{event_id}/sessions",
        headers=auth_headers(organiser_token, idempotency_key=str(uuid.uuid4())),
        json={
            "venueId": venue_id,
            "planId": plan_id,
            "startsAt": "2027-07-10T21:00:00+02:00",
            "endsAt": "2027-07-10T23:00:00+02:00",
            "salesOpenAt": "2026-01-01T10:00:00+01:00",
            "salesCloseAt": "2027-07-10T21:00:00+02:00",
            "priceTiers": [
                {
                    "priceTierId": "tier_std",
                    "name": "Standard",
                    "price": {"amount": "12.00", "currency": "EUR"},
                }
            ],
            "seatPrices": [
                {"seatId": sid, "priceTierId": "tier_std"} for sid in seat_ids
            ],
        },
    )
    assert session_resp.status_code == 201, session_resp.text
    session_id = session_resp.json()["sessionId"]

    etag = session_resp.headers.get("ETag")
    if not etag:
        get_ses = client.get(
            f"{CATALOGUE_URL}/sessions/{session_id}",
            headers=auth_headers(organiser_token),
        )
        assert get_ses.status_code == 200, get_ses.text
        etag = get_ses.headers["ETag"]

    # 5. Publish Session (triggers Catalogue -> Inventory & Orders provisioning)
    pub_resp = client.post(
        f"{CATALOGUE_URL}/sessions/{session_id}/publication",
        headers=auth_headers(
            organiser_token,
            idempotency_key=str(uuid.uuid4()),
            if_match=etag,
        ),
    )
    assert pub_resp.status_code == 202, pub_resp.text

    # 6. Poll until session state becomes READY
    deadline = time.monotonic() + POLL_TIMEOUT_SECONDS
    last_state = None
    while time.monotonic() < deadline:
        check_resp = client.get(
            f"{CATALOGUE_URL}/sessions/{session_id}",
            headers=auth_headers(organiser_token),
        )
        assert check_resp.status_code == 200, check_resp.text
        last_state = check_resp.json()["state"]
        if last_state == "READY":
            return session_id, seats_payload
        assert last_state != "FAILED", f"Session provisioning failed: {check_resp.text}"
        time.sleep(POLL_INTERVAL_SECONDS)

    pytest.fail(f"Session {session_id} did not reach READY within {POLL_TIMEOUT_SECONDS}s (last state: {last_state})")

@pytest.mark.parametrize(
    ("authenticated", "status", "code"),
    [(False, 401, "UNAUTHORIZED"), (True, 403, "FORBIDDEN")],
    ids=["missing-token", "customer-token"],
)
def test_inventory_provisioning_requires_service_role(
    http_client: httpx.Client,
    authenticated: bool,
    status: int,
    code: str,
) -> None:
    path = "/internal/sessions/ses_permissions_test/inventory"
    headers = auth_headers(get_customer_token()) if authenticated else {}

    response = http_client.put(f"{INVENTORY_URL}{path}", headers=headers, json={})

    assert response.status_code == status, response.text
    assert response.headers["content-type"].split(";")[0] == "application/problem+json"
    problem = response.json()
    assert problem["status"] == status
    assert problem["code"] == code
    assert problem["instance"] == path

    if status == 401:
        assert response.headers.get("www-authenticate") == "Bearer"

def test_single_customer_end_to_end_flow(
    http_client: httpx.Client,
    organiser_token: str,
    customer_token: str,
) -> None:
    """Verify full flow across Catalogue and Inventory & Orders for 1 customer."""
    seat_ids = ["seat_a1", "seat_a2", "seat_a3"]
    session_id, _ = _create_and_publish_session(http_client, organiser_token, seat_ids)

    # Public seat availability on Inventory & Orders
    seats_resp = http_client.get(
        f"{INVENTORY_URL}/sessions/{session_id}/seats",
        headers={"X-API-Version": API_VERSION, "Accept": "application/json"},
    )
    assert seats_resp.status_code == 200, seats_resp.text
    seat_map = seats_resp.json()
    assert seat_map["sessionId"] == session_id
    assert len(seat_map["items"]) == len(seat_ids)
    assert all(item["status"] == "FREE" for item in seat_map["items"])

    # Customer creates a hold for 2 seats
    hold_idem = str(uuid.uuid4())
    hold_resp = http_client.post(
        f"{INVENTORY_URL}/sessions/{session_id}/holds",
        headers=auth_headers(customer_token, idempotency_key=hold_idem),
        json={"seatIds": ["seat_a1", "seat_a2"]},
    )
    assert hold_resp.status_code == 201, hold_resp.text
    assert "Location" in hold_resp.headers
    hold = hold_resp.json()
    assert hold["state"] == "ACTIVE"
    assert hold["sessionId"] == session_id
    assert hold["total"] == {"amount": "24.00", "currency": "EUR"}
    hold_id = hold["holdId"]

    # Verify hold retrieval
    get_hold_resp = http_client.get(
        f"{INVENTORY_URL}/holds/{hold_id}",
        headers=auth_headers(customer_token),
    )
    assert get_hold_resp.status_code == 200, get_hold_resp.text
    assert get_hold_resp.json()["state"] == "ACTIVE"

    # Verify updated seat availability
    seats_after = http_client.get(
        f"{INVENTORY_URL}/sessions/{session_id}/seats",
        headers={"X-API-Version": API_VERSION, "Accept": "application/json"},
    )
    assert seats_after.status_code == 200, seats_after.text
    statuses = {item["seatId"]: item["status"] for item in seats_after.json()["items"]}
    assert statuses == {"seat_a1": "HELD", "seat_a2": "HELD", "seat_a3": "FREE"}

    # Customer converts hold into an order (PENDING_PAYMENT)
    order_resp = http_client.post(
        f"{INVENTORY_URL}/orders",
        headers=auth_headers(customer_token, idempotency_key=str(uuid.uuid4())),
        json={"holdId": hold_id},
    )
    assert order_resp.status_code == 201, order_resp.text
    order_created = order_resp.json()
    assert order_created["state"] == "PENDING_PAYMENT"
    order_id = order_created["orderId"]

    get_order_resp = http_client.get(
        f"{INVENTORY_URL}/orders/{order_id}",
        headers=auth_headers(customer_token),
    )
    assert get_order_resp.status_code == 200, get_order_resp.text
    order = get_order_resp.json()
    assert order["holdId"] == hold_id
    assert order["total"] == {"amount": "24.00", "currency": "EUR"}


def test_50_concurrent_attempts_same_seat_produce_one_order(
    http_client: httpx.Client,
    organiser_token: str,
    customer_token: str,
) -> None:
    """50 concurrent attempts on the SAME seat: 1 hold wins (201), 49 get 409, 1 order created."""
    total_attempts = 50
    contested_seat = "seat_01"
    session_id, _ = _create_and_publish_session(
        http_client, organiser_token, [contested_seat, "seat_02"]
    )

    def attempt_hold(idx: int) -> tuple[int, dict[str, Any], str]:
        token = (
            make_mock_jwt(f"usr_cust_{idx:02d}", ["customer"])
            if USE_MOCK_JWT
            else customer_token
        )
        with httpx.Client(timeout=15.0) as client:
            resp = client.post(
                f"{INVENTORY_URL}/sessions/{session_id}/holds",
                headers=auth_headers(
                    token, idempotency_key=str(uuid.uuid4())
                ),
                json={"seatIds": [contested_seat]},
            )
            return resp.status_code, resp.json(), token

    with concurrent.futures.ThreadPoolExecutor(max_workers=total_attempts) as pool:
        results = list(pool.map(attempt_hold, range(total_attempts)))

    status_codes = [code for code, _, _ in results]
    winners = [(body, tok) for code, body, tok in results if code == 201]
    conflicts = [code for code in status_codes if code == 409]

    assert all(code in (201, 409) for code in status_codes), f"Unexpected status codes: {status_codes}"
    assert len(winners) == 1, f"Expected exactly 1 winning hold, got {len(winners)}"
    assert len(conflicts) == total_attempts - 1

    winning_hold, winning_token = winners[0]
    assert winning_hold["items"][0]["seatId"] == contested_seat

    # Convert the single winning hold into exactly 1 order
    order_resp = http_client.post(
        f"{INVENTORY_URL}/orders",
        headers=auth_headers(
            winning_token, idempotency_key=str(uuid.uuid4())
        ),
        json={"holdId": winning_hold["holdId"]},
    )
    assert order_resp.status_code == 201, order_resp.text
    order_created = order_resp.json()
    assert order_created["state"] == "PENDING_PAYMENT"

    # Verify seat_01 is no longer FREE while seat_02 remains FREE
    seats_resp = http_client.get(
        f"{INVENTORY_URL}/sessions/{session_id}/seats",
        headers={"X-API-Version": API_VERSION, "Accept": "application/json"},
    )
    assert seats_resp.status_code == 200, seats_resp.text
    statuses = {item["seatId"]: item["status"] for item in seats_resp.json()["items"]}
    assert statuses[contested_seat] != "FREE"
    assert statuses["seat_02"] == "FREE"
