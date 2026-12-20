# Cache the Rust toolchain and dependency build separately (L26).
FROM rust:1.94-bookworm AS chef
WORKDIR /app
RUN cargo install cargo-chef --version 0.1.71 --locked

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json ./recipe.json
RUN cargo chef cook --release --recipe-path recipe.json

# Embed the configuration and migrations. Check SQL against committed metadata (L17, L20).
COPY Cargo.toml Cargo.lock ./
COPY config/default.toml ./config/default.toml
COPY migrations ./migrations
COPY .sqlx ./.sqlx
COPY src ./src
ENV SQLX_OFFLINE=true
RUN cargo build --locked --release --bin inventory-orders

# The runtime has no shell or curl. Compile a standalone HTTP probe (L25, L26).
COPY healthcheck.rs ./
RUN rustc --edition=2024 -O -C strip=symbols healthcheck.rs -o /app/healthcheck

# Run only the service and its probe as an unprivileged user (L26).
FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
WORKDIR /app
COPY --from=builder --chown=65532:65532 /app/target/release/inventory-orders /app/inventory-orders
COPY --from=builder --chown=65532:65532 /app/healthcheck /app/healthcheck
USER 65532:65532
ENV PORT=8082
EXPOSE 8082
HEALTHCHECK --interval=5s --timeout=3s --start-period=10s --retries=20 CMD ["/app/healthcheck"]
ENTRYPOINT ["/app/inventory-orders"]
