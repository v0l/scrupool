FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends cmake clang && rm -rf /var/lib/apt/lists/*
ARG SCRUPLE_REV=77932b4bb05b29165f86f3ede6e6a39485874ae2
RUN cargo install --locked --git https://github.com/TekkadanPlays/scruple.git --rev ${SCRUPLE_REV} --root /out scruple

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --uid 10001 scruple && mkdir /data && chown scruple /data
COPY --from=build /out/bin/scruple /usr/local/bin/scruple
USER scruple
VOLUME /data
CMD ["scruple", "node", "--data-dir", "/data"]
