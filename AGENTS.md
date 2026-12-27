# Agent guide for this Loco app

This is a [Loco](https://loco.rs) app — **Rails for Rust**. When you are unsure
how something should work here, the answer is almost always "the way Rails does
it." Where Loco diverges, it is because Rust forced it.

## Read this first

A complete Loco skill ships with this app at **`.claude/skills/loco/`**, matched
to the exact `loco-rs` version in `Cargo.toml`:

| File | What it gives you |
|---|---|
| `.claude/skills/loco/SKILL.md` | start here — the router, `AppContext`, project layout, CLI |
| `.claude/skills/loco/doctrine.md` | what good Loco code looks like; read before writing any |
| `.claude/skills/loco/api-index.md` | every public `loco_rs` symbol, generated from rustdoc — **check here before guessing an API name** |
| `.claude/skills/loco/recipes/` | how to add a model, endpoint, worker, task, mailer, middleware, auth, tests |

The same skill is also copied to **`.agents/skills/loco/`**, where Zed, Cursor and
other Agent Skills clients look for it; the two copies are identical.

If your tool supports Agent Skills, it will load `SKILL.md` automatically. If
not, read it directly — it is a normal markdown file.

## The three rules that prevent most mistakes

1. **Generate, then edit.** `cargo loco generate <thing>` writes the file *and*
   the wiring. Rust has no autoloading; hand-wiring is how "the handler exists
   but 404s" happens.
2. **Use the batteries.** This app already has an ORM, queue, scheduler, mailer,
   task runner, storage, cache, and test harness. Adding a crate for something
   Loco already does is the most common mistake.
3. **Fat model, slim controller.** Domain logic on the model; handlers parse,
   call a model method, and render.

## Before you call it done

```sh
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
```

### Running the tests

The request tests (`tests/`) need Postgres; the unit tests (`cargo test --lib`) do not.
If every request test fails with `PoolTimedOut`, no database is running.
Start a throwaway one on its own port and point the tests at it:

```sh
podman run -d --rm --name matheworkout-test-pg -p 127.0.0.1:55432:5432 \
  --tmpfs /var/lib/postgresql \
  -e POSTGRES_USER=loco -e POSTGRES_PASSWORD=loco -e POSTGRES_DB=matheworkout_test \
  docker.io/library/postgres:18-alpine -c fsync=off -c max_connections=300
until podman exec matheworkout-test-pg pg_isready -h 127.0.0.1 -U loco; do sleep 1; done

export DATABASE_URL=postgres://loco:loco@127.0.0.1:55432/matheworkout_test
export DB_CONNECT_TIMEOUT=10000
cargo test -- --test-threads=8

podman stop matheworkout-test-pg
```

- `docker` works the same way. Without `DATABASE_URL`, the tests use `localhost:5432`.
- Every request test creates and drops its own database, so they are safe to run in parallel.
- The Word export tests need `pandoc` and `rsvg-convert` (Debian: `pandoc librsvg2-bin`).
- One module: `cargo test --test mod requests::duels`.
- Do not judge by the exit code of `cargo test | tail`: it is the one of `tail`.
  Use `set -o pipefail` or look for `test result:`.

## More

- Docs: <https://loco.rs/docs/>
- Framework agent guide: <https://loco.rs/AGENTS.md>
