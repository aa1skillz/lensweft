# F4 Format 5 production-port qualification image (PROPOSED).
# Build from the repository root of the candidate checkout:
#   docker build -f qa/f4-qualification/docker/Dockerfile -t lensweft-f4q .
# The toolchain is the repository's rust-toolchain.toml (1.99.1). Crates are fetched once,
# at build time, against the committed lock files (--locked); the run needs no network.
FROM rust:1.99.1-bookworm
RUN apt-get update \
 && apt-get install -y --no-install-recommends python3 util-linux procps git \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . /src
RUN rustup show active-toolchain && rustup component add rustfmt clippy \
 && cargo fetch --locked \
 && cargo fetch --locked --manifest-path qa/f4-qualification/Cargo.toml
ENV CARGO_NET_OFFLINE=true
RUN cargo build --release --locked --manifest-path qa/f4-qualification/Cargo.toml --target-dir /build/q \
 && cargo test -p lensweft-queue --release --locked --no-run --target-dir /build/t
ENTRYPOINT ["/bin/bash", "/src/qa/f4-qualification/docker/qualify.sh"]
CMD ["all"]
