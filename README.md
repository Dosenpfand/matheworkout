# MatheWorkout

Practice for the Austrian high school certificate exam (Matura) in maths.
Live at [matheworkout.at](https://matheworkout.at/).

Built with [Loco](https://loco.rs) (Rust), Postgres, server-rendered Tera templates, HTMX and KaTeX.

## Run locally

```sh
docker compose up -d --wait            # Postgres and a mail catcher
cargo loco task content_import         # load the questions
cargo loco start --server-and-worker   # http://localhost:5150, mail at http://localhost:8025
```

The Word export needs [`pandoc`](https://pandoc.org) and `rsvg-convert` (Debian: `pandoc librsvg2-bin`), in production too.
Its styles come from `tools/word/reference.py`.

Run `cargo loco task content_import` again after changing `content/`.
In production it only takes tasks that were approved at `/review`.

For accounts and classes to try things with, run `cargo loco task demo_accounts` while there are no users yet.

Make a registered user the first admin with `cargo loco task make_admin email:a@b.at`;
admins give roles to others at `/admin/users`.

## Demo

The whole site in containers, without Rust; it can run next to the development server:

```sh
docker compose -f compose.demo.yaml up -d --build --wait   # http://localhost:5160, mail at http://localhost:8026
docker compose -f compose.demo.yaml logs app | grep @example.com   # accounts and passwords
docker compose -f compose.demo.yaml down -v                # stop it and delete its data
```

The first start creates an admin, a teacher and two classes of students, and prints their random passwords
once to the log. Rebuilding the container discards the log; "Passwort vergessen" and the mail catcher still help.
The first build takes some minutes. Change the ports with `DEMO_PORT` and `DEMO_MAIL_PORT`.

## Deploy

```sh
docker build -t matheworkout .
docker run -d --env-file production.env -p 5150:5150 matheworkout
```

On start, the container migrates the database, imports the questions and runs the server on port 5150.
A web server in front has to do HTTPS and set `X-Forwarded-For`. `/_readiness` tells whether the site works.

Settings are read from the environment, see `config/production.yaml`:

| Variable | |
|---|---|
| `HOST` | public address, e.g. `https://matheworkout.at` |
| `DATABASE_URL` | `postgres://user:password@host:5432/name` |
| `SESSION_SECRET` | `openssl rand -hex 64`; changing it signs everyone out |
| `MAILER_HOST`, `MAILER_PORT`, `MAILER_USER`, `MAILER_PASSWORD` | mail server with STARTTLS, port 587 by default |
| `HCAPTCHA_SITE_KEY`, `HCAPTCHA_SECRET` | captcha of the registration |
| `DEMO` | `true` for a test site: shows questions that nobody approved, no captcha, mail without encryption and sign-in |

The test site neu.matheworkout.at runs this image, see [home-server](https://github.com/Dosenpfand/home-server).

## Move from the previous site

The Python site had other questions, so only accounts with their passwords, classes, achievements and the
number of answers are taken over. Assignments are not, and classes get new links to join.

1. Approve the tasks at `/review`; in production, others are missing.
2. Stop the old site and dump its database.
3. Start the new site with an empty database, not public yet.
4. Try it in the running container, then import for real; it is all or nothing, and only once:

   ```sh
   export LEGACY_DATABASE_URL=postgres://user:password@host:5432/name   # only read, reachable from the container
   docker exec -e LEGACY_DATABASE_URL <container> matheworkout-cli task legacy_import dry_run:true
   docker exec -e LEGACY_DATABASE_URL <container> matheworkout-cli task legacy_import
   ```

   The report names what was left out by its old id. Accounts whose addresses differ only in upper and lower
   case stop the import; change or deactivate one of them in the old database.
5. Sign in with an old account, then point the domain to the new site.
6. Tell teachers about the new links and the assignments.
7. Delete the old database and the dump after a few weeks.

Rehearse it before: restore a dump to a local Postgres and run `cargo loco task legacy_import dry_run:true`.
The dump holds personal data, so keep it out of the repo and delete it afterwards.

## Test

```sh
docker compose exec db createdb -U loco matheworkout_test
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
uv run tools/extract/check_formulas.py         # find formulas that KaTeX cannot show
cargo loco task content_import                 # copy the questions to the database
```
