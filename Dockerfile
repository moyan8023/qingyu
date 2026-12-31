# Build the image on a computer, not on the router.
FROM python:3.12-slim-bookworm AS setup
RUN pip install --no-cache-dir cryptography
COPY tools/setup.py /opt/setup.py
ENTRYPOINT ["python3", "/opt/setup.py"]

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY static ./static
RUN cargo build --release --locked

FROM node:22-bookworm-slim AS node
FROM python:3.12-slim-bookworm AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends libstdc++6 libatomic1 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=build /src/target/release/qingyu /opt/qingyu
RUN node --version && python3 --version
ENTRYPOINT ["/opt/qingyu", "-lan", "-data", "/state/private"]
