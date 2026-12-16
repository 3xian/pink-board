#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
exec cargo test --manifest-path server/Cargo.toml --locked --test api
