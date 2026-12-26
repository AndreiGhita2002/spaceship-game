#!/bin/sh
# Prints the version in Cargo.toml the way we write it, like v0.1.0000. Cargo doesn't allow zeros in
# front of a number, so there it is 0.1.0.
set -eu
cd "$(dirname "$0")/.."
version="$(sed -n 's/^version = "\([0-9]*\.[0-9]*\.[0-9]*\)"$/\1/p' Cargo.toml)"
[ -n "$version" ] || { echo "no version in Cargo.toml" >&2; exit 1; }
printf 'v%s.%04d\n' "${version%.*}" "${version##*.}"
