# syntax=docker/dockerfile:1

FROM --platform=linux/amd64 debian:trixie-20261218-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS base

FROM --platform=linux/amd64 rust:1.100.1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS toolchain

FROM base AS tailwind
ADD --checksum=sha256:e47695cee3f0d90623a91f3939b08bdee610eb5ad99340adff9d4145b284d6cc --chmod=755 \
    https://github.com/tailwindlabs/tailwindcss/releases/download/v4.3.5/tailwindcss-linux-x64 \
    /usr/local/bin/tailwindcss

FROM tailwind AS css
WORKDIR /src/ui
COPY ui/styles styles
COPY ui/templates templates
RUN tailwindcss --input styles/app.css --output static/app.css --minify

FROM base AS litestream
ADD --checksum=sha256:c6bf22d41d4d33a1b7bdcab72babba74f412d20b3404ac4079dd32902c914cb6 \
    https://github.com/benbjohnson/litestream/releases/download/v0.5.21/litestream-0.5.21-linux-x86_64.tar.gz \
    /tmp/litestream.tar.gz
RUN tar --extract --gzip --file /tmp/litestream.tar.gz --directory /usr/local/bin --no-same-owner litestream

FROM toolchain AS dev
RUN rustup component add rustfmt clippy
COPY --from=tailwind /usr/local/bin/tailwindcss /usr/local/bin/tailwindcss
# Named volumes mounted here inherit this ownership.
ENV CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target
RUN useradd --uid 1000 --create-home dev \
    && install -d -o dev -g dev "$CARGO_HOME" "$CARGO_TARGET_DIR"
USER dev
WORKDIR /work

FROM toolchain AS build
WORKDIR /src/server
COPY server/Cargo.toml server/Cargo.lock ./
# Compiles only the dependencies, in a layer that source changes do not invalidate.
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked
COPY server ./
COPY ui ../ui
COPY --from=css /src/ui/static/app.css ../ui/static/app.css
# COPY keeps the original mtimes, which cargo would see as older than the placeholder build.
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

FROM base AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 mydrawers \
    && useradd --uid 10001 --gid 10001 --no-create-home --shell /usr/sbin/nologin mydrawers \
    && install -d -o mydrawers -g mydrawers -m 0700 /data
COPY --from=litestream /usr/local/bin/litestream /usr/local/bin/litestream
COPY --chmod=644 docker/litestream.yml /etc/litestream.yml
COPY --chmod=755 docker/entrypoint.sh /usr/local/bin/entrypoint.sh
COPY --from=build /src/server/target/release/mydrawers /usr/local/bin/mydrawers
USER 10001:10001
VOLUME /data
EXPOSE 8080
STOPSIGNAL SIGTERM
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --start-interval=1s \
    CMD ["mydrawers", "healthcheck"]
ENTRYPOINT ["entrypoint.sh"]
CMD ["serve"]
