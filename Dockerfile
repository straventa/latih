# `latih` alone in an empty image, run by a user that is not root.
#
#   docker build -t latih .
#
# See README.md for how to run it.
FROM rust:1-alpine AS build
# Alpine drops old package versions, so a pinned one would stop the build.
# hadolint ignore=DL3018
RUN apk add --no-cache musl-dev
# The version of rust-toolchain.toml, which is not copied: its extra targets are
# not needed here.
RUN rustup toolchain install 1.101.0 --profile minimal
ENV RUSTUP_TOOLCHAIN=1.101.0
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --locked --release -p latih --config profile.release.strip=true \
    && mkdir /data

FROM scratch
COPY --from=build /src/target/release/latih /usr/local/bin/latih
COPY --from=build --chown=65532:65532 /data /data
WORKDIR /data
USER 65532:65532
EXPOSE 8520
ENTRYPOINT ["/usr/local/bin/latih"]
# Inside a container Latih must listen for others, so LATIH_TOKEN is needed.
CMD ["up", "--bind", "0.0.0.0", "--public-url", "http://127.0.0.1:8520"]
