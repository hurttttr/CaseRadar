FROM rust:1-slim-bookworm AS build
WORKDIR /code
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY migrations migrations
COPY static static
COPY deploy/package.sh deploy/package.sh
RUN cargo build --release --locked && sh deploy/package.sh
FROM scratch
COPY --from=build /runtime/ /
USER 10001:10001
ENV MALLOC_ARENA_MAX=2 MALLOC_MMAP_THRESHOLD_=131072 MALLOC_TRIM_THRESHOLD_=131072 SQLITE_TMPDIR=/data DB_PATH=/data/monitor.sqlite3 BIND_ADDR=0.0.0.0:8080 TZ=Asia/Shanghai
ENTRYPOINT ["/app/case-monitor"]
CMD ["serve"]


