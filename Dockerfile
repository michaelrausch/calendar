# Stage 1: build the Svelte frontend (web/build), which the Rust binary embeds.
FROM node:24-bookworm-slim AS web
WORKDIR /app/web
COPY web/package.json web/package-lock.json web/.npmrc ./
RUN npm ci
COPY web/ ./
RUN npm run build

# Stage 2: build the server with the frontend embedded.
FROM rust:1-alpine AS server
RUN apk add --no-cache musl-dev
WORKDIR /app
# Cache dependencies separately from the app's own code.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && touch src/lib.rs \
    && cargo build --release --locked \
    && rm -rf src
COPY src/ src/
COPY migrations/ migrations/
COPY --from=web /app/web/build web/build
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

# Stage 3: minimal runtime.
FROM alpine:3
RUN apk add --no-cache ca-certificates \
    && adduser -S -D -H -u 10001 calendar \
    && mkdir /data && chown calendar /data
COPY --from=server /app/target/release/calendar /usr/local/bin/calendar
USER calendar
ENV CALENDAR_CONFIG=/config/config.toml \
    CALENDAR__LISTEN=0.0.0.0:8080 \
    CALENDAR__DATABASE__PATH=/data/calendar.db
VOLUME /data
EXPOSE 8080
CMD ["calendar"]
