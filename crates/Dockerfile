# The gateway's image: docker build -t lemon8s-gateway crates
# The CLI alone: docker build --target cli --output <directory> crates
# The CLI for Windows: docker build --target cli-windows --output <directory> crates
FROM docker.io/library/rust:1.100.0-slim-trixie@sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe AS build
# The image's own toolchain is the one rust-toolchain.toml pins, without its lint components.
ENV RUSTUP_TOOLCHAIN=1.100.0
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p gateway -p cli

FROM scratch AS cli
COPY --from=build /src/target/release/lemon8s /lemon8s

FROM docker.io/library/rust:1.100.0-slim-trixie@sha256:6f14b2b4b278ec0d50aa1d69541c304ce0f95e0f6268487aa9924af1c2e9aebe AS build-windows
ENV RUSTUP_TOOLCHAIN=1.100.0
RUN apt-get update \
  && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 \
  && rm -rf /var/lib/apt/lists/* \
  && rustup target add x86_64-pc-windows-gnu
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p cli --target x86_64-pc-windows-gnu

FROM scratch AS cli-windows
COPY --from=build-windows /src/target/x86_64-pc-windows-gnu/release/lemon8s.exe /lemon8s.exe

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:29ee70762214fe8190cea04ef1c0a84a8365879e047ce8f911ae5a5ab2355fa2
COPY --from=build /src/target/release/lemon8s-gateway /lemon8s-gateway
USER 10002:10002
ENTRYPOINT ["/lemon8s-gateway"]
