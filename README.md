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

Load the questions with `cargo loco task content_import`; run it again after changing `content/`.
In production it only takes tasks that were approved at `/review`.

## Test

```sh
docker exec matheworkout-pg createdb -U loco matheworkout_test
cargo test
cargo clippy --all-targets -- -D warnings
```

## Content

The questions are files in `content/`, transcribed from the exam PDFs; the two zip
archives with the PDFs go into the repo root (not in git). Needs `uv`, `poppler` and `node`.
How to add an exam: [`.claude/skills/extract-exam/SKILL.md`](.claude/skills/extract-exam/SKILL.md).

```sh
uv run tools/extract/prepare.py ahs-2026-pt1   # unpack and render the PDFs of an exam
cargo loco start                               # compare and approve at http://localhost:5150/review
cargo loco task content_check                  # validate all files
cargo loco task content_import                 # copy the questions to the database
```
