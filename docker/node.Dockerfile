FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
ARG SCRUPLE_REV=72d4e70d43062560803270058fb3a5acc6e38a89
RUN cargo install --locked --git https://github.com/v0l/scruple.git --rev ${SCRUPLE_REV} --root /out scruple

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 scruple && mkdir /data && chown scruple /data
COPY --from=build /out/bin/scruple /usr/local/bin/scruple
USER scruple
VOLUME /data
CMD ["scruple", "node", "--data-dir", "/data"]
