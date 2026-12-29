# No BuildKit features here: without buildx, Compose uses the classic builder.
FROM rust:1-trixie AS build

WORKDIR /src
# Only what the program is made of, so that new questions need no compilation.
COPY Cargo.toml Cargo.lock ./
COPY migration migration
COPY src src
RUN cargo build --release --locked \
    && cp target/release/matheworkout-cli /usr/local/bin/ \
    && rm -rf target

FROM debian:trixie-slim

# pandoc and rsvg-convert make the Word files, curl is for the health check.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl librsvg2-bin pandoc \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home app

WORKDIR /app
COPY --from=build /usr/local/bin/matheworkout-cli /usr/local/bin/
COPY config/production.yaml config/
COPY assets/static assets/static
# Browsers get these instead, see `precompressed` in config/production.yaml.
RUN find assets/static -type f \( -name '*.css' -o -name '*.js' -o -name '*.svg' \) -exec gzip -9 -k {} +
COPY assets/views assets/views
COPY assets/word assets/word
COPY content content
COPY docker-entrypoint.sh /usr/local/bin/

ENV LOCO_ENV=production
USER app
EXPOSE 5150
HEALTHCHECK --start-period=60s --interval=30s --timeout=5s \
    CMD curl -fsS -o /dev/null http://localhost:5150/_readiness
CMD ["sh", "/usr/local/bin/docker-entrypoint.sh"]
