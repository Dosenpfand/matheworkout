#!/bin/sh
set -eu

matheworkout-cli db migrate
matheworkout-cli task content_import
exec matheworkout-cli start --server-and-worker
