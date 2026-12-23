//! Authentication and role checks using test tokens and a local JWKS server (L23, L24).

use crate::auth::{
    JwtVerifier,
    jwks::CachedKeys,
    jwt::{AccessTokenClaims, RealmAccess},
    middleware::has_inventory_provisioner_role,
};

use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use tokio::{net::TcpListener, sync::oneshot, task::JoinHandle};

mod fixtures;
mod integration;
mod unit;

pub(super) use fixtures::jwks;
use fixtures::*;
pub(crate) use fixtures::{admin_token, organiser_token, router_test_credentials, ticketing_token};
