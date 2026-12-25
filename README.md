# MatheWorkout

Practice for the Austrian high school certificate exam (Matura) in maths.
Live at [matheworkout.at](https://matheworkout.at/).

Built with [Loco](https://loco.rs) (Rust), Postgres, server-rendered Tera templates, HTMX and KaTeX.

## Run locally

```sh
docker run -d --name matheworkout-pg -p 127.0.0.1:5432:5432 \
  -e POSTGRES_USER=loco -e POSTGRES_PASSWORD=loco -e POSTGRES_DB=matheworkout_development postgres:18-alpine
docker run -d --name matheworkout-mail -p 1025:1025 -p 8025:8025 axllent/mailpit
cargo loco start --server-and-worker   # http://localhost:5150, mail at http://localhost:8025
```

## Test

```sh
docker exec matheworkout-pg createdb -U loco matheworkout_test
cargo test
cargo clippy --all-targets -- -D warnings
```
