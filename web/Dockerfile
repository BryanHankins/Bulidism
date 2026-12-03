# Static hosting for the buildsim web app (Railway, Render, Fly, or any Docker host).
# Build from the REPO ROOT so the wasm is compiled from source:
#   docker build -f web/Dockerfile -t buildsim .
FROM rust:1.90-slim-bookworm AS wasm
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

FROM nginx:alpine
COPY web/ /usr/share/nginx/html/
COPY rules/ /usr/share/nginx/html/rules/
COPY --from=wasm /out/pkg /usr/share/nginx/html/pkg
COPY web/nginx.conf /etc/nginx/conf.d/default.conf
RUN rm -f /usr/share/nginx/html/Dockerfile /usr/share/nginx/html/nginx.conf /usr/share/nginx/html/README.md /usr/share/nginx/html/*.test.mjs \
 && rm -rf /usr/share/nginx/html/e2e
EXPOSE 80
