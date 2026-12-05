# Sendcast in a container: a static musl binary on an empty base image.
# Build for both architectures with:
#   docker buildx build --platform linux/amd64,linux/arm64 -t sendcast .
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev gcc g++ make cmake perl
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY templates templates
COPY static static
COPY docs docs
COPY examples examples
RUN cargo build --release --locked --bin sendcast && cp target/release/sendcast /sendcast

FROM scratch
COPY --from=build /sendcast /sendcast
# CA certificates for the platforms' https APIs.
COPY --from=build /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
ENV SENDCAST_DATA_DIR=/data \
    SENDCAST_LISTEN=0.0.0.0:8484
VOLUME /data
EXPOSE 8484
ENTRYPOINT ["/sendcast"]
CMD ["serve"]
