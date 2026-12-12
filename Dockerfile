# syntax=docker/dockerfile:1
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked

FROM debian:stable-slim
RUN useradd --system --create-home --home-dir /data titan
COPY --from=build /src/target/release/titan /usr/local/bin/titan
USER titan
WORKDIR /data
VOLUME /data
EXPOSE 25565/tcp
ENTRYPOINT ["titan"]
