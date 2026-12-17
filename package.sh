#!/bin/sh
# Build the local macOS app; this script does not launch or install it.
set -eu
cd "$(dirname "$0")"
exec ./macos/package.sh "$@"
