# Multi-stage zero-dependency Rust build (std-only, 0 external crates)
FROM rust:1.83-alpine AS builder
RUN apk add --no-cache curl
WORKDIR /src
COPY Cargo.toml ./
COPY src ./src
RUN cargo test --release && cargo build --release

FROM alpine:3.21
RUN apk add --no-cache curl ca-certificates \
    && adduser -D -u 1000 router
WORKDIR /app
COPY --from=builder /src/target/release/tg-llm-router /usr/local/bin/tg-llm-router
COPY knowledge ./knowledge

USER 1000:1000
EXPOSE 8080 9287
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -fsS http://127.0.0.1:9287/healthz || curl -fsS http://127.0.0.1:8080/healthz || exit 1

ENTRYPOINT ["/usr/local/bin/tg-llm-router"]
CMD ["--config", "/config/config.yaml"]
