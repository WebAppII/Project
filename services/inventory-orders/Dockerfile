# Cache the Rust toolchain and dependency build separately (L26).
FROM rust:1.94-bookworm AS chef
WORKDIR /app

# Build static Linux binaries for the current container architecture.
RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools \
    && rm -rf /var/lib/apt/lists/*

RUN case "$(uname -m)" in \
        x86_64) echo x86_64-unknown-linux-musl ;; \
        aarch64) echo aarch64-unknown-linux-musl ;; \
        *) echo "Unsupported architecture" >&2; exit 1 ;; \
    esac > /musl-target \
    && rustup target add "$(cat /musl-target)"

RUN cargo install cargo-chef --version 0.1.71 --locked

# Prepare the dependency recipe (L26).
FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo chef prepare --recipe-path recipe.json

# Cache dependencies independently of application source changes (L26).
FROM chef AS builder
COPY --from=planner /app/recipe.json ./recipe.json

RUN cargo chef cook \
    --release \
    --target "$(cat /musl-target)" \
    --recipe-path recipe.json

# Embed configuration and migrations.
# Check SQL against committed metadata (L17, L20).
COPY Cargo.toml Cargo.lock ./
COPY config/default.toml ./config/default.toml
COPY migrations ./migrations
COPY .sqlx ./.sqlx
COPY src ./src

ENV SQLX_OFFLINE=true

RUN cargo build --locked --release \
    --target "$(cat /musl-target)" \
    --bin inventory-orders \
    && cp "target/$(cat /musl-target)/release/inventory-orders" \
          /app/inventory-orders

# Compile a standalone HTTP probe for the shell-free runtime (L25, L26).
COPY healthcheck.rs ./

RUN rustc --edition=2024 \
    --target "$(cat /musl-target)" \
    -O -C strip=symbols \
    healthcheck.rs -o /app/healthcheck

# Reject binaries that require a dynamic loader or shared libraries.
RUN set -eu; \
    for binary in /app/inventory-orders /app/healthcheck; do \
        readelf -h "$binary" > /dev/null; \
        if readelf -l "$binary" | grep -q INTERP \
            || readelf -d "$binary" | grep -q NEEDED; then \
            echo "Unexpected dynamic dependency in $binary" >&2; \
            exit 1; \
        fi; \
    done

# Minimal runtime without a shell or C runtime libraries (L26).
FROM gcr.io/distroless/static-debian13:nonroot AS runtime

WORKDIR /app

COPY --from=builder --chown=65532:65532 /app/inventory-orders /app/inventory-orders
COPY --from=builder --chown=65532:65532 /app/healthcheck /app/healthcheck

# Run the service as an unprivileged user (L26).
USER 65532:65532

ENV PORT=8082
EXPOSE 8082

HEALTHCHECK --interval=5s --timeout=3s --start-period=10s --retries=20 CMD ["/app/healthcheck"]

ENTRYPOINT ["/app/inventory-orders"]
