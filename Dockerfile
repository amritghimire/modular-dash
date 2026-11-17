# Multi-stage build for ModularDash
# Build on bookworm (glibc 2.36) so the binary matches the debian:bookworm-slim
# runtime. (rustlang/rust:nightly-slim tracks the latest Debian — now trixie/glibc
# 2.39 — which produced a "GLIBC_2.39 not found" crash at runtime.) The workspace is
# edition 2021 with no nightly features, so stable is sufficient.
# SQLx 0.7.4 relies on unit-type fallback removed in newer Rust releases.
# Keep the compiler aligned with the version used for local verification.
FROM rust:1.93.0-slim-bookworm as builder

# Install system dependencies
RUN apt-get update && apt-get install -y \
    pkg-config \
    libssl-dev \
    libpq-dev \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/*

# Set working directory
WORKDIR /app

# Use the committed .sqlx query cache instead of a live DB for sqlx's
# compile-time query verification (no database is available during build).
ENV SQLX_OFFLINE=true

# Copy manifests
COPY Cargo.toml Cargo.lock ./
COPY modular-dash-core/Cargo.toml ./modular-dash-core/
COPY modular-dash-plugins/Cargo.toml ./modular-dash-plugins/
COPY plugins/gold-silver-plugin/Cargo.toml ./plugins/gold-silver-plugin/
COPY plugins/forex-plugin/Cargo.toml ./plugins/forex-plugin/
COPY plugins/currency-analysis-plugin/Cargo.toml ./plugins/currency-analysis-plugin/
COPY plugins/gov-notices-plugin/Cargo.toml ./plugins/gov-notices-plugin/
COPY plugins/news-plugin/Cargo.toml ./plugins/news-plugin/
COPY plugins/nepse-plugin/Cargo.toml ./plugins/nepse-plugin/
COPY plugins/bank-rates-plugin/Cargo.toml ./plugins/bank-rates-plugin/
COPY plugins/macro-plugin/Cargo.toml ./plugins/macro-plugin/

# Create dummy source files to cache dependencies
RUN mkdir -p modular-dash-core/src \
    modular-dash-plugins/src \
    plugins/gold-silver-plugin/src \
    plugins/forex-plugin/src \
    plugins/currency-analysis-plugin/src \
    plugins/gov-notices-plugin/src \
    plugins/news-plugin/src \
    plugins/nepse-plugin/src \
    plugins/bank-rates-plugin/src \
    plugins/macro-plugin/src
RUN echo 'fn main() {}' > modular-dash-core/src/main.rs
RUN echo '' > modular-dash-plugins/src/lib.rs
RUN echo '' > plugins/gold-silver-plugin/src/lib.rs
RUN echo '' > plugins/forex-plugin/src/lib.rs
RUN echo '' > plugins/currency-analysis-plugin/src/lib.rs
RUN echo '' > plugins/gov-notices-plugin/src/lib.rs
RUN echo '' > plugins/news-plugin/src/lib.rs
RUN echo '' > plugins/nepse-plugin/src/lib.rs
RUN echo '' > plugins/bank-rates-plugin/src/lib.rs
RUN echo '' > plugins/macro-plugin/src/lib.rs

# Build dependencies
RUN cargo build --locked --release --package modular-dash-core --bin modular-dash

# Copy source code
COPY . .

# Bump source mtimes so cargo rebuilds over the cached dummy-source artifacts.
# Without this, COPY'd files can be older than the stub build's outputs and
# cargo skips recompilation, shipping the dummy `fn main(){}` binary.
RUN find . -path ./target -prune -o -name '*.rs' -print -exec touch {} + \
    && cargo build --locked --release --package modular-dash-core --bin modular-dash

# MIH builder stage: compile the standalone `mih` binary from the in-repo MIH
# source (mih/). Built on bookworm so its glibc matches the runtime image.
FROM python:3.12-slim-bookworm as mih-builder
RUN apt-get update && apt-get install -y --no-install-recommends git binutils \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /mih
COPY mih/ ./
RUN pip install --no-cache-dir -e '.[live,build]' && bash scripts/build-binary.sh
# -> /mih/dist/mih/ (self-contained; no Python runtime needed)

# Public browser speech assets; no inference service or runtime Python dependency.
FROM python:3.12-slim-bookworm as tts-assets
WORKDIR /prepare
COPY scripts/prepare-nepali-tts.py ./scripts/prepare-nepali-tts.py
COPY vendor/shruti-0.9.0.zip ./vendor/shruti-0.9.0.zip
RUN python3 scripts/prepare-nepali-tts.py --output /tts-assets

# Runtime stage
FROM debian:bookworm-slim as runtime

# Install runtime dependencies
RUN apt-get update && apt-get install -y \
    ca-certificates \
    libpq5 \
    libssl3 \
    curl \
    poppler-utils \
    && rm -rf /var/lib/apt/lists/*

# yt-dlp (standalone binary — no Python needed) for parliament-session caption analysis.
# Pick the binary matching the build arch (amd64 vs arm64). Pinned so a rebuild can't pull
# in an untested release; bump YTDLP_VERSION when YouTube changes break caption fetching.
ARG YTDLP_VERSION=2026.08.19
RUN arch="$(uname -m)"; \
    case "$arch" in \
      aarch64|arm64) f=yt-dlp_linux_aarch64 ;; \
      *) f=yt-dlp_linux ;; \
    esac; \
    curl -fsSL "https://github.com/yt-dlp/yt-dlp/releases/download/${YTDLP_VERSION}/$f" \
      -o /usr/local/bin/yt-dlp && chmod +x /usr/local/bin/yt-dlp

# yt-dlp needs a JavaScript runtime to solve YouTube's player challenge. Without one it
# fails with "n challenge solving failed" and "The page needs to be reloaded". The yt-dlp
# binary already bundles the challenge solver scripts; Deno is the runtime it looks for.
COPY --from=denoland/deno:bin-2.9.7 /deno /usr/local/bin/deno

# nrb.org.np serves an incomplete TLS chain (leaf only, missing the
# "GeoTrust TLS RSA CA G1" intermediate). OpenSSL can't build the chain and the
# forex fetch fails with "unable to get local issuer certificate". Install the
# intermediate into the trust store so the chain resolves to the DigiCert root.
COPY docker/certs/GeoTrustTLSRSACAG1.pem /usr/local/share/ca-certificates/GeoTrustTLSRSACAG1.crt
RUN update-ca-certificates

# Create app user
RUN useradd --create-home --shell /bin/bash app

# Set working directory
WORKDIR /app

# glibc keeps what large allocations free: its mmap threshold grows after the first 19 MB
# Argon2 buffer is freed, so later sign-ins allocate from the heap and it is never returned
# (60 sign-ins took the server from 46 to 764 MB). A fixed threshold returns them at once,
# and two arenas stop each busy thread from holding its own.
ENV MALLOC_MMAP_THRESHOLD_=131072 MALLOC_ARENA_MAX=2

# Copy binary from builder stage
COPY --from=builder /app/target/release/modular-dash /usr/local/bin/modular-dash

# Copy the standalone MIH directory; the nepse plugin invokes its executable as `mih`.
COPY --from=mih-builder /mih/dist/mih/ /opt/mih/
RUN ln -s /opt/mih/mih /usr/local/bin/mih

# Copy static files and templates
COPY static/ ./static/
COPY --from=tts-assets /tts-assets/ ./static/tts/assets/
COPY templates/ ./templates/
COPY migrations/ ./migrations/

# Change ownership to app user
RUN chown -R app:app /app

# MIH's price store lives here on a named volume. Creating it owned by `app` in the image
# matters: Docker seeds a fresh named volume from the image's mountpoint, so this is what
# makes the volume writable by the non-root user the container runs as.
RUN mkdir -p /var/lib/mih && chown -R app:app /var/lib/mih

# Switch to app user
USER app

# Expose port
EXPOSE 8080

# Health check
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -f http://localhost:8080/health || exit 1

# Run the application
CMD ["modular-dash"]
