#!/bin/sh
set -eu

matheworkout-cli db migrate
matheworkout-cli task content_import
# Not for every DEMO: a public test site must not get them.
if [ "${DEMO_ACCOUNTS:-false}" = true ]; then
    matheworkout-cli task demo_accounts
fi
exec matheworkout-cli start --server-and-worker
