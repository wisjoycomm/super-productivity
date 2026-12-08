FROM rust:1-slim AS builder
WORKDIR /app
COPY Cargo.toml ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
RUN useradd -m -u 1000 syncuser && mkdir -p /data && chown syncuser:syncuser /data
USER syncuser
WORKDIR /app
COPY --from=builder /app/target/release/sp-sync-server /usr/local/bin/sp-sync-server
ENV SP_SYNC_BIND=0.0.0.0:8080
ENV SP_SYNC_DATA_DIR=/data
EXPOSE 8080
CMD ["sp-sync-server"]
