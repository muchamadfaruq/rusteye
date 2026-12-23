# Stage 1: Build Rust binary
FROM rust:1-slim-bookworm AS builder

WORKDIR /build

# Cache dependencies layer
COPY Cargo.toml Cargo.lock* ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo build --release && rm -rf src

# Build application
COPY src ./src
COPY migrations ./migrations
RUN touch src/main.rs && cargo build --release && strip target/release/rusteye

# Stage 2: Minimal runtime with ffmpeg, ca-certificates & headless OpenCV (YuNet ONNX)
FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ffmpeg \
        ca-certificates \
        python3 \
        python3-venv \
        libglib2.0-0 \
        libgomp1 \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -m venv /opt/venv \
    && /opt/venv/bin/pip install --no-cache-dir --only-binary=:all: opencv-python-headless \
    && useradd -m -u 1000 -s /usr/sbin/nologin rusteye

ENV PATH="/opt/venv/bin:$PATH"

WORKDIR /app

COPY --from=builder /build/target/release/rusteye /app/rusteye
COPY static /app/static
COPY migrations /app/migrations
COPY scripts /app/scripts
COPY models /app/models

RUN mkdir -p /app/data /app/recordings /app/faces && chown -R rusteye:rusteye /app

USER rusteye

EXPOSE 8080

CMD ["/app/rusteye"]
