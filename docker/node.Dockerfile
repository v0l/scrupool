FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
ARG SCRUPLE_REV=e6b4e044f23c22381de4d5dc9f2735215525ca10
RUN cargo install --locked --git https://github.com/scruple-money/scruple.git --rev ${SCRUPLE_REV} --root /out scruple

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 scruple && mkdir /data && chown scruple /data
COPY --from=build /out/bin/scruple /usr/local/bin/scruple
USER scruple
VOLUME /data
CMD ["scruple", "node", "--data-dir", "/data"]
