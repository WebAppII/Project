FROM rust:1.94-bookworm AS builder

RUN apt-get update \
    && apt-get install -y --no-install-recommends musl-tools \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-unknown-linux-musl

WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations

ENV CC_x86_64_unknown_linux_musl=musl-gcc
RUN cargo build --locked --release --bin inventory-orders --target x86_64-unknown-linux-musl

COPY healthcheck.rs ./
RUN rustc --edition=2024 --target x86_64-unknown-linux-musl -O -C strip=symbols healthcheck.rs -o /app/healthcheck

FROM scratch AS runtime

WORKDIR /app

COPY --from=builder --chown=65532:65532 /app/target/x86_64-unknown-linux-musl/release/inventory-orders /app/inventory-orders
COPY --from=builder --chown=65532:65532 /app/healthcheck /app/healthcheck
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt

USER 65532:65532
ENV PORT=8082

EXPOSE 8082

HEALTHCHECK --interval=5s --timeout=3s --start-period=10s --retries=20 CMD ["/app/healthcheck"]
ENTRYPOINT ["/app/inventory-orders"]
