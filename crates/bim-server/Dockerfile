# API server + static web app in one image. Build from the REPO ROOT:
#   docker build -f crates/bim-server/Dockerfile -t buildsim-server .
# Run with DATABASE_URL set (see docker-compose.yml); listens on $BIND_ADDR, else $PORT, else 8081; serves web/ at /.
FROM rust:1.90-slim-bookworm AS build
# wasm-bindgen-cli from crates.io at the exact version of the wasm-bindgen crate (Cargo.toml pins
# it); the same build as CI's wasm job, so its size budget and browser tests cover this file
RUN rustup target add wasm32-unknown-unknown \
 && cargo install wasm-bindgen-cli --version 0.2.92 --locked
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY rules ./rules
RUN cargo build -p bim-wasm --target wasm32-unknown-unknown --release --locked \
 && wasm-bindgen target/wasm32-unknown-unknown/release/bim_wasm.wasm --target web --out-dir /out/pkg
# The workspace release profile is size-tuned for wasm; the server wants speed.
RUN CARGO_PROFILE_RELEASE_OPT_LEVEL=3 cargo build -p bim-server --release --locked \
 && cp target/release/bim-server /out/bim-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --no-create-home bim
COPY --from=build /out/bim-server /usr/local/bin/bim-server
COPY web/ /app/web/
COPY rules/ /app/web/rules/
COPY --from=build /out/pkg /app/web/pkg
RUN rm -rf /app/web/Dockerfile /app/web/nginx.conf /app/web/README.md /app/web/*.test.mjs /app/web/e2e \
          /app/web/build.sh /app/web/build.ps1
ENV WEB_DIR=/app/web
USER bim
EXPOSE 8081
CMD ["bim-server"]
