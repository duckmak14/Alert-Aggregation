# --------- build ---------
FROM rust:1-slim-bookworm AS builder
WORKDIR /app

# Cache dependency build: build một main rỗng trước, rồi mới chép mã thật.
COPY Cargo.toml Cargo.lock* ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src

COPY src ./src
COPY migrations ./migrations
RUN touch src/main.rs && cargo build --release

# --------- runtime ---------
FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app

COPY --from=builder /app/target/release/alert-api /app/alert-api
COPY appsettings.json /app/appsettings.json

# OpenShift chạy bằng UID ngẫu nhiên thuộc group 0.
RUN chgrp -R 0 /app && chmod -R g=u /app
USER 1001

ENV CONTENT_ROOT=/app
EXPOSE 5000
CMD ["/app/alert-api"]
